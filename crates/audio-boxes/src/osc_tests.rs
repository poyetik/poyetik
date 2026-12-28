//! Tests of `osc~`.

use alloc::format;
use alloc::vec;
use alloc::vec::Vec;
use core::f64::consts::TAU;

use alloc::boxed::Box;
use audio_core::host::{Delivered, ParamBounds, Raw};

use audio_core::{
    BLOCK_SIZE, Binary32, Binary64, Block, BoxInstance, Dispatch, DrivenValues, Object,
    ParamValues, RenderFormat, Sample, SampleRate, Spec,
};

/// The nearest binary32 to `value`, as the engine gives a binary64 render to a host that
/// takes binary32.
fn to_binary32(value: f64) -> f32 {
    <f32 as Delivered<Binary64>>::deliver(Binary64::from_raw(value))
}

/// `value` as the engine's binary64 parameter.
fn param(value: f64) -> Binary64 {
    Binary64::from_raw(value)
}

use super::OSC;

/// The terms of [`bound`] that depend on the render format: how the sine of the angle is
/// computed and given (`spec/measurements.md`, "Thresholds of `osc~`"):
///
/// - binary64: the sine computed in binary64, half an ulp below 1, 2^-54 (the error of
///   `libm::sin` beyond its rounding counts in the evaluation term of [`bound`]);
/// - binary64 given as binary32: the binary64 sine rounded to binary32, half an ulp below
///   1, 2^-25 (a value rounding below 2^-126 in magnitude is a binary32 subnormal, flushed
///   to zero at delivery, an error below 2^-126);
/// - binary32: the angle `2π · phase`, below 2π < 8, rounded to binary32, by at most
///   half an ulp of [4, 8), 2^-22 (`computes_its_angle_below_eight`), which moves the
///   sine by at most as much; `libm::sinf` computes in binary64 within 2^-34.1 of the
///   sine of that angle (FreeBSD's kernels: 2^-34.1 for the cosine, 2^-37.5 relative for
///   the sine, after a reduction by multiples of π/2 in binary64), bounded by 2^-33, then
///   rounds to binary32, half an ulp below 1, 2^-25; a value rounding below 2^-126 in
///   magnitude is flushed to zero, an error below 2^-126. The shared formula of a binary32 sine
///   (`sine_error_bounds`, `spec/measurements.md`) also counts the rounding of a gain
///   after the sine, half an ulp of the output, 2^-25 at full scale: `osc~` has no gain,
///   so it meets that bound with that much to spare.
fn output_term(format: RenderFormat) -> f64 {
    match format {
        RenderFormat::Binary64 => libm::exp2(-54.0),
        RenderFormat::Binary64AsBinary32 => libm::exp2(-25.0),
        RenderFormat::Binary32 => {
            libm::exp2(-25.0) + libm::exp2(-22.0) + libm::exp2(-25.0) + libm::exp2(-33.0)
        }
    }
}

/// The largest distance a correct oscillator has from the exact sine after `frames`
/// samples in `format`, derived term by term (the oracle uses the same bound,
/// `sineErrorBound`):
///
/// - computing and giving the sine: [`output_term`], by render format;
/// - phase accumulation: at most 2^-52 cycle per sample, hence 2π · 2^-52 radians,
///   in each regime of `cycles = frequency / rate`:
///   - below 1 cycle per sample, the increment is `cycles` rounded once (at most
///     2^-54, half an ulp below 1) and each addition to a phase below 2 rounds by at
///     most 2^-53; the wrap (`- 1.0`) is exact;
///   - from 1 to 4 cycles per sample, `cycles` is rounded once (at most 2^-52, half an
///     ulp below 4) and removing its whole cycles is exact, so the increment is a
///     multiple of 2^-52 below 1, and so is the phase: every addition is exact;
///   - from 4 cycles on, rounding `cycles` costs up to 2^-51: the bound would no
///     longer hold. The parameter range keeps `cycles` below 4 at every supported
///     rate, checked by `stays_below_four_cycles_per_sample`;
///
///   each from phase 0 at one frequency: a frequency changed while it runs keeps the
///   phase (`tune`), whose additions then round in a regime of their own, bounded by
///   [`driven_bound`];
/// - evaluating the sine: 2^-48 (the angle `2π · phase` in binary64, within 2^-50.3,
///   and `libm::sin`'s error, within an ulp).
fn bound(format: RenderFormat, frames: u32) -> f64 {
    output_term(format) + TAU * f64::from(frames) * libm::exp2(-52.0) + libm::exp2(-48.0)
}

/// The largest error of [`exact`] itself: its argument, 2π times a correctly rounded
/// quotient below 1, is off by at most 3 · 2^-53 · 2π < 2^-48.4, and `libm::sin` adds
/// less than an ulp, 2^-53. Comparisons leave room for it inside the bound: a sample
/// within `bound(frames) - REFERENCE_ERROR` of the reference is within
/// `bound(frames)` of the exact sine.
const REFERENCE_ERROR: f64 = 3.552_713_678_800_501e-15; // 2^-48

/// `value` as an `f64`, exactly: it must be below 2^53.
fn exact_f64(value: u128) -> f64 {
    assert!(
        value < 9_007_199_254_740_992_u128,
        "{value} is not exact in f64"
    );
    let high = value
        .checked_shr(32_u32)
        .and_then(|high| u32::try_from(high).ok())
        .expect("below 2^21");
    let low = u32::try_from(value & 0xffff_ffff_u128).expect("32 bits");
    f64::from(high) * 4_294_967_296.0_f64 + f64::from(low)
}

/// A positive binary32 value as `m · 2^p` with `m` odd: `(m, p)`.
fn dyadic(value: f32) -> (u128, i32) {
    let bits = value.to_bits();
    assert_eq!(
        bits.checked_shr(31_u32),
        Some(0_u32),
        "a positive frequency"
    );
    let biased = bits.checked_shr(23_u32).expect("a 32-bit shift");
    let fraction = bits & 0x007f_ffff_u32;
    let (mantissa, exponent) = if biased == 0_u32 {
        (fraction, -149_i32)
    } else {
        let unbiased = i32::try_from(biased)
            .ok()
            .and_then(|biased| biased.checked_sub(150_i32))
            .expect("8 bits");
        (fraction | 0x0080_0000_u32, unbiased)
    };
    assert_ne!(mantissa, 0_u32, "a value above zero");
    let zeros = mantissa.trailing_zeros();
    let odd = mantissa.checked_shr(zeros).expect("below 32");
    let power = i32::try_from(zeros)
        .ok()
        .and_then(|zeros| exponent.checked_add(zeros))
        .expect("a binary32 exponent");
    (u128::from(odd), power)
}

/// The exact sine at `frame` of an oscillator at `frequency` Hz (any binary32 value
/// of the parameter's range) starting at phase 0, at `rate` Hz.
///
/// With `frequency = m · 2^p` (`m` odd), the phase at `frame` is `m · 2^p · frame /
/// rate` cycles, reduced exactly in `u128`: for `p ≥ 0`, `(m · 2^p · frame) mod
/// rate`, over `rate`; for `p = -k < 0`, `(m · frame) mod (rate · 2^k)`, over
/// `rate · 2^k`; so the reference never accumulates an error, whatever the frame.
/// When `rate · 2^k` does not fit in `u128` (the smallest frequencies: the minimum
/// normal and below), `m · frame` is below 2^53, far below the modulus: nothing to
/// reduce. Either way the remainder is below 2^53, exact in `f64`, and the phase is
/// that remainder divided by `rate` (one correctly rounded division) times `2^-k`
/// (exact): a correctly rounded quotient below 1.
fn exact(frequency: f32, rate: u32, frame: u64) -> f64 {
    if frequency.to_bits() == 0_u32 {
        return 0.0_f64;
    }
    let (odd, power) = dyadic(frequency);
    let (remainder, down) = u32::try_from(power).map_or_else(
        |_| {
            let down = power.unsigned_abs();
            let turns = odd.checked_mul(u128::from(frame)).expect("m below 2^24");
            let modulus = 1_u128
                .checked_shl(down)
                .and_then(|scale| scale.checked_mul(u128::from(rate)));
            let reduced = modulus.map_or(Some(turns), |modulus| turns.checked_rem(modulus));
            (reduced.expect("a modulus above zero"), down)
        },
        |up| {
            let whole = odd
                .checked_shl(up)
                .and_then(|step| step.checked_mul(u128::from(frame)))
                .and_then(|turns| turns.checked_rem(u128::from(rate)))
                .expect("a frequency below 2^24 Hz, a rate above zero");
            (whole, 0_u32)
        },
    );
    // 2^-down, exactly: down is at most 149, so 2^-down is a normal f64.
    let scale = 1_023_u64
        .checked_sub(u64::from(down))
        .and_then(|biased| biased.checked_shl(52_u32))
        .map(f64::from_bits)
        .expect("below 1023");
    libm::sin(TAU * (exact_f64(remainder) / f64::from(rate) * scale))
}

/// Checks `samples` of `format`, rendered from frame 0 at `frequency` Hz and `rate` Hz,
/// against [`exact`] within `bound(format, frames)`, leaving room for the reference's
/// own error.
fn assert_exact(samples: &[f64], format: RenderFormat, frequency: f32, rate: u32) {
    let frames = u32::try_from(samples.len()).expect("a short render");
    for (frame, &sample) in (0_u64..).zip(samples) {
        let expected = exact(frequency, rate, frame);
        assert!(
            (sample - expected).abs() + REFERENCE_ERROR <= bound(format, frames),
            "{format}: {frequency} Hz at {rate} Hz, sample {frame}: {sample} instead of {expected}"
        );
    }
}

