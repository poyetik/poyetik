//! Tests of the ramps (`spec/measurements.md`, "Ramps").

extern crate alloc;

use alloc::string::ToString;
use alloc::vec::Vec;

use super::{MAX_RAMP_FRAMES, Ramp, RampError, Shape, ramp_frames};
use crate::SampleRate;

/// A frame of a ramp and its value.
type Frame = (u64, f64);

/// Every rate of the shared test matrix.
fn rates() -> Vec<SampleRate> {
    let json: serde_json::Value =
        serde_json::from_str(include_str!("../../../conformance/test-matrix.json"))
            .expect("valid JSON");
    json["sample_rates"]
        .as_array()
        .expect("a list of rates")
        .iter()
        .map(|hz| {
            SampleRate::new(u32::try_from(hz.as_u64().expect("a whole number")).expect("a u32"))
                .expect("a supported rate")
        })
        .collect()
}

/// Ends a ramp is built with: zeros of both signs, the least normal binary32 magnitude, a
/// subnormal one (flushed), small and large values of both signs, and the widest pair whose
/// width is finite.
const ENDS: [f64; 12] = [
    0.0,
    -0.0,
    1.0,
    -1.0,
    1.175_494_350_822_287_5e-38,
    -1.0e-40,
    0.25,
    440.0,
    -20_000.0,
    1.0e300,
    -1.0e300,
    8.988_465_674_311_579e307,
];

/// Frame counts: the shortest, small odd and even ones, a prime, powers of two around a
/// block, and the longest.
const FRAMES: [u64; 9] = [1, 2, 3, 7, 64, 127, 4_097, 1 << 33, MAX_RAMP_FRAMES];

/// The frames of a ramp of `frames` checked whole: every one up to 4,096 from each end, and
/// a few between.
fn checked_frames(frames: u64) -> Vec<u64> {
    let mut checked: Vec<u64> = (0..=frames.min(4_096)).collect();
    checked.extend(frames.saturating_sub(4_096)..=frames.saturating_add(2));
    checked.extend([
        frames / 3,
        frames / 2,
        (frames / 2).saturating_add(1),
        frames.saturating_sub(frames / 7),
    ]);
    checked.sort_unstable();
    checked.dedup();
    checked
}

/// `value` with a magnitude below 2^-126 replaced by a zero of its sign, written apart from
/// the code under test: what the boundary makes of it.
fn flushed(value: f64) -> f64 {
    if value != 0.0 && value.abs() < 1.175_494_350_822_287_5e-38 {
        0.0_f64.copysign(value)
    } else {
        value
    }
}

#[test]
fn lands_on_its_target_at_its_last_frame_and_after() {
    for &start in &ENDS {
        for &target in &ENDS {
            for &frames in &FRAMES {
                let ramp = Ramp::linear(start, target, frames).expect("a ramp");
                for frame in [frames, frames + 1, u64::MAX] {
                    assert_eq!(
                        ramp.value(frame).to_bits(),
                        flushed(target).to_bits(),
                        "{start} to {target} over {frames}: frame {frame} is the target"
                    );
                }
                assert_eq!(ramp.frames(), frames, "its frames");
            }
        }
    }
}

#[test]
fn starts_from_its_start_flushed_at_frame_zero() {
    for &start in &ENDS {
        for &target in &ENDS {
            let ramp = Ramp::linear(start, target, 7).expect("a ramp");
            assert_eq!(
                ramp.value(0).to_bits(),
                flushed(start).to_bits(),
                "{start} to {target}: frame 0 is the start"
            );
        }
    }
}

#[test]
fn stays_between_its_ends_and_never_goes_back() {
    for &start in &ENDS {
        for &target in &ENDS {
            let (low, high) = if flushed(start) <= flushed(target) {
                (flushed(start), flushed(target))
            } else {
                (flushed(target), flushed(start))
            };
            let rises = flushed(start) <= flushed(target);
            for &frames in &FRAMES {
                let ramp = Ramp::linear(start, target, frames).expect("a ramp");
                let values: Vec<(u64, f64)> = checked_frames(frames)
                    .into_iter()
                    .map(|frame| (frame, ramp.value(frame)))
                    .collect();
                let outside: Vec<&(u64, f64)> = values
                    .iter()
                    .filter(|(_, value)| !(low <= *value && *value <= high))
                    .collect();
                assert_eq!(
                    outside,
                    Vec::<&(u64, f64)>::new(),
                    "{start} to {target} over {frames}: every frame between the ends"
                );
                let back: Vec<(&Frame, &Frame)> = values
                    .iter()
                    .zip(values.iter().skip(1))
                    .filter(|(before, after)| {
                        if rises {
                            after.1 < before.1
                        } else {
                            after.1 > before.1
                        }
                    })
                    .collect();
                assert_eq!(
                    back,
                    Vec::<(&Frame, &Frame)>::new(),
                    "{start} to {target} over {frames}: no frame goes back"
                );
            }
        }
    }
}