/// Renders `frames` frames of `osc~`'s oscillator computing in `S`, at `frequency` Hz and
/// `rate` Hz: built directly, so that its tests reach frequencies beyond the range of its
/// parameter (up to Nyquist at every rate), which no plan gives it.
fn render_in<S: Raw>(frequency: f32, rate: u32, frames: usize) -> Vec<S::Float> {
    let mut osc = super::Osc::new(
        SampleRate::new(rate).expect("valid rate"),
        param(f64::from(frequency)),
    );
    let mut samples = Vec::new();
    while samples.len() < frames {
        let mut out: [Block<S>; 1] = [S::SILENCE];
        osc.process(&[], &mut out);
        samples.extend(out[0].iter().map(|sample| sample.raw()));
    }
    samples.truncate(frames);
    samples
}

/// Renders `frames` frames of `osc~` in `format` at `frequency` Hz and `rate` Hz, each
/// sample widened to binary64 (exactly).
fn render_at(format: RenderFormat, frequency: f32, rate: u32, frames: usize) -> Vec<f64> {
    match format {
        RenderFormat::Binary64 => render_in::<Binary64>(frequency, rate, frames),
        RenderFormat::Binary64AsBinary32 => render_in::<Binary64>(frequency, rate, frames)
            .into_iter()
            .map(|sample| f64::from(to_binary32(sample)))
            .collect(),
        RenderFormat::Binary32 => render_in::<Binary32>(frequency, rate, frames)
            .into_iter()
            .map(f64::from)
            .collect(),
    }
}

/// How many times `samples` rise through zero: a negative sample followed by one at or
/// above zero.
fn rising_crossings(samples: &[f64]) -> usize {
    samples
        .windows(2)
        .filter(|pair| pair[0] < 0.0_f64 && pair[1] >= 0.0_f64)
        .count()
}

#[test]
fn has_a_full_scale_amplitude() {
    // 440 Hz at 48 kHz, over 2,560 frames: each crest lies within half a step of a frame,
    // `440 / 48,000 / 2` cycle, where the sine is at least the cosine of that angle, less
    // the oscillator's error at that length.
    let (frequency, rate, frames) = (440.0_f32, 48_000_u32, 2_560_usize);
    let half_step = core::f64::consts::PI * f64::from(frequency) / f64::from(rate);
    for format in RenderFormat::ALL {
        let samples = render_at(format, frequency, rate, frames);
        let lowest = libm::cos(half_step) - bound(format, 2_560_u32);
        let peak = samples.iter().fold(0.0_f64, |max, sample| {
            if sample.abs() > max {
                sample.abs()
            } else {
                max
            }
        });
        assert!(peak >= lowest, "{format}: peak {peak} reaches {lowest}");
        assert!(
            peak <= 1.0_f64,
            "{format}: peak {peak} never exceeds full scale"
        );
    }
}

#[test]
fn rises_through_zero_once_per_period_at_its_frequency() {
    // One second at 48 kHz: `f` periods of `f` Hz, the first starting at 0, so `f - 1`
    // rising crossings after it.
    let rate = 48_000_u32;
    let second = usize::try_from(rate).expect("small");
    for format in RenderFormat::ALL {
        for (frequency, rising) in [(440.0_f32, 439_usize), (1_000.0_f32, 999_usize)] {
            assert_eq!(
                rising_crossings(&render_at(format, frequency, rate, second)),
                rising,
                "{format}: {frequency} Hz"
            );
        }
        assert_eq!(
            render_at(format, 0.0, rate, 2 * BLOCK_SIZE),
            vec![0.0_f64; 2 * BLOCK_SIZE],
            "{format}: 0 Hz is silence"
        );
    }
}

/// Renders one block into a first outlet and an extra buffer, which must stay as it was.
fn leaves_extra_buffers<S: Sample>() {
    let rate = SampleRate::new(48_000).expect("valid rate");
    let mut osc = <Box<dyn BoxInstance<S>> as Dispatch<S>>::create(
        rate,
        &ParamValues::defaults(&Spec::new(OSC)),
    )
    .expect("a test build creates every box type");
    let seven = [S::from_binary64(param(7.0)); BLOCK_SIZE];
    let mut out: [Block<S>; 2] = [S::SILENCE, seven];
    osc.process(&[], &mut out);
    assert_eq!(out[1], seven, "extra buffers are left untouched");
    // A call with no outlet computes no frame: the phase stays, so the next block is the
    // second block of an oscillator that never had that call.
    let mut none: [Block<S>; 0] = [];
    osc.process(&[], &mut none);
    let mut next: [Block<S>; 1] = [S::SILENCE];
    osc.process(&[], &mut next);
    let mut fresh = <Box<dyn BoxInstance<S>> as Dispatch<S>>::create(
        rate,
        &ParamValues::defaults(&Spec::new(OSC)),
    )
    .expect("a test build creates every box type");
    let mut second: [Block<S>; 1] = [S::SILENCE];
    fresh.process(&[], &mut second);
    fresh.process(&[], &mut second);
    assert_eq!(next, second, "a call with no outlet keeps the phase");
    assert_ne!(next[0], out[0], "the second block differs from the first");
}

#[test]
fn writes_only_its_single_outlet() {
    leaves_extra_buffers::<Binary64>();
    leaves_extra_buffers::<Binary32>();
}

#[test]
fn writes_its_state_and_reads_it_back_at_every_rate_and_frequency() {
    use audio_core::state::StateFields;
    // Every rate of the matrix, crossed with the ends of the range and the smallest
    // frequency a parameter keeps (2^-126 Hz, binary32's smallest normal): the increment is
    // then the smallest, and stays normal, so that the state is always written; its bytes
    // are the phase's bits then the increment's, little-endian, and read back to the same.
    assert_eq!(super::Phase::BYTES, 16);
    for rate in audio_testkit::matrix::sample_rates() {
        for frequency in [
            0.0_f64,
            f64::from(f32::MIN_POSITIVE),
            1.0_f64,
            440.0_f64,
            20_000.0_f64,
        ] {
            let mut osc = super::Osc::new(rate, param(frequency));
            let mut out: [Block<Binary64>; 1] = [Binary64::SILENCE];
            for _ in 0_u8..3_u8 {
                Object::process(&mut osc, &[], &mut out);
                let increment = osc.state().increment.raw();
                assert!(
                    increment.to_bits() == 0 || increment.is_normal(),
                    "{increment:e} at {frequency} Hz"
                );
                let mut bytes = [0_u8; 16];
                assert_eq!(osc.state().write(&mut bytes), Ok(()), "{frequency} Hz");
                let phase_bytes = osc.state().phase.bits().to_le_bytes();
                let increment_bytes = osc.state().increment.bits().to_le_bytes();
                assert_eq!(bytes.get(..8), Some(&phase_bytes[..]));
                assert_eq!(bytes.get(8..), Some(&increment_bytes[..]));
                let read = super::Phase::read(&bytes)
                    .map(|read| (read.phase.bits(), read.increment.bits()));
                assert_eq!(
                    read,
                    Ok((osc.state().phase.bits(), osc.state().increment.bits()))
                );
            }
        }
    }
}

/// The frequencies a driven body may receive at `rate`, at the edges of the boundary's
/// domain: both zeros, the smallest a parameter keeps and the next, 1 and 440 Hz, either side
/// of each whole number of cycles per sample within the range, and the top and the value
/// below it.
fn driven_frequencies(rate: SampleRate) -> Vec<f64> {
    let next = |value: f64, up: bool| {
        f64::from_bits(if up {
            value.to_bits().wrapping_add(1)
        } else {
            value.to_bits().wrapping_sub(1)
        })
    };
    let smallest = f64::from(f32::MIN_POSITIVE);
    let mut frequencies = vec![
        0.0_f64,
        -0.0_f64,
        smallest,
        next(smallest, true),
        1.0_f64,
        440.0_f64,
        20_000.0_f64,
        next(20_000.0_f64, false),
    ];
    for multiple in [1.0_f64, 2.0_f64] {
        let whole = multiple * f64::from(rate.hz());
        if whole < 20_000.0_f64 {
            frequencies.extend([next(whole, false), whole, next(whole, true)]);
        }
    }
    frequencies
}

#[test]
fn writes_its_state_after_every_frequency_a_driven_body_receives_at_every_rate() {
    use audio_core::state::StateFields;
    // A driven body tunes at each frame to a value its parameter's boundary flushed and
    // clamped (`ParamSpec::clamped`): every such value, swept at the edges of the domain at
    // every rate and alternated frame by frame as `process_driven` takes them, leaves an
    // increment that is +0 or normal and below 1, so that the state is always written
    // (finding C38 of the deep review of block 8 part 1).
    let (mut below_one, mut at_least_one) = (0_u32, 0_u32);
    for rate in audio_testkit::matrix::sample_rates() {
        let tuning = super::Tuning {
            rate: Binary64::from(rate),
        };
        let mut phase = super::Phase {
            phase: Binary64::from_raw(0.375_f64),
            increment: Binary64::ZERO,
        };
        for frequency in driven_frequencies(rate) {
            assert!(OSC.params()[0].accepts(frequency), "{frequency:e} Hz");
            if frequency / f64::from(rate.hz()) < 1.0_f64 {
                below_one += 1;
            } else {
                at_least_one += 1;
            }
            phase.tune(&tuning, param(frequency));
            let increment = phase.increment.raw();
            assert!(
                increment.to_bits() == 0 || increment.is_normal(),
                "{increment:e} at {frequency:e} Hz and {} Hz",
                rate.hz()
            );
            assert!(increment < 1.0_f64, "{increment:e}");
            let _: Binary64 = phase.frame();
            let mut bytes = [0_u8; 16];
            assert_eq!(phase.write(&mut bytes), Ok(()), "{frequency:e} Hz");
        }
    }
    // Both regimes of the reduction are reached: below a cycle per sample, and from one on.
    assert!(
        below_one > 0 && at_least_one > 0,
        "{below_one} {at_least_one}"
    );
}

#[test]
fn tunes_to_plus_zero_from_minus_zero() {
    // A zero of either sign gives the increment +0, by its bits: -0 / rate is -0, and
    // -0 less its floor, -0, is +0.
    let tuning = super::Tuning {
        rate: Binary64::from_raw(48_000.0_f64),
    };
    let mut phase = super::Phase {
        phase: Binary64::ZERO,
        increment: Binary64::from_raw(0.5_f64),
    };
    phase.tune(&tuning, param(-0.0));
    assert_eq!(phase.increment.raw().to_bits(), 0.0_f64.to_bits());
}

#[test]
fn refuses_to_write_an_increment_tuned_past_the_boundary() {
    use audio_core::state::{StateError, StateFields};
    // Why the sweep above feeds only values the boundary gives (it asserts `accepts`, true here
    // too, and calls `tune` directly, never `ParamSpec::clamped`): a frequency the boundary flushes
    // to +0 before a body receives it (2^-1030 Hz, subnormal, accepted as that zero,
    // `ParamSpec::accepts`) tuned as it is gives a subnormal increment at 48 kHz (about 2^-1045.6,
    // above the least subnormal 2^-1074), which the state refuses to write.
    let tiny = libm::exp2(-1030.0);
    assert!(tiny.is_subnormal(), "a subnormal frequency");
    assert!(
        OSC.params()[0].accepts(tiny),
        "flushed to +0, then within range"
    );
    let tuning = super::Tuning {
        rate: Binary64::from_raw(48_000.0_f64),
    };
    let mut phase = super::Phase {
        phase: Binary64::ZERO,
        increment: Binary64::ZERO,
    };
    phase.tune(&tuning, param(tiny));
    let bits = phase.increment.raw().to_bits();
    assert!(phase.increment.raw().is_subnormal(), "{bits:x}");
    let mut bytes = [0_u8; 16];
    assert_eq!(
        phase.write(&mut bytes),
        Err(StateError::Subnormal {
            field: "increment",
            bits: audio_core::state::FloatBits::Binary64(bits)
        })
    );
}

#[test]
fn refuses_a_state_outside_the_cycle_its_bodies_reach_both_ways() {
    use audio_core::state::{StateError, StateFields};
    // Values of the flushed kind no body reaches: a phase that never wraps, a negative one,
    // a -0 a fresh box never outputs, an increment of whole cycles; refused on reading and
    // on writing, the buffer then as it was (finding C03 of the deep review of block 8
    // part 1).
    let state_of = |phase: f64, increment: f64| super::Phase {
        phase: Binary64::from_raw(phase),
        increment: Binary64::from_raw(increment),
    };
    let cases = [
        (libm::exp2(60.0), 0.25_f64, "phase"),
        (-1e300_f64, 0.25_f64, "phase"),
        (-0.0_f64, 0.25_f64, "phase"),
        (1.0_f64, 0.25_f64, "phase"),
        (0.5_f64, 5.0_f64, "increment"),
        (0.5_f64, -0.0_f64, "increment"),
        (0.5_f64, 1.0_f64, "increment"),
        (2.0_f64, 5.0_f64, "phase"),
    ];
    for (phase, increment, field) in cases {
        let state = state_of(phase, increment);
        let mut bytes = [0x5A_u8; 16];
        assert_eq!(
            state.write(&mut bytes),
            Err(StateError::OutOfDomain { field }),
            "{phase} {increment}"
        );
        assert_eq!(bytes, [0x5A_u8; 16]);
        let mut written = [0_u8; 16];
        written[..8].copy_from_slice(&phase.to_le_bytes());
        written[8..].copy_from_slice(&increment.to_le_bytes());
        assert_eq!(
            super::Phase::read(&written).map(|_| ()),
            Err(StateError::OutOfDomain { field }),
            "{phase} {increment}"
        );
    }
    // The edges inside: +0, the smallest normal value 2^-1022 (the smallest the flushed kind
    // keeps) and the largest value below 1, both fields.
    let below_one = f64::from_bits(1.0_f64.to_bits() - 1);
    for (phase, increment) in [
        (0.0_f64, 0.0_f64),
        (f64::MIN_POSITIVE, f64::MIN_POSITIVE),
        (below_one, below_one),
        (0.0_f64, below_one),
    ] {
        let mut bytes = [0_u8; 16];
        assert_eq!(state_of(phase, increment).write(&mut bytes), Ok(()));
        let mut expected = [0_u8; 16];
        expected[..8].copy_from_slice(&phase.to_le_bytes());
        expected[8..].copy_from_slice(&increment.to_le_bytes());
        assert_eq!(bytes, expected, "{phase} {increment}");
        assert_eq!(
            super::Phase::read(&bytes)
                .map(|read| (read.phase.raw().to_bits(), read.increment.raw().to_bits())),
            Ok((phase.to_bits(), increment.to_bits())),
            "{phase} {increment}"
        );
    }
}

#[test]
fn keeps_its_phase_within_one_cycle_at_every_rate() {
    // Every rate of the matrix, with frequencies at the limits, below, at and above
    // Nyquist, and at the edges of the wrap (`wrap_edges`): one subtraction must always
    // wrap the phase.
    for rate in audio_testkit::matrix::sample_rates() {
        let nyquist = f64::from(rate.hz()) / 2.0_f64;
        for frequency in [
            0.0_f64,
            1.0_f64,
            440.0_f64,
            19_000.0_f64,
            20_000.0_f64,
            nyquist,
            nyquist + 1.0_f64,
        ]
        .into_iter()
        .chain(wrap_edges(rate.hz()).map(f64::from))
        {
            let mut osc = super::Osc::new(rate, param(frequency));
            let mut out: [Block<Binary64>; 1] = [Binary64::SILENCE];
            for _ in 0_u16..200_u16 {
                Object::process(&mut osc, &[], &mut out);
                assert!(
                    (0.0_f64..1.0_f64).contains(&osc.state().phase.raw()),
                    "phase {} at {frequency} Hz and {} Hz",
                    osc.state().phase.raw(),
                    rate.hz()
                );
            }
        }
    }
}

#[test]
fn stays_exact_above_the_sample_rate() {
    // 10 001 Hz at 8 kHz: 1.25 cycles per sample, over 10 s.
    for format in RenderFormat::ALL {
        let samples = render_at(format, 10_001.0, 8_000, 80_000);
        assert_exact(&samples, format, 10_001.0, 8_000);
    }
}

#[test]
fn stays_exact_between_two_and_four_cycles_per_sample() {
    // 19 984 Hz at 8 kHz: 2.498 cycles per sample, the regime where the increment
    // rounds by up to 2^-52 (here 0.992 · 2^-52, among the worst), over 10 s.
    for format in RenderFormat::ALL {
        let samples = render_at(format, 19_984.0, 8_000, 80_000);
        assert_exact(&samples, format, 19_984.0, 8_000);
    }
}

/// The frequencies at the edges of the phase's wrap at `rate` Hz, each a binary32: just
/// below one cycle per sample (an increment just below 1, so that nearly every frame
/// wraps), whole cycles per sample (an increment of 0, whose whole cycles are dropped), and
/// just below four, the largest regime of [`bound`].
fn wrap_edges(rate: u32) -> [f32; 5] {
    let below = |value: f32| f32::from_bits(value.to_bits().checked_sub(1).expect("positive"));
    let whole = |cycles: u32| {
        let hz = rate.checked_mul(cycles).expect("below 2^24 Hz");
        // Exact: a whole number below 2^24.
        f32::from(u16::try_from(hz >> 8_u32).expect("below 2^24")) * 256.0_f32
            + f32::from(u8::try_from(hz & 0xff).expect("a byte"))
    };
    [
        below(whole(1)),
        whole(1),
        whole(2),
        whole(3),
        below(whole(4)),
    ]
}

/// 16,000.0087890625 Hz, 16,000 + 9/1024: a binary32 frequency that is not whole.
const FRACTIONAL: f32 = 16_384_009.0_f32 / 1_024.0_f32;

#[test]
fn stays_exact_at_every_rate_and_frequency() {
    // Every rate of the matrix, crossed with the ends of the range, the smallest
    // normal frequency, binary32 frequencies that are not whole (16,000.0087890625 Hz
    // rounds its increment by 0.992 · 2^-52 at 8 kHz, among the worst) and the
    // regimes of `bound`, with the edges of the wrap at each rate (`wrap_edges`): a rate-
    // or frequency-specific defect cannot pass. Every render starts at phase 0, +0.
    for format in RenderFormat::ALL {
        for rate in audio_testkit::matrix::sample_rates() {
            let regular = [
                0.0_f32,
                f32::MIN_POSITIVE,
                1.0,
                440.0,
                440.25,
                FRACTIONAL,
                19_984.0,
                20_000.0,
            ];
            for frequency in regular.into_iter().chain(wrap_edges(rate.hz())) {
                let samples = render_at(format, frequency, rate.hz(), 4_096);
                assert_exact(&samples, format, frequency, rate.hz());
                assert_eq!(
                    samples[0].to_bits(),
                    0_u64,
                    "{format}: {frequency} Hz starts at phase 0, +0"
                );
            }
        }
    }
}