#[test]
fn computes_each_frame_from_its_index() {
    // Values computed apart: dyadic fractions, exact, and the binary64 nearest a third and
    // two thirds (Python's `1/3`, `2/3`).
    let cases: [(f64, f64, u64, &[f64]); 4] = [
        (0.0, 1.0, 4, &[0.0, 0.25, 0.5, 0.75, 1.0]),
        (
            3.0,
            -1.0,
            8,
            &[3.0, 2.5, 2.0, 1.5, 1.0, 0.5, 0.0, -0.5, -1.0],
        ),
        (
            0.0,
            1.0,
            3,
            &[
                0.0,
                f64::from_bits(0x3fd5_5555_5555_5555),
                f64::from_bits(0x3fe5_5555_5555_5555),
                1.0,
            ],
        ),
        (5.0, 6.0, 1, &[5.0, 6.0]),
    ];
    for (start, target, frames, expected) in cases {
        let ramp = Ramp::linear(start, target, frames).expect("a ramp");
        let values: Vec<u64> = (0..=frames)
            .map(|frame| ramp.value(frame).to_bits())
            .collect();
        let bits: Vec<u64> = expected.iter().map(|value| value.to_bits()).collect();
        assert_eq!(values, bits, "{start} to {target} over {frames}");
    }
    // At the longest ramp, the frame before the last and the middle, from its index: a
    // product exact in both (2^50 - 1 below 2^53, its quotient by 2^50 exact).
    let longest = Ramp::linear(0.0, 1_024.0, MAX_RAMP_FRAMES).expect("the longest ramp");
    assert_eq!(
        longest.value(MAX_RAMP_FRAMES - 1).to_bits(),
        (1_024.0_f64 - 1_024.0 / 1_125_899_906_842_624.0).to_bits(),
        "the frame before the last"
    );
    assert_eq!(
        longest.value(1 << 49).to_bits(),
        512.0_f64.to_bits(),
        "the middle frame"
    );
    assert_eq!(
        longest.value(1 << 32).to_bits(),
        (1_024.0_f64 / 262_144.0).to_bits(),
        "frame 2^32"
    );
    assert_eq!(
        longest.value((1 << 32) + 1).to_bits(),
        (1_024.0_f64 * 4_294_967_297.0 / 1_125_899_906_842_624.0).to_bits(),
        "frame 2^32 + 1"
    );
}

#[test]
fn holds_its_start_between_equal_ends() {
    // Equal ends, as IEEE 754 compares them: every frame before the last is the start, the
    // last the target, never a zero of the other sign.
    for (start, target) in [
        (-0.0_f64, -0.0_f64),
        (0.0_f64, -0.0_f64),
        (-0.0_f64, 0.0_f64),
        (0.0_f64, 0.0_f64),
        (2.5_f64, 2.5_f64),
    ] {
        let ramp = Ramp::linear(start, target, 5).expect("a ramp");
        let values: Vec<u64> = (0..=5).map(|frame| ramp.value(frame).to_bits()).collect();
        let expected: Vec<u64> = [start, start, start, start, start, target]
            .iter()
            .map(|value: &f64| value.to_bits())
            .collect();
        assert_eq!(values, expected, "{start:?} to {target:?}");
    }
}

#[test]
fn flushes_its_ends_as_the_boundary_does() {
    let ramp = Ramp::linear(1.0e-40, -1.0e-40, 3).expect("a ramp");
    assert_eq!(
        ramp.value(0).to_bits(),
        0.0_f64.to_bits(),
        "a positive zero"
    );
    assert_eq!(
        ramp.value(1).to_bits(),
        0.0_f64.to_bits(),
        "held: equal ends once flushed"
    );
    assert_eq!(
        ramp.value(3).to_bits(),
        (-0.0_f64).to_bits(),
        "a negative zero"
    );
    let least = Ramp::linear(1.175_494_350_822_287_5e-38, 0.0, 2).expect("a ramp");
    assert_eq!(
        least.value(0).to_bits(),
        1.175_494_350_822_287_5e-38_f64.to_bits(),
        "2^-126 itself kept"
    );
}