/// The bound of [`bound`] for a frequency changed at any frame, its phase kept (`tune`),
/// the one regime [`bound`] leaves out: per frame, the increment is `frequency / rate`
/// rounded once, by at most 2^-52 (half an ulp below 4 cycles per sample,
/// `stays_below_four_cycles_per_sample`), its whole cycles removed exactly; and its
/// addition to the phase, both within `[0, 1)`, rounds by at most 2^-53 (half an ulp of
/// `[1, 2)`), since increments of several frequencies share no multiple of an ulp with the
/// phase; the wrap (`- 1.0`) stays exact. So `3 · 2^-53` cycle per frame, where one
/// frequency costs 2^-52; computing and giving the sine and evaluating it, as in [`bound`].
fn driven_bound(format: RenderFormat, frames: u32) -> f64 {
    output_term(format) + TAU * f64::from(frames) * 3.0_f64 * libm::exp2(-53.0) + libm::exp2(-48.0)
}

/// The power of two below 1 Hz that every frequency [`exact_driven`] sums is a multiple of.
const DRIVEN_SCALE: u32 = 34;

/// A positive binary64 value as an odd integer times a power of two, exactly: the
/// binary64 twin of [`dyadic`], so that the driven reference takes the values a ramp
/// drives, finer than binary32's.
fn dyadic_wide(value: f64) -> (u128, i32) {
    let bits = value.to_bits();
    assert_eq!(
        bits.checked_shr(63_u32),
        Some(0_u64),
        "a positive frequency"
    );
    let biased = bits.checked_shr(52_u32).expect("a 64-bit shift");
    let fraction = bits & 0x000f_ffff_ffff_ffff_u64;
    let (mantissa, exponent) = if biased == 0_u64 {
        (fraction, -1074_i32)
    } else {
        let unbiased = i32::try_from(biased)
            .ok()
            .and_then(|biased| biased.checked_sub(1075_i32))
            .expect("11 bits");
        (fraction | 0x0010_0000_0000_0000_u64, unbiased)
    };
    assert_ne!(mantissa, 0_u64, "a value above zero");
    let zeros = mantissa.trailing_zeros();
    let odd = mantissa.checked_shr(zeros).expect("below 64");
    let power = i32::try_from(zeros)
        .ok()
        .and_then(|zeros| exponent.checked_add(zeros))
        .expect("a binary64 exponent");
    (u128::from(odd), power)
}

/// `frequency`, a binary64 value of the parameter's range that is a multiple of
/// `2^-DRIVEN_SCALE` Hz, as a count of those units: below 2^15 · 2^34, as the range is
/// below 2^15 Hz.
fn driven_units(frequency: f64) -> u128 {
    if frequency.to_bits() == 0_u64 {
        return 0_u128;
    }
    let (odd, power) = dyadic_wide(frequency);
    let up = i32::try_from(DRIVEN_SCALE)
        .ok()
        .and_then(|scale| power.checked_add(scale))
        .and_then(|up| u32::try_from(up).ok())
        .expect("a multiple of 2^-34 Hz");
    odd.checked_shl(up).expect("a shift below 128")
}

/// The exact sines of an oscillator at `rate` Hz driven by `frequencies`, one per frame,
/// from phase 0: the sample of frame `n` is the sine of `Σ f_k / rate` cycles over the
/// frames `k < n`, each frequency moving the phase from the frame after its own
/// (`Phase::frame`). The sum is exact, in `u128` units of `2^-DRIVEN_SCALE` Hz reduced modulo
/// `rate · 2^DRIVEN_SCALE`, which is below 2^53 at every rate of the matrix
/// (`exact_f64` refuses it otherwise), so the phase is one correctly rounded quotient below
/// 1, the error of [`exact`], within [`REFERENCE_ERROR`], whatever the frame.
fn exact_driven(frequencies: &[f64], rate: u32) -> Vec<f64> {
    let modulus = u128::from(rate)
        .checked_mul(1_u128.checked_shl(DRIVEN_SCALE).expect("a shift below 128"))
        .expect("below 2^128");
    let whole = exact_f64(modulus);
    let mut turns = 0_u128;
    frequencies
        .iter()
        .map(|&frequency| {
            let sample = libm::sin(TAU * (exact_f64(turns) / whole));
            turns = turns
                .checked_add(driven_units(frequency))
                .and_then(|sum| sum.checked_rem(modulus))
                .expect("below 2^128, a modulus above zero");
            sample
        })
        .collect()
}

/// Binary32 frequencies of the parameter's range, each a multiple of `2^-DRIVEN_SCALE` Hz,
/// starting above 0 so that a body one frame early differs from frame 0: 0, 2^-10 Hz,
/// whole and fractional ones, one of a full mantissa (3.3333333 Hz), and the
/// ends of the regimes of [`bound`] at 8 kHz (16,000.0087890625 Hz rounds its increment by
/// 0.992 · 2^-52 there, among the worst; 19,984 and 20,000 Hz, from 2 cycles per sample).
const DRIVEN_FREQUENCIES: [f32; 9] = [
    440.25,
    0.0,
    0.000_976_562_5,
    1.0,
    3.333_333_3,
    FRACTIONAL,
    9_999.999,
    19_984.0,
    20_000.0,
];

/// `frames` frequencies, one per frame: [`DRIVEN_FREQUENCIES`] in turn, each held for 1, 2,
/// 3, 1 then 5 frames in turn (lengths prime to their count), so that the frequency changes
/// at most frames, between every two of them in both directions, and holds at others.
fn driving_frequencies(frames: usize) -> Vec<f64> {
    DRIVEN_FREQUENCIES
        .iter()
        .cycle()
        .zip([1_usize, 2, 3, 1, 5].iter().cycle())
        .flat_map(|(&frequency, &held)| core::iter::repeat_n(f64::from(frequency), held))
        .take(frames)
        .collect()
}

/// Renders `osc~` computing in `S` at `rate`, driven by `frequencies`, one per frame, by
/// the body and the type that ship: a [`crate::BuiltIn`] given its blocks through
/// [`DrivenValues`], refilled for each block, the last block cut to the frames asked.
fn render_driven_in<S: Raw>(frequencies: &[f64], rate: SampleRate) -> Vec<S::Float> {
    let spec = Spec::new(OSC);
    let mut osc = <crate::BuiltIn<S> as Dispatch<S>>::create(rate, &ParamValues::defaults(&spec))
        .expect("a test build creates every box type");
    let mut values = DrivenValues::within(&spec, |_, _, _| 0.0_f64);
    let mut samples = Vec::new();
    for block in frequencies.chunks(BLOCK_SIZE) {
        values.refill(|_, _, frame| block.get(frame).map_or(0.0_f64, |&frequency| frequency));
        let mut out: [Block<S>; 1] = [S::SILENCE];
        assert!(osc.run_driven(&[], &mut out, &values), "osc~'s own values");
        samples.extend(out[0].iter().take(block.len()).map(|sample| sample.raw()));
    }
    samples
}

/// [`render_driven_in`] in `format`, each sample widened to binary64 (exactly).
fn render_driven_at(format: RenderFormat, frequencies: &[f64], rate: SampleRate) -> Vec<f64> {
    match format {
        RenderFormat::Binary64 => render_driven_in::<Binary64>(frequencies, rate),
        RenderFormat::Binary64AsBinary32 => render_driven_in::<Binary64>(frequencies, rate)
            .into_iter()
            .map(|sample| f64::from(to_binary32(sample)))
            .collect(),
        RenderFormat::Binary32 => render_driven_in::<Binary32>(frequencies, rate)
            .into_iter()
            .map(f64::from)
            .collect(),
    }
}

/// The first frame of `samples` farther than [`driven_bound`] from `expected` in `format`,
/// each frame held to its own bound, that of the frames up to it, leaving room for the
/// reference's own error, if any.
fn first_beyond(samples: &[f64], expected: &[f64], format: RenderFormat) -> Option<usize> {
    assert_eq!(samples.len(), expected.len(), "as many frames");
    samples
        .iter()
        .zip(expected)
        .zip(1_u32..)
        .position(|((&sample, &exact), frames)| {
            (sample - exact).abs() + REFERENCE_ERROR > driven_bound(format, frames)
        })
}

/// Checks `osc~` in every format at `rate`, driven by `frequencies`, against
/// [`exact_driven`] within [`driven_bound`].
fn assert_exact_driven(frequencies: &[f64], rate: SampleRate) {
    let expected = exact_driven(frequencies, rate.hz());
    for format in RenderFormat::ALL {
        let samples = render_driven_at(format, frequencies, rate);
        assert_eq!(
            first_beyond(&samples, &expected, format),
            None,
            "{format}: driven at {} Hz",
            rate.hz()
        );
    }
}

#[test]
fn stays_exact_under_a_frequency_changed_at_any_frame_at_every_rate() {
    let frequencies = driving_frequencies(4_096);
    for rate in audio_testkit::matrix::sample_rates() {
        assert_exact_driven(&frequencies, rate);
    }
}

#[test]
fn stays_exact_under_a_frequency_changed_at_any_frame_over_ten_seconds() {
    // 10 s at 8 kHz, where the largest frequencies run at 2 to 2.5 cycles per sample.
    let rate = SampleRate::new(8_000).expect("valid rate");
    assert_exact_driven(&driving_frequencies(80_000), rate);
}