#[test]
fn refuses_what_is_no_ramp() {
    let cases: [((f64, f64, u64), RampError, &str); 8] = [
        ((0.0, 1.0, 0), RampError::NoFrames, "a ramp has no frame"),
        (
            (0.0, 1.0, MAX_RAMP_FRAMES + 1),
            RampError::TooLong(1_125_899_906_842_625),
            "a ramp of 1125899906842625 frames is longer than the longest, 1125899906842624 frames",
        ),
        (
            (0.0, 1.0, u64::MAX),
            RampError::TooLong(u64::MAX),
            "a ramp of 18446744073709551615 frames is longer than the longest, 1125899906842624 frames",
        ),
        (
            (f64::NAN, 1.0, 1),
            RampError::NotFinite,
            "an end of a ramp is not finite",
        ),
        (
            (0.0, f64::INFINITY, 1),
            RampError::NotFinite,
            "an end of a ramp is not finite",
        ),
        (
            (f64::NEG_INFINITY, 0.0, 1),
            RampError::NotFinite,
            "an end of a ramp is not finite",
        ),
        (
            (f64::MAX, -f64::MAX, 1),
            RampError::Width,
            "a ramp's width, its target less its start, is not finite",
        ),
        (
            (-f64::MAX, f64::MAX, 1),
            RampError::Width,
            "a ramp's width, its target less its start, is not finite",
        ),
    ];
    for ((start, target, frames), error, text) in cases {
        assert_eq!(
            Ramp::linear(start, target, frames),
            Err(error),
            "{start} to {target} over {frames}"
        );
        assert_eq!(error.to_string(), text, "its words");
    }
    // The order of the refusals: the frames first, then the ends, then the width.
    assert_eq!(
        Ramp::linear(f64::NAN, 1.0, 0),
        Err(RampError::NoFrames),
        "no frame first"
    );
    assert_eq!(
        Ramp::linear(f64::NAN, 1.0, MAX_RAMP_FRAMES + 1),
        Err(RampError::TooLong(MAX_RAMP_FRAMES + 1)),
        "too long before the ends"
    );
    assert!(
        Ramp::linear(0.0, 1.0, MAX_RAMP_FRAMES).is_ok(),
        "the longest ramp is accepted"
    );
}

/// The frames of `microseconds` at `hz`, found apart from the code under test: the whole
/// number nearest `µs · hz / 10^6`, from the remainder of the division, a tie going up.
fn nearest_frames(microseconds: u64, hz: u32) -> u128 {
    // Below 2^96: no product of a u64 and a u32 wraps a u128.
    let exact = u128::from(microseconds).wrapping_mul(u128::from(hz));
    let below = exact / 1_000_000;
    // Half a million millionths of a frame is a tie.
    if exact % 1_000_000 < 500_000 {
        below
    } else {
        below.wrapping_add(1)
    }
}

#[test]
fn converts_microseconds_to_the_nearest_frames_at_every_rate() {
    let durations: [u64; 11] = [
        1,
        62,
        999,
        1_000,
        4_999,
        5_000,
        15_000,
        20_000,
        1_000_000,
        86_400_000_000,
        1 << 40,
    ];
    for rate in rates() {
        assert_eq!(
            ramp_frames(0, rate),
            Ok(0),
            "no duration, no ramp, at {} Hz",
            rate.hz()
        );
        for microseconds in durations {
            let nearest = nearest_frames(microseconds, rate.hz()).max(1);
            assert_eq!(
                ramp_frames(microseconds, rate).map(u128::from),
                Ok(nearest),
                "{microseconds} µs at {} Hz",
                rate.hz()
            );
        }
    }
}

#[test]
fn rounds_a_tie_up_and_a_short_duration_to_one_frame() {
    let rate = SampleRate::new(44_100).expect("a rate");
    // 5,000 µs at 44.1 kHz is 220.5 frames, 15,000 µs 661.5: ties, rounded up.
    assert_eq!(ramp_frames(5_000, rate), Ok(221), "a tie up");
    assert_eq!(ramp_frames(15_000, rate), Ok(662), "a tie up");
    assert_eq!(ramp_frames(4_999, rate), Ok(220), "below a tie, down");
    let slowest = SampleRate::new(8_000).expect("a rate");
    // 1 µs at 8 kHz is 0.008 frames, 62 µs 0.496 and 63 µs 0.504: at least one frame.
    assert_eq!(ramp_frames(1, slowest), Ok(1), "one frame at least");
    assert_eq!(ramp_frames(62, slowest), Ok(1), "one frame at least");
    assert_eq!(ramp_frames(63, slowest), Ok(1), "one frame");
    assert_eq!(ramp_frames(188, slowest), Ok(2), "1.504 frames");
}