#[test]
fn refuses_a_driven_body_off_by_a_frame_or_holding_its_first_frequency() {
    // The cheats the driven reference catches: a body moving its phase by a frame's
    // frequency before that frame's sample, one frame early, and a body holding the first
    // frequency of each block, both refused from the first frame they differ at.
    let rate = SampleRate::new(48_000).expect("valid rate");
    let frequencies = driving_frequencies(BLOCK_SIZE.saturating_mul(2));
    let expected = exact_driven(&frequencies, rate.hz());
    let early: Vec<f64> = exact_driven(&[frequencies.as_slice(), &[0.0_f64]].concat(), rate.hz())
        .into_iter()
        .skip(1)
        .collect();
    let held: Vec<f64> = frequencies
        .chunks(BLOCK_SIZE)
        .flat_map(|block| {
            let first = block.first().copied().expect("a block of frames");
            core::iter::repeat_n(first, block.len())
        })
        .collect();
    let holding = exact_driven(&held, rate.hz());
    for format in RenderFormat::ALL {
        assert_eq!(
            first_beyond(&early, &expected, format),
            Some(0),
            "{format}: early"
        );
        assert_eq!(
            first_beyond(&holding, &expected, format),
            Some(2),
            "{format}: holding"
        );
        assert_eq!(
            first_beyond(&expected, &expected, format),
            None,
            "{format}: itself"
        );
    }
}

#[test]
fn reduces_binary32_frequencies_exactly() {
    // The reference itself, against values worked by hand: 440.25 Hz is 1761 · 2^-2,
    // so at 96 kHz frame 96,000 is 440.25 whole cycles (phase 0.25, a sine of 1), and
    // frame 1 is 1761 / 384,000 cycle.
    assert_eq!(dyadic(440.25), (1_761_u128, -2_i32), "1761 · 2^-2");
    assert_eq!(dyadic(20_000.0), (625_u128, 5_i32), "625 · 2^5");
    assert_eq!(dyadic(1.0), (1_u128, 0_i32), "1");
    assert_eq!(
        dyadic(FRACTIONAL),
        (16_384_009_u128, -10_i32),
        "16,384,009 · 2^-10"
    );
    assert_eq!(dyadic(f32::MIN_POSITIVE), (1_u128, -126_i32), "2^-126");
    assert_eq!(dyadic(f32::from_bits(1)), (1_u128, -149_i32), "2^-149");
    assert_eq!(
        exact(440.25, 96_000, 96_000).to_bits(),
        1.0_f64.to_bits(),
        "a quarter cycle"
    );
    assert_eq!(
        exact(440.25, 96_000, 1).to_bits(),
        libm::sin(TAU * (1_761.0 / 384_000.0)).to_bits(),
        "one frame"
    );
    assert_eq!(
        exact(20_000.0, 8_000, 3).to_bits(),
        libm::sin(TAU * 0.5).to_bits(),
        "7.5 cycles"
    );
    assert_eq!(exact(0.0, 8_000, 5).to_bits(), 0, "silence");
    // 2^-126 Hz at 8 kHz, frame 2: 2^-125 / 8000 cycle, where rate · 2^126 does not
    // fit in u128.
    assert_eq!(
        exact(f32::MIN_POSITIVE, 8_000, 2).to_bits(),
        libm::sin(TAU * (2.0 / 8_000.0 * libm::exp2(-126.0))).to_bits(),
        "the smallest normal frequency"
    );
}

#[test]
fn flushes_its_subnormal_outputs() {
    // 2^-126 Hz, the smallest normal frequency, at every rate: the exact sine stays
    // below the smallest normal binary32 value for the first `rate / 2π` frames or so
    // (about 1,273 at 8 kHz), where the output must be +0, never a subnormal; then it
    // is normal and within the bound of the exact sine (`stays_exact_at_every_rate_and_
    // frequency`). An exact value just below 2^-126 could round up to it and break the
    // strict split below; no frame of these renders comes that close, which the split
    // itself checks.
    //
    // In binary64 the same sine is normal from its second frame on (2^-126 Hz moves the
    // angle by more than 2^-145 per frame, far above 2^-1022): nothing to flush. Given as
    // binary32, its first frames are rounded to binary32 subnormals, as the delivery
    // rounds every sample (decision 10 of `spec/engine-design.md`), not flushed.
    let smallest_normal = f64::from(f32::MIN_POSITIVE);
    for rate in audio_testkit::matrix::sample_rates() {
        let frames = usize::try_from(rate.hz() / 4).expect("a short render");
        let wide = render_in::<Binary64>(f32::MIN_POSITIVE, rate.hz(), frames);
        assert_eq!(wide[0].to_bits(), 0_u64, "+0 at phase 0");
        assert!(
            wide.iter().skip(1).all(|sample| sample.is_normal()),
            "binary64 at {} Hz: normal",
            rate.hz()
        );
        let samples = render_in::<Binary32>(f32::MIN_POSITIVE, rate.hz(), frames);
        let mut zeros = 0_u32;
        for (frame, &sample) in (0_u64..).zip(&samples) {
            let what = format!("frame {frame} at {} Hz", rate.hz());
            assert!(!sample.is_subnormal(), "{what}: {sample:e}");
            let exact = exact(f32::MIN_POSITIVE, rate.hz(), frame);
            if exact < smallest_normal {
                assert_eq!(sample.to_bits(), 0_u32, "{what}: +0");
                zeros += 1;
            } else {
                assert!(sample.is_normal(), "{what}: {sample:e}");
            }
        }
        // Below 2^-126 while 2π · frame · 2^-126 / rate < 2^-126: frame < rate / 2π.
        let crossing = f64::from(rate.hz()) / TAU;
        assert!(
            (f64::from(zeros) - crossing).abs() < 2.0_f64,
            "{zeros} zeros at {} Hz instead of about {crossing}",
            rate.hz()
        );
    }
}

#[test]
fn keeps_its_phase_zero_or_normal() {
    // The only recursive state of `osc~` is its binary64 phase: it is 0, a sum of
    // positive increments, or such a sum less 1 (exact, a multiple of 2^-52). So it is
    // either 0 or at least the smallest increment. A parameter keeps no frequency below
    // 2^-126 Hz, so the smallest it reaches is 2^-126 Hz at the highest rate (about
    // 2^-144.6); the loop also starts from the smallest positive binary32 frequency, which
    // a boundary would flush, at that rate (about 2^-167.6), still a normal binary64 value,
    // so that the bound holds with room: the phase never needs a flush, and the state is
    // written after every block.
    let fastest = SampleRate::new(SampleRate::MAX).expect("valid rate");
    let smallest =
        super::Osc::new::<Binary32, BLOCK_SIZE>(fastest, param(f64::from(f32::from_bits(1))));
    let increment = smallest.state().increment.raw();
    assert!(increment.is_normal(), "{increment:e}");
    // The wraps the loop reaches, counted, so that the domain is checked after phases that
    // wrapped as well as after phases that only grew (finding L6 of the light review of the
    // fixes of block 8 part 1).
    // Each frequency's wraps and the rates it ran at, counted by the loop itself.
    let frequencies = [0.0, f32::from_bits(1), f32::MIN_POSITIVE, 1.0, 20_000.0];
    let mut wraps = [0_u32; 5];
    let mut rates = [0_u32; 5];
    let frames = f64::from(u32::try_from(BLOCK_SIZE).unwrap_or(0));
    for (index, frequency) in frequencies.into_iter().enumerate() {
        for rate in audio_testkit::matrix::sample_rates() {
            rates[index] += 1;
            let mut osc = super::Osc::new(rate, param(f64::from(frequency)));
            let mut out: [Block<Binary32>; 1] = [Binary32::SILENCE];
            for _ in 0_u16..64_u16 {
                let (before, step) = (osc.state().phase.raw(), osc.state().increment.raw());
                Object::process(&mut osc, &[], &mut out);
                // A block wraps when its increments take its phase to a whole cycle.
                if before + step * frames >= 1.0_f64 {
                    wraps[index] += 1;
                }
                assert!(
                    matches!(
                        osc.state().phase.raw().classify(),
                        core::num::FpCategory::Zero | core::num::FpCategory::Normal
                    ),
                    "phase {:e} at {frequency:e} Hz and {} Hz",
                    osc.state().phase.raw(),
                    rate.hz()
                );
                let mut bytes = [0_u8; 16];
                assert_eq!(
                    audio_core::state::StateFields::write(osc.state(), &mut bytes),
                    Ok(()),
                    "{frequency:e} Hz and {} Hz",
                    rate.hz()
                );
            }
        }
    }
    // 20 kHz wraps in every one of its 64 blocks at every rate of the matrix, and no other
    // frequency ever wraps: 1 Hz reaches 0.512 cycle in its 4096 frames at 8 kHz.
    assert_eq!(
        wraps,
        [0, 0, 0, 0, 64 * rates[4]],
        "wraps by frequency, over {rates:?} rates"
    );
    // Every frequency ran at every rate of the matrix, none skipped.
    let matrix = u32::try_from(audio_testkit::matrix::SAMPLE_RATES.len()).expect("a small count");
    assert_eq!(rates, [matrix; 5], "the rates each frequency ran at");
}

#[test]
fn stays_below_four_cycles_per_sample() {
    // The precondition of `bound`: from 4 cycles per sample on, the increment rounds
    // by up to 2^-51 and the bound no longer holds.
    let highest = OSC.params()[0].maximum() / f64::from(SampleRate::MIN);
    assert!(highest < 4.0_f64, "{highest} cycles per sample");
}

/// Checks that an oscillator computing in `S` given the defaults of its box type plays 440 Hz.
fn defaults_to_440_hz_in<S: Sample>() {
    let rate = SampleRate::new(48_000).expect("valid rate");
    let osc = Spec::new(OSC);
    let mut with_default =
        <Box<dyn BoxInstance<S>> as Dispatch<S>>::create(rate, &ParamValues::defaults(&osc))
            .expect("a test build creates every box type");
    let explicit = ParamValues::of(&osc, &[param(440.0)]).expect("440 Hz within range");
    let mut with_440 = <Box<dyn BoxInstance<S>> as Dispatch<S>>::create(rate, &explicit)
        .expect("a test build creates every box type");
    let (mut default_out, mut explicit_out) = ([S::SILENCE], [S::SILENCE]);
    with_default.process(&[], &mut default_out);
    with_440.process(&[], &mut explicit_out);
    assert_eq!(default_out, explicit_out, "same output");
}