#[test]
fn refuses_a_duration_beyond_the_longest_ramp() {
    let fastest = SampleRate::new(384_000).expect("a rate");
    // At 384 kHz, 2,932,031,007,402,667 µs is 2^50 + 0.128 frames and the next
    // microsecond 2^50 + 0.512 (Python's integers).
    assert_eq!(
        ramp_frames(2_932_031_007_402_667, fastest),
        Ok(MAX_RAMP_FRAMES),
        "the longest ramp"
    );
    assert_eq!(
        ramp_frames(2_932_031_007_402_668, fastest),
        Err(RampError::TooLong(MAX_RAMP_FRAMES + 1)),
        "one frame more"
    );
    assert_eq!(
        ramp_frames(u64::MAX, fastest),
        Err(RampError::TooLong(7_083_549_724_304_467_820)),
        "the longest duration"
    );
}

/// 2^-126, the smallest normal binary32 value, exactly: the least floor.
const NORMAL: f64 = 1.175_494_350_822_287_5e-38_f64;

/// 2^895, written from its bits: its ratio to 2^-126 is 2^1021, the largest a ramp takes.
const TOP: f64 = f64::from_bits(0x77e0_0000_0000_0000);

/// The distance in units in the last place between two finite binary64 values of one sign.
fn ulps(value: f64, other: f64) -> u64 {
    value.to_bits().abs_diff(other.to_bits())
}

#[test]
fn lands_exponentially_on_its_target_at_its_last_frame_and_after() {
    for (start, target, floor) in [
        (1.0_f64, 2.0_f64, None),
        (2.0_f64, 1.0_f64, None),
        (-1.0_f64, -8.0_f64, None),
        (0.5_f64, 0.0_f64, Some(1e-3_f64)),
        (0.0_f64, 0.5_f64, Some(1e-3_f64)),
        (-0.5_f64, -0.0_f64, Some(1e-3_f64)),
    ] {
        for frames in [1, 2, 7, 4_097] {
            let ramp = Ramp::exponential(start, target, frames, floor).expect("a ramp");
            assert_eq!(
                ramp.value(0).to_bits(),
                start.to_bits(),
                "{start} to {target}: frame 0"
            );
            for frame in [frames, frames + 1, u64::MAX] {
                assert_eq!(
                    ramp.value(frame).to_bits(),
                    target.to_bits(),
                    "{start} to {target} over {frames}: frame {frame}"
                );
            }
        }
    }
}

#[test]
fn stays_between_its_ends_and_never_goes_back_at_its_corners() {
    // The corners the spec names: the shortest and longest ramps, ratios at the extremes
    // of what a ramp accepts, both directions.
    let ends = [
        (1.0_f64, 2.0_f64),
        (NORMAL, 1.0_f64),
        (1.0_f64, NORMAL),
        // The largest ratio a ramp takes, 2^1021, and the least, 2^-1021.
        (NORMAL, TOP),
        (TOP, NORMAL),
        // The least magnitude an end keeps: one below it is flushed to a zero.
        (-3.0_f64, -NORMAL),
        (1e300_f64, 1e-6_f64),
    ];
    for (start, target) in ends {
        for frames in [1, 2, 3, 64, 4_097, 1 << 33_i32, MAX_RAMP_FRAMES] {
            let ramp = Ramp::exponential(start, target, frames, None).expect("a ramp");
            let (low, high) = if start < target {
                (start, target)
            } else {
                (target, start)
            };
            let mut last = ramp.value(0);
            for frame in checked_frames(frames) {
                let value = ramp.value(frame);
                assert!(
                    (low..=high).contains(&value),
                    "{start} to {target} over {frames}: frame {frame} is {value}"
                );
                let back = if start < target {
                    value < last
                } else {
                    value > last
                };
                assert!(
                    !back,
                    "{start} to {target} over {frames}: frame {frame} goes back"
                );
                last = value;
            }
        }
    }
}