#[test]
fn defaults_to_440_hz() {
    defaults_to_440_hz_in::<Binary64>();
    defaults_to_440_hz_in::<Binary32>();
}

#[test]
fn computes_its_angle_below_eight() {
    // The precondition of the binary32 term of `output_term`: the angle `2π · phase`,
    // with the phase below 1 (`keeps_its_phase_within_one_cycle_at_every_rate`), is below
    // 2π, so within [0, 8), where binary32 values are at most 2^-21 apart.
    let largest = to_binary32(TAU);
    let below_eight = f32::from_bits(8.0_f32.to_bits() - 1);
    assert!(largest <= below_eight, "{largest}");
    assert_eq!(
        f64::from(below_eight),
        8.0_f64 - libm::exp2(-21.0),
        "the spacing of [4, 8)"
    );
}

/// The known-answer vectors of the measurements, whose `sine_error_bounds` the oracle's
/// `sineErrorBound` reads too: one derivation, checked in both languages.
const VECTORS: &str = include_str!("../../../spec/measurement-vectors.json");

#[test]
fn bounds_binary32_sines_only_for_amplitudes_exact_in_binary32() {
    // The binary32 formula counts the rounding of a gain after the sine once: its domain is
    // amplitudes exact in binary32, which every binary32 vector must lie in.
    let vectors: serde_json::Value = serde_json::from_str(VECTORS).expect("valid JSON");
    let binary32: Vec<f64> = vectors["sine_error_bounds"]
        .as_array()
        .expect("bounds")
        .iter()
        .filter(|vector| vector["format"].as_str() == Some(RenderFormat::Binary32.name()))
        .map(|vector| vector["amplitude"].as_f64().expect("an amplitude"))
        .collect();
    assert!(!binary32.is_empty(), "binary32 vectors");
    for amplitude in binary32 {
        let narrowed = Binary32::from_binary64(Binary64::new(amplitude)).to_binary64();
        assert_eq!(
            narrowed.bits(),
            amplitude.to_bits(),
            "{amplitude:e} is exact in binary32"
        );
    }
}

#[test]
fn bounds_its_error_like_the_shared_vectors() {
    let vectors: serde_json::Value = serde_json::from_str(VECTORS).expect("valid JSON");
    let list = vectors["sine_error_bounds"].as_array().expect("bounds");
    for (format, count) in RenderFormat::ALL.into_iter().zip([3_usize, 4, 3]) {
        let full_scale: Vec<_> = list
            .iter()
            .filter(|vector| {
                vector["amplitude"].as_f64() == Some(1.0_f64)
                    && vector["format"].as_str() == Some(format.name())
            })
            .collect();
        assert_eq!(
            full_scale.len(),
            count,
            "every full-scale vector of {format}"
        );
        for vector in full_scale {
            let frames = u32::try_from(vector["frames"].as_u64().expect("frames")).expect("u32");
            let wanted = vector["bound"].as_f64().expect("a bound");
            let derived = bound(format, frames);
            assert!(
                (derived - wanted).abs() <= wanted * 1e-15_f64,
                "{format}, {frames} frames: {derived} instead of {wanted}"
            );
        }
    }
}

/// The frames each measurement of `osc~` renders: 8192, about a second at 8 kHz, so
/// every frequency below is at least five bins from DC and Nyquist at every rate.
const MEASURED_FRAMES: u32 = 8_192;

/// The mean square of the rounding of a full-scale sine to binary32, its errors spread
/// uniformly over an ulp, `ulp² / 12`: `p_k = (2/π)(asin 2^(1-k) - asin 2^-k)` of the
/// samples of a sine lie in `[2^-k, 2^(1-k))`, where the ulp is `2^(-k-23)`; the terms
/// beyond `k = 60` are below 2^-160 of the sum.
fn output_rounding_power() -> f64 {
    (1_u32..=60_u32)
        .map(|octave| {
            let top = libm::exp2(-f64::from(octave) + 1.0_f64);
            let share =
                2.0_f64 / core::f64::consts::PI * (libm::asin(top) - libm::asin(top / 2.0_f64));
            let ulp = libm::exp2(-f64::from(octave) - 23.0_f64);
            share * ulp * ulp / 12.0_f64
        })
        .sum()
}

/// The mean square of the error of a binary32 sine from the rounding of its angle `x`,
/// uniform over `[0, 2π)`, to binary32, spread uniformly over the ulp of `x`: the sine
/// moves by `cos x` times it, so `(1/2π) ∫ cos²(x) ulp(x)² / 12 dx`, octave by octave,
/// with `∫ cos² = x/2 + sin(2x)/4` and an ulp of `2^(k-23)` in `[2^k, 2^(k+1))`; the
/// octaves below `2^-60` add less than 2^-140 of the sum.
fn angle_rounding_power() -> f64 {
    let integral = |x: f64| x / 2.0_f64 + libm::sin(2.0_f64 * x) / 4.0_f64;
    let sum: f64 = (-60_i32..=2_i32)
        .map(|octave| {
            let low = libm::exp2(f64::from(octave));
            let high = if octave == 2_i32 { TAU } else { 2.0_f64 * low };
            let ulp = libm::exp2(f64::from(octave) - 23.0_f64);
            (integral(high) - integral(low)) * ulp * ulp / 12.0_f64
        })
        .sum();
    sum / TAU
}

/// The THD+N a non-periodic full-scale sine of `format` is predicted to measure, from
/// its rounding spread uniformly (`spec/measurements.md`, "Thresholds of `osc~`"): the
/// binary32 rounding of its value, and in binary32 that of its angle too; `None` in
/// binary64, whose error is below the floor of the measurements (by a factor of about 2.5,
/// `bounds_its_binary64_error_below_the_floor`).
fn predicted_thd_plus_n(format: RenderFormat) -> Option<f64> {
    let power = match format {
        RenderFormat::Binary64 => return None,
        RenderFormat::Binary64AsBinary32 => output_rounding_power(),
        RenderFormat::Binary32 => output_rounding_power() + angle_rounding_power(),
    };
    Some(10.0_f64 * libm::log10(power / 0.5_f64))
}

/// How far, in dB, a measured THD+N may lie from [`predicted_thd_plus_n`], by format: the
/// measured distribution over the deterministic domain of
/// `measures_within_its_derived_thresholds_at_every_rate` (the 8 rates of the matrix, the 4
/// spread frequencies, 8192 frames), rounded outward to 0.05 dB. Measured: binary64 given as
/// binary32 from -0.055 to +0.057 dB; binary32 from -0.251 to +0.124 dB, biased low at 0.0007
/// cycle per sample, whose 5.7 periods leave the angles not uniform (the prediction assumes
/// they are; roadmap #12 step 19 computes it from the actual angles). A change of the rounding
/// or of the sine kernel moving a level by more than that shows.
fn prediction_band(format: RenderFormat) -> (f64, f64) {
    match format {
        RenderFormat::Binary32 => (-0.30_f64, 0.15_f64),
        RenderFormat::Binary64 | RenderFormat::Binary64AsBinary32 => (-0.10_f64, 0.10_f64),
    }
}

#[test]
fn measures_within_its_derived_thresholds_at_every_rate() {
    // The thresholds of `osc~` (`spec/measurements.md`, "Thresholds of `osc~`"): the
    // bounds of a signal within `bound(format, frames)` per sample of the ideal full-scale
    // sine, for the fits and the window of each measurement, in every render format. At
    // every rate of the matrix: low, mid and near-Nyquist frequencies, all fractional
    // (they rarely repeat), a quarter of the rate, and a periodic case where the rounding
    // falls into a few harmonics.
    let predicted = predicted_thd_plus_n(RenderFormat::Binary64AsBinary32);
    assert!(
        predicted.is_some_and(|level| (level + 153.73_f64).abs() < 0.01_f64),
        "{predicted:?}"
    );
    for format in RenderFormat::ALL {
        for rate in audio_testkit::matrix::sample_rates() {
            let hz = f64::from(rate.hz());
            let mut cases: Vec<(f64, bool)> = [0.000_7_f64, 0.022_9_f64, 0.287_1_f64, 0.499_3_f64]
                .iter()
                .map(|cycles| (cycles * hz, true))
                .collect();
            cases.push((hz / 4.0_f64, false));
            cases.push((hz / 8.0_f64, false));
            for (wanted, spread) in cases {
                measures_within_its_thresholds(format, rate, to_binary32(wanted), spread);
            }
        }
    }
}