#[test]
fn runs_through_its_floor_to_and_from_zero() {
    let floor = 1e-3_f64;
    // To zero: frame n − 1 is the floor itself, frame n a zero of the target's sign.
    let down = Ramp::exponential(0.5, 0.0, 10, Some(floor)).expect("a ramp to zero");
    assert_eq!(down.value(9).to_bits(), floor.to_bits());
    assert_eq!(down.value(10).to_bits(), 0.0_f64.to_bits());
    // From zero: zero at frame 0, the floor exactly at frame 1, of the target's sign.
    let up = Ramp::exponential(-0.0, -0.5, 10, Some(floor)).expect("a ramp from zero");
    assert_eq!(up.value(0).to_bits(), (-0.0_f64).to_bits());
    assert_eq!(up.value(1).to_bits(), (-floor).to_bits());
    assert_eq!(up.value(10).to_bits(), (-0.5_f64).to_bits());
    // One frame: no frame between.
    let one = Ramp::exponential(0.0, 0.5, 1, Some(floor)).expect("one frame");
    assert_eq!((one.value(0), one.value(1)), (0.0_f64, 0.5_f64));
}

#[test]
fn ramps_linearly_where_no_exponential_is_defined() {
    // A zero end without a floor, ends of opposite signs with or without one, and zeros at
    // both ends: the linear ramp's bits at every frame.
    for (start, target, floor) in [
        (0.0_f64, 1.0_f64, None),
        (1.0_f64, 0.0_f64, None),
        (-1.0_f64, 1.0_f64, None),
        (-1.0_f64, 1.0_f64, Some(1e-3_f64)),
        (0.0_f64, -0.0_f64, Some(1e-3_f64)),
    ] {
        let exponential = Ramp::exponential(start, target, 7, floor).expect("a ramp");
        let linear = Ramp::linear(start, target, 7).expect("a ramp");
        for frame in 0..=8 {
            assert_eq!(
                exponential.value(frame).to_bits(),
                linear.value(frame).to_bits(),
                "{start} to {target}, floor {floor:?}: frame {frame}"
            );
        }
    }
}

#[test]
fn computes_each_exponential_frame_from_its_index() {
    // 1 to 4 over 2 frames: frame 1 is exp(ln 4 / 2), 2 within an ulp (libm's exp and log
    // within an ulp each, a reviewed premise of libm).
    let ramp = Ramp::exponential(1.0, 4.0, 2, None).expect("a ramp");
    assert!(ulps(ramp.value(1), 2.0) <= 2, "{}", ramp.value(1));
    // Equal ends hold the start.
    let held = Ramp::exponential(2.5, 2.5, 9, None).expect("a ramp");
    assert!((0..9).all(|frame| held.value(frame).to_bits() == 2.5_f64.to_bits()));
}

#[test]
fn refuses_a_floor_or_a_ratio_it_cannot_ramp_through() {
    for floor in [
        f64::NAN,
        f64::INFINITY,
        0.0_f64,
        -1e-3_f64,
        NORMAL / 2.0_f64,
        f64::from_bits(NORMAL.to_bits() - 1),
        f64::from_bits(1),
    ] {
        assert_eq!(
            Ramp::exponential(1.0, 0.0, 4, Some(floor)),
            Err(RampError::Floor),
            "floor {floor}"
        );
    }
    // The least floor itself is a floor: 2^-126 at frame 3 of 4, zero at frame 4.
    let least = Ramp::exponential(1.0, 0.0, 4, Some(NORMAL)).expect("the least floor");
    assert_eq!(
        (least.value(3).to_bits(), least.value(4).to_bits()),
        (NORMAL.to_bits(), 0.0_f64.to_bits())
    );
    assert_eq!(
        Ramp::exponential(NORMAL, f64::MAX, 4, None),
        Err(RampError::Ratio)
    );
    assert_eq!(
        Ramp::exponential(f64::MAX, NORMAL, 4, None),
        Err(RampError::Ratio)
    );
    assert_eq!(
        Ramp::exponential(f64::MAX, 0.0, 4, Some(NORMAL)),
        Err(RampError::Ratio)
    );
    assert_eq!(
        RampError::Floor.to_string(),
        "a ramp's floor is not a finite number of at least 2^-126"
    );
    assert_eq!(
        RampError::Ratio.to_string(),
        "the ratio of an exponential ramp's ends, or of an end and its floor, is not from \
         2^-1021 to 2^1021 in magnitude"
    );
}