/// Measures `osc~` at `frequency` Hz in `format` at `rate` and holds every level to its
/// bound; `spread` when its rounding is spread (not periodic), where the THD+N is
/// predicted.
fn measures_within_its_thresholds(
    format: RenderFormat,
    rate: SampleRate,
    frequency: f32,
    spread: bool,
) {
    let samples = render_at(format, frequency, rate.hz(), 8_192);
    let what = format!("{format}: {frequency} Hz at {} Hz", rate.hz());
    let measured =
        audio_testkit::measure::measure(&samples, rate, f64::from(frequency)).expect(&what);
    let bounds =
        audio_testkit::measure::sine_bounds(1.0_f64, bound(format, MEASURED_FRAMES), &measured)
            .expect(&what);
    assert!(
        measured.thd_plus_n <= bounds.thd_plus_n,
        "{what}: THD+N {} above {}",
        measured.thd_plus_n,
        bounds.thd_plus_n
    );
    assert!(
        measured.sfdr >= bounds.sfdr,
        "{what}: SFDR {} below {}",
        measured.sfdr,
        bounds.sfdr
    );
    let harmonics = measured.harmonics.as_ref().expect(&what);
    let limits = bounds.harmonics.expect(&what);
    assert!(
        harmonics.snr >= limits.snr,
        "{what}: SNR {} below {}",
        harmonics.snr,
        limits.snr
    );
    for level in [harmonics.thd, harmonics.aliasing].into_iter().flatten() {
        // The aliasing law: below Nyquist, no aliased component of harmonics 2 to
        // `HARMONICS` above the floor of the output; past them the law states nothing.
        assert!(
            level <= limits.thd,
            "{what}: {level} dB above {}",
            limits.thd
        );
    }
    match predicted_thd_plus_n(format) {
        // The gap to the bound explained: uniform rounding, within the band of the format.
        Some(predicted) if spread => {
            let (low, high) = prediction_band(format);
            assert!(
                (low..=high).contains(&(measured.thd_plus_n - predicted)),
                "{what}: THD+N {} instead of {predicted} within [{low}, {high}] dB",
                measured.thd_plus_n
            );
        }
        Some(_) => {}
        // In binary64, the error of the sine is below what the measurements can
        // resolve: its levels are those of the floor of the measurements alone.
        None => {
            let floor =
                audio_testkit::measure::sine_bounds(1.0_f64, 0.0_f64, &measured).expect(&what);
            assert!(
                measured.thd_plus_n <= floor.thd_plus_n,
                "{what}: THD+N {} above the floor {}",
                measured.thd_plus_n,
                floor.thd_plus_n
            );
        }
    }
}

#[test]
fn bounds_its_binary64_error_below_the_floor() {
    // The numbers of `spec/measurements.md` for binary64 over the measured frames: the
    // error bound of a full-scale sine, about 1.14e-11 (above 10^-11), lies below the floor
    // of the measurements of a full-scale sine, `FLOOR · (peak + Σ|c|)` with a peak of 1 and
    // one coefficient of 1, about 2.9e-11, by a factor of about 2.5 only.
    let error = bound(RenderFormat::Binary64, MEASURED_FRAMES);
    let floor = audio_testkit::measure::FLOOR * 2.0_f64;
    assert!((1.135e-11_f64..1.145e-11_f64).contains(&error), "{error}");
    assert!((2.905e-11_f64..2.915e-11_f64).contains(&floor), "{floor}");
    assert!(
        (2.5_f64..2.6_f64).contains(&(floor / error)),
        "{}",
        floor / error
    );
}

#[test]
fn has_the_thresholds_of_each_render_format() {
    // The numbers `spec/measurements.md` gives for 8192 frames, from the bounds of an
    // orthogonal fit at the floor of a full-scale signal and the window's ENBW: the
    // THD+N bound, the SFDR bound and the gap from the bound to the predicted THD+N.
    let rate = SampleRate::new(8_000).expect("valid rate");
    for (format, thd_plus_n, sfdr, gap) in [
        (RenderFormat::Binary64, -204.8_f64, 198.8_f64, None),
        (
            RenderFormat::Binary64AsBinary32,
            -147.5_f64,
            141.5_f64,
            Some(6.2_f64),
        ),
        (
            RenderFormat::Binary32,
            -127.5_f64,
            121.5_f64,
            Some(13.4_f64),
        ),
    ] {
        let samples = render_at(format, 1_000.0, 8_000, 8_192);
        let measured =
            audio_testkit::measure::measure(&samples, rate, 1_000.0_f64).expect("measurable");
        let bounds =
            audio_testkit::measure::sine_bounds(1.0_f64, bound(format, MEASURED_FRAMES), &measured)
                .expect("bounded");
        assert!(
            (bounds.thd_plus_n - thd_plus_n).abs() < 0.05_f64,
            "{format}: {}",
            bounds.thd_plus_n
        );
        assert!(
            (bounds.sfdr - sfdr).abs() < 0.05_f64,
            "{format}: {}",
            bounds.sfdr
        );
        assert_eq!(
            predicted_thd_plus_n(format).map(|predicted| (bounds.thd_plus_n
                - predicted
                - gap.unwrap_or(0.0_f64))
            .abs()
                < 0.1_f64),
            gap.map(|_| true),
            "{format}: the gap"
        );
    }
}

/// `body` run as on a host of the mode `host`, the one call of `as_host` in this file: the
/// forced mode is test support, which Clippy refuses anywhere else (`clippy.toml`), so this
/// expectation also proves the lint fires. Gives the mode read back, as `as_host` does.
#[expect(
    clippy::disallowed_methods,
    reason = "the output rounded just before its flush is measured under each host's flush mode on purpose, through this helper only"
)]
fn on_host<R>(host: fpenv::host::Word, body: impl FnOnce() -> R) -> (fpenv::host::Word, R) {
    fpenv::host::as_host(host, body)
}

/// Two phases whose angle `2π · phase`, in binary64, lies just below 2^-126, one in each
/// half of [2^-126 − 2^-150, 2^-126) (`spec/limitations.md`), with the exact distance of
/// that angle below 2^-126, in units of 2^-152, each angle in the middle of its half:
/// - 2^-126 − 3 · 2^-152, in the lower half [2^-126 − 2^-150, 2^-126 − 2^-151): rounded to
///   binary32, the smallest normal in IEEE arithmetic and a zero under every flush, since it
///   stays below 2^-126 when rounded to 24 bits;
/// - 2^-126 − 2^-152, in the upper half [2^-126 − 2^-151, 2^-126): the smallest normal in
///   IEEE arithmetic and under a flush that decides tininess after rounding, a zero under
///   one that decides it before.
///
/// Each with whether a flush deciding tininess after rounding gives a zero.
const PHASES_BELOW_NORMAL: [(u64, u32, bool); 2] = [
    (0x37e4_5f30_5e82_6431, 3, true),
    (0x37e4_5f30_68b1_fc67, 1, false),
];

/// The bits of a binary32 frame of an oscillator at `phase`, under the mode `host`, with the
/// mode read back: the box's own arithmetic, the sine of the angle rounded to binary32 and
/// flushed.
fn frame_on(host: fpenv::host::Word, phase: Binary64) -> (fpenv::host::Word, u32) {
    let mut osc = super::Phase {
        phase,
        increment: Binary64::ZERO,
    };
    on_host(host, || osc.frame::<Binary32>().raw().to_bits())
}

/// The modes of this architecture's processors that flush subnormal results, each with its
/// name, the bits of it a processor may lack, and whether it decides tininess before
/// rounding (a zero in either half of the range) or after (a zero in the lower half only),
/// with and without those bits.
#[cfg(target_arch = "x86_64")]
const FLUSH_MODES: [(&str, fpenv::host::Word, fpenv::host::Word, bool, bool); 1] = [(
    "FTZ and DAZ: tiny only after rounding",
    fpenv::host::FLUSHING,
    0,
    false,
    false,
)];

/// The modes of this architecture's processors that flush subnormal results, each with its
/// name, the bits of it a processor may lack, and whether it decides tininess before
/// rounding (a zero in either half of the range) or after (a zero in the lower half only),
/// with and without those bits. FIZ (bit 0) and AH (bit 1, `FEAT_AFP`),
/// which an Apple M2 reads back as zero: FIZ flushes subnormal inputs, none here; AH makes FZ
/// decide tininess after rounding.
#[cfg(target_arch = "aarch64")]
const FLUSH_MODES: [(&str, fpenv::host::Word, fpenv::host::Word, bool, bool); 3] = [
    (
        "FZ, AH clear: tiny before rounding",
        fpenv::host::FLUSH_TO_ZERO,
        0,
        true,
        true,
    ),
    (
        "FZ, FZ16 and FIZ: tiny before rounding",
        fpenv::host::FLUSHING,
        0x1,
        true,
        true,
    ),
    (
        "FZ with AH: tiny only after rounding",
        fpenv::host::FLUSH_TO_ZERO | 0x2,
        0x2,
        false,
        true,
    ),
];

/// Only the positive side is reachable: a binary32 output rounds into (−2^-126, 0) only from
/// an angle whose sine is that small and negative, near π or 2π, where no binary32 angle
/// stands closer than about 2^-24 (`reaches_no_negative_output_below_the_smallest_normal`).
#[test]
fn gives_an_output_rounded_below_the_smallest_normal_as_each_host_flushes() {
    let smallest_normal = 0x0080_0000_u32;
    // 2^-126 and 2^-152, in binary64.
    let (normal, unit) = (
        f64::from_bits(0x3810_0000_0000_0000),
        f64::from_bits(0x3670_0000_0000_0000),
    );
    for (bits, below, zeroed_after) in PHASES_BELOW_NORMAL {
        let phase = f64::from_bits(bits);
        // The angle, in the test's own binary64 product (IEEE, the default mode), stands
        // `below` units of 2^-152 under 2^-126 to within a hundredth of a unit, the middle
        // of its half, a half-unit from each of its ends; 2^-126 − angle is exact, the two
        // within a factor of two of each other.
        let distance = (normal - TAU * phase) / unit;
        assert!(
            (distance - f64::from(below)).abs() < 0.01_f64,
            "{phase:e}: {distance} units below 2^-126, not {below}"
        );
        let (default, ieee) = frame_on(fpenv::host::DEFAULT, param(phase));
        assert_eq!(
            // Only the bits that flush: the default word of x86_64 holds the exception masks,
            // which `FLUSHING` sets too.
            default & fpenv::host::FLUSHING & !fpenv::host::DEFAULT,
            0,
            "no flush in the default mode"
        );
        assert_eq!(
            ieee, smallest_normal,
            "{phase:e}: rounded up to the smallest normal by IEEE"
        );
        for (name, word, optional, before, without) in FLUSH_MODES {
            let (set, given) = frame_on(fpenv::host::DEFAULT | word, param(phase));
            assert_eq!(
                set & fpenv::host::FLUSH_TO_ZERO,
                fpenv::host::FLUSH_TO_ZERO,
                "{name}: flush-to-zero set"
            );
            let tiny_before = if set & word == word {
                before
            } else {
                assert_eq!(
                    word & !set,
                    optional,
                    "{name}: only its optional bits lacking"
                );
                without
            };
            let zeroed = tiny_before || zeroed_after;
            assert_eq!(
                given,
                if zeroed { 0 } else { smallest_normal },
                "{phase:e}, {name}"
            );
        }
    }
}