/// A ramp takes a ratio from 2^-1021 to 2^1021 in magnitude and refuses one beyond, alike on
/// every host (`spec/engine-design.md`, decision 11): within, every quotient is normal. The
/// cheat it refuses is the bound it replaced, a finite and non-zero quotient: one below
/// 2^-1022 is subnormal, kept by IEEE 754 and flushed to zero by a host that flushes, so that
/// the same change ramped on one host and jumped on the other.
#[test]
fn takes_a_ratio_from_its_least_to_its_largest_alike_on_every_host() {
    let after = f64::from_bits(TOP.to_bits() + 1);
    // 2^896 and 2^900: ratios to 2^-126 of 2^-1022, normal but under the least, and 2^-1026,
    // subnormal, which the finite and non-zero bound took.
    let (normal_under, subnormal) = (
        f64::from_bits(0x77f0_0000_0000_0000),
        f64::from_bits(0x7830_0000_0000_0000),
    );
    for (start, target, floor, taken) in [
        (TOP, NORMAL, None, true),
        (NORMAL, TOP, None, true),
        (-TOP, -NORMAL, None, true),
        (after, NORMAL, None, false),
        (NORMAL, after, None, false),
        (normal_under, NORMAL, None, false),
        (subnormal, NORMAL, None, false),
        (NORMAL, subnormal, None, false),
        // To and from zero, the ratio is the floor's to the other end.
        (TOP, 0.0_f64, Some(NORMAL), true),
        (0.0_f64, TOP, Some(NORMAL), true),
        (after, 0.0_f64, Some(NORMAL), false),
        (0.0_f64, -subnormal, Some(NORMAL), false),
    ] {
        let ramp = Ramp::exponential(start, target, 4, floor);
        if taken {
            assert!(ramp.is_ok(), "{start:?} to {target:?}, floor {floor:?}");
        } else {
            assert_eq!(
                ramp,
                Err(RampError::Ratio),
                "{start:?} to {target:?}, floor {floor:?}"
            );
        }
    }
}

#[test]
fn tells_ramps_apart_by_every_field_a_float_by_its_bits() {
    let linear = |start, target, frames| Ramp::linear(start, target, frames).expect("a ramp");
    let one = linear(0.0_f64, 1.0_f64, 4);
    assert_eq!(one, linear(0.0_f64, 1.0_f64, 4), "the same");
    for (changed, what) in [
        (linear(-0.0_f64, 1.0_f64, 4), "a start of the other sign"),
        (linear(0.0_f64, 1.0_f64, 5), "more frames"),
    ] {
        assert_ne!(one, changed, "{what}");
    }
    // Ends of one sign, neither zero: the same ends and frames, another shape alone.
    assert_ne!(
        linear(1.0_f64, 2.0_f64, 4),
        Ramp::exponential(1.0_f64, 2.0_f64, 4, None).expect("a ramp"),
        "another shape"
    );
    assert_ne!(
        linear(1.0_f64, 0.0_f64, 4),
        linear(1.0_f64, -0.0_f64, 4),
        "a target of the other sign"
    );
}

#[test]
fn tells_shapes_apart_by_kind_and_every_field_a_float_by_its_bits() {
    let line = Shape::Linear {
        width: 0.0_f64,
        length: 4.0_f64,
    };
    assert_eq!(line, line.clone(), "the same line");
    for (changed, what) in [
        (
            Shape::Linear {
                width: -0.0_f64,
                length: 4.0_f64,
            },
            "a width of the other sign",
        ),
        (
            Shape::Linear {
                width: 0.0_f64,
                length: 5.0_f64,
            },
            "another length",
        ),
    ] {
        assert_ne!(line, changed, "{what}");
    }
    let curve = |values: [f64; 6], span: u64, offset: u64| {
        let [base, end, log_ratio, length, low, high] = values;
        Shape::Exponential {
            base,
            end,
            span,
            log_ratio,
            length,
            offset,
            low,
            high,
        }
    };
    let values = [1.0_f64, 2.0_f64, 0.5_f64, 4.0_f64, 1.0_f64, 2.0_f64];
    let one = curve(values, 4, 0);
    assert_eq!(one, curve(values, 4, 0), "the same curve");
    assert_ne!(one, line, "another kind");
    assert_ne!(line, one, "another kind, the other way");
    for index in 0..values.len() {
        let mut changed = values;
        changed[index] = -changed[index];
        assert_ne!(one, curve(changed, 4, 0), "the float {index}");
    }
    assert_ne!(one, curve(values, 5, 0), "another span");
    assert_ne!(one, curve(values, 4, 1), "another offset");
    // The sign of a zero alone.
    let zero = [0.0_f64; 6];
    for index in 0..zero.len() {
        let mut changed = zero;
        changed[index] = -0.0_f64;
        assert_ne!(curve(zero, 4, 0), curve(changed, 4, 0), "the zero {index}");
    }
}