#[test]
fn rounds_no_binary64_output_below_the_smallest_normal_from_a_normal_phase() {
    // A binary64 frame gives the sine of `2π · phase` itself, with no rounding to another
    // format: from the smallest normal phase, the angle is above 2^-1020 (2π > 4), and the
    // sine of an angle below 1 is above five sixths of it, far above the smallest normal; a
    // zero phase gives zero. So no binary64 output of the box rounds into [2^-1022 − 2^-1075,
    // 2^-1022), the phase being zero or normal (`keeps_its_phase_zero_or_normal`).
    let angle = TAU * f64::MIN_POSITIVE;
    assert!(
        angle > f64::from_bits(0x0030_0000_0000_0000),
        "{angle:e} above 2^-1020"
    );
    assert!(
        angle * 5.0_f64 / 6.0_f64 > 2.0_f64 * f64::MIN_POSITIVE,
        "{angle:e}"
    );
    // And the box's own frame from that phase is normal.
    let mut osc = super::Phase {
        phase: param(f64::MIN_POSITIVE),
        increment: Binary64::ZERO,
    };
    let sample: Binary64 = osc.frame();
    assert!(sample.raw() >= f64::MIN_POSITIVE, "{:e}", sample.raw());
    // Near π and 2π, the other zeros of the sine: the binary64 angles these phases give
    // stand between 2^-53 and 2^-49 from them (π and 2π being irrational), and so does the
    // box's output, far above the smallest normal. Its frames at one half, its neighbors, and
    // the largest phase below one, each above 2^-60 in magnitude.
    for phase_bits in [
        0x3fdf_ffff_ffff_ffff_u64,
        0x3fe0_0000_0000_0000,
        0x3fe0_0000_0000_0001,
        0x3fef_ffff_ffff_ffff,
    ] {
        let mut near = super::Phase {
            phase: param(f64::from_bits(phase_bits)),
            increment: Binary64::ZERO,
        };
        let output: Binary64 = near.frame();
        assert!(
            output.raw().abs() > f64::from_bits(0x3c30_0000_0000_0000),
            "{phase_bits:#x}: {:e} above 2^-60",
            output.raw()
        );
    }
}

#[test]
fn reaches_no_negative_output_below_the_smallest_normal() {
    // A negative sine needs an angle in (π, 2π]: the phase is below 1, so the binary64 angle
    // is below 2π, and its binary32 rounding at most the nearest binary32 to 2π. There the
    // sine is that small only near π and 2π; |sin a| ≥ (2/π)·|a − kπ| within π/2 of kπ.
    // Each binary32 angle next to kπ stands at least 2^-25 from it, the sine of it then
    // above 2^-26, far from the smallest normal (2^-126). π in binary64 is within 2^-51 of
    // π, far below the distances checked.
    for times in [1.0_f64, 2.0_f64] {
        let multiple = times * core::f64::consts::PI;
        let nearest = to_binary32(multiple);
        for angle in [
            f32::from_bits(nearest.to_bits().saturating_sub(1)),
            nearest,
            f32::from_bits(nearest.to_bits().saturating_add(1)),
        ] {
            let distance = (f64::from(angle) - multiple).abs();
            assert!(
                distance > f64::from_bits(0x3e60_0000_0000_0000),
                "{angle:e} from {times}π: {distance:e}"
            );
            assert!(
                distance * 2.0_f64 / core::f64::consts::PI > f64::from_bits(0x3e50_0000_0000_0000),
                "{angle:e}: its sine above 2^-26"
            );
            // And the box's own frame at the phase whose angle rounds to it, the phase kept
            // below one: no phase reaches an angle above 2π, so the nearest binary32 to 2π and
            // the one above it both give the largest phase below one, whose angle rounds to
            // that nearest one. Each frame is above 2^-26 in magnitude.
            let below_one = f64::from_bits(0x3fef_ffff_ffff_ffff);
            let reached = f64::from(angle) / TAU;
            let phase = if reached < below_one {
                reached
            } else {
                below_one
            };
            let mut osc = super::Phase {
                phase: param(phase),
                increment: Binary64::ZERO,
            };
            let sample: Binary32 = osc.frame();
            assert!(
                f64::from(sample.raw().abs()) > f64::from_bits(0x3e50_0000_0000_0000),
                "{angle:e} (phase {phase:e}): the box's output {:e} above 2^-26",
                sample.raw()
            );
        }
    }
}

#[test]
fn keys_its_record_on_its_name_algorithm_and_sample_type() {
    use audio_core::state::{BoxType, RecordKey};
    use audio_core::{AlgorithmVersion, Precision};
    // The key of a built-in instance, derived from its spec and the type it computes in, so that
    // its name, algorithm and precision cannot disagree with the instance's, its rate given by its
    // caller (finding C15 of the deep review of block 8 part 1); `RecordKey::of` also builds a key
    // whole, as compared below.
    let rate = SampleRate::new(44_100).expect("a rate of the matrix");
    for (key, precision) in [
        (
            RecordKey::of_spec::<Binary32>(&OSC, rate),
            Precision::Binary32,
        ),
        (
            RecordKey::of_spec::<Binary64>(&OSC, rate),
            Precision::Binary64,
        ),
    ] {
        assert_eq!(
            key,
            RecordKey::of(
                BoxType::BuiltIn("osc~"),
                AlgorithmVersion::FIRST,
                precision,
                rate
            )
        );
    }
}

#[test]
fn holds_each_driven_frame_to_its_own_bound() {
    // A sample early in a long render, beyond its own frame's bound but within the last
    // frame's, which one bound for every frame admitted (finding C29 of the deep review of
    // block 8 part 1, the approved fix of finding C85 of the catch-up review of the audio
    // engine).
    for format in RenderFormat::ALL {
        let expected = vec![0.0_f64; 4_096];
        let mut samples = expected.clone();
        let early = f64::midpoint(driven_bound(format, 1), driven_bound(format, 4_096));
        assert!(
            early - REFERENCE_ERROR > driven_bound(format, 1),
            "{format}: past the first"
        );
        assert!(
            early + REFERENCE_ERROR < driven_bound(format, 4_096),
            "{format}: within the last"
        );
        samples[0] = early;
        assert_eq!(
            first_beyond(&samples, &expected, format),
            Some(0),
            "{format}"
        );
        let mut late = expected.clone();
        late[4_095] = early;
        assert_eq!(
            first_beyond(&late, &expected, format),
            None,
            "{format}: late"
        );
    }
}

/// A ramp from 440 Hz in steps of 2^-30 Hz, one per frame: binary64 values no binary32
/// holds, each a multiple of `2^-DRIVEN_SCALE` Hz.
fn fine_ramp(frames: u32) -> Vec<f64> {
    (0..frames)
        .map(|frame| 440.0_f64 + f64::from(frame) * libm::exp2(-30.0))
        .collect()
}

#[test]
fn stays_exact_driven_by_binary64_frequencies_no_binary32_holds() {
    // The values a ramp drives, finer than binary32's: a body that rounded them through
    // binary32 before dividing would drift by 2^-30 Hz a frame (finding C29 of the deep
    // review of block 8 part 1, the approved fix of finding C113 of the catch-up review of
    // the audio engine).
    let frequencies = fine_ramp(4_096);
    assert!(
        frequencies
            .iter()
            .skip(1)
            .all(|&frequency| f64::from(to_binary32(frequency)).to_bits() != frequency.to_bits()),
        "no binary32 value"
    );
    for rate in audio_testkit::matrix::sample_rates() {
        assert_exact_driven(&frequencies, rate);
    }
    // The cheat: the same ramp rounded through binary32, which the reference refuses.
    let rate = SampleRate::new(48_000).expect("valid rate");
    let rounded: Vec<f64> = frequencies
        .iter()
        .map(|&frequency| f64::from(to_binary32(frequency)))
        .collect();
    let expected = exact_driven(&frequencies, rate.hz());
    let cheat = exact_driven(&rounded, rate.hz());
    assert!(
        first_beyond(&cheat, &expected, RenderFormat::Binary64).is_some(),
        "the binary32 rounding refused"
    );
}

#[test]
fn reduces_binary64_frequencies_exactly() {
    // 440 + 2^-30 Hz is (440 · 2^30 + 1) · 2^-30; 1 is 1 · 2^0; 2^-1074 the least.
    assert_eq!(
        dyadic_wide(440.0_f64 + libm::exp2(-30.0)),
        (472_446_402_561_u128, -30_i32)
    );
    assert_eq!(dyadic_wide(1.0), (1_u128, 0_i32));
    assert_eq!(dyadic_wide(20_000.0), (625_u128, 5_i32));
    assert_eq!(dyadic_wide(f64::from_bits(1)), (1_u128, -1074_i32));
    assert_eq!(dyadic_wide(f64::MIN_POSITIVE), (1_u128, -1022_i32));
}
