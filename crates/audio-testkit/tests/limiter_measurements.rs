//! Measurements of the output stage's true-peak limiter (`spec/engine-design.md`, decision
//! 12; `spec/measurements.md`, "The true-peak limiter"): how far the true peak of a limited
//! sine can rise above the ceiling, and how little the limiter distorts it, each bound
//! derived from the coefficients of the detector's interpolator, for each detector.
//!
//! # The derivation
//!
//! For a sine `x[n] = A sin(ωn + φ)`, every estimate the detector takes is the largest of its
//! candidates: the two samples it estimates the interval between (gain 1, phases `-(d - 1)ω`
//! and `-dω`, `d` the detector's delay, `Detector::delay`), and each phase `p` of the
//! interpolator, a sine of gain `g_p = |H_p(ω)|` and phase `ψ_p = arg H_p(ω)`. So, whatever `φ`
//! and the frame, the estimate lies between `R(ω)·A` and `G(ω)·A`, where `G` is the largest
//! gain and `R(ω) = min over u of max_j g_j |sin(u + ψ_j)|`: the estimator's worst-case
//! under-read, which the oversampling factor and the interpolator's band and ripple set.
//!
//! When a period of the sine fits in the window the limiter holds its needs over
//! (`lookahead + 2` frames), the held need is the largest estimate of the window, between
//! `R·A` and `G·A`. In steady state the fast stage gives the held need and the slow one
//! follows it from below, so the reduction applied is the held need, smoothed by a Hann
//! window of weights summing to one. (Coming down from a louder passage instead, the slow
//! one can stall above the held need by up to `σ = (τ + 1)·2^-53`, `τ` the release in
//! frames, which `spec/measurements.md` adds to the lower end; from silence, as measured
//! here, it is zero.) The limiter adds a margin `E` to every need, and its
//! control path rounds within `ρ` of the exact chain from a need to the gain
//! (`spec/measurements.md`, "The true-peak limiter": `E = 64·M·2^-53` for a maximum
//! lookahead of `M` frames, `ρ = (43·L + 3)·2^-53` for a lookahead of `L`, the gain's own
//! rounding included, `E ≥ ρ`): the gain stays between `c/(G·A) - E - ρ` and `c/(R·A)`,
//! `c` the ceiling's amplitude. Hence:
//! - the limited sine's amplitude, its true peak, is between `c/G - A·(E + ρ)` and `c/R`;
//! - each sample is within half the gain range times `A`, `(c/R - c/G + A·(E + ρ))/2`, of
//!   the sine of the middle gain, plus the rounding of its product, which bounds its THD+N
//!   through the lemmas of `sine_bounds`.
//!
//! These bounds are measured in binary64 only, at the default ceiling and lookahead
//! (`LimiterSettings::DEFAULT`): in binary32 the peak estimate and the gain round beyond `ρ`,
//! so the lower end is derived for binary64 alone.

#![forbid(unsafe_code)]

#[cfg(test)]
/// The measurements, in a test module, where tests may `expect`.
mod tests {

    use audio_core::host::Raw;
    use audio_core::{
        BLOCK_SIZE, Binary64, Block, Detector, LimiterMode, LimiterSettings, OutputStage,
        SampleRate, TruePeakLimiter,
    };
    use audio_testkit::matrix;
    use audio_testkit::measure::{measure, sine_bounds};

    /// The default ceiling, -1 dBTP, as an amplitude: `10^(-1/20)`, computed apart.
    const CEILING: f64 = 0.891_250_938_133_745_6;

    /// Points of the scan of `R(ω)` over a half period of the phase.
    const SCAN: u32 = 4_000;

    /// The larger of two numbers, the first when they compare equal: `f64::max` is banned
    /// (`clippy.toml`), since it may return either zero when they are `+0` and `-0`. A copy
    /// of audio-core's test helper (its tests cannot reach this crate), tested here too.
    fn larger(first: f64, second: f64) -> f64 {
        if second > first { second } else { first }
    }

    /// The smaller of two numbers.
    fn smaller(first: f64, second: f64) -> f64 {
        if second < first { second } else { first }
    }

    /// The candidates of `detector` for a sine of `omega` radians per frame, each a gain and a
    /// phase, over `frames` consecutive frames: those of one frame (the two samples of the
    /// interval it estimates, and each phase of its interpolator), moved by `-omega` each frame
    /// later.
    fn candidates(detector: Detector, omega: f64, frames: u32) -> Vec<(f64, f64)> {
        let middle = f64::from(u32::try_from(detector.delay()).expect("small"));
        let mut one = vec![
            (1.0_f64, -middle * omega),
            (1.0_f64, -(middle - 1.0_f64) * omega),
        ];
        for phase in detector.coefficients().chunks_exact(detector.taps()) {
            let (real, imaginary) = phase.iter().zip(0_u32..).fold(
                (0.0_f64, 0.0_f64),
                |(real, imaginary), (tap, index)| {
                    let angle = omega * f64::from(index);
                    (
                        real + tap.raw() * libm::cos(angle),
                        imaginary - tap.raw() * libm::sin(angle),
                    )
                },
            );
            one.push((
                libm::sqrt(real * real + imaginary * imaginary),
                libm::atan2(imaginary, real),
            ));
        }
        (0..frames)
            .flat_map(|frame| {
                one.iter()
                    .map(move |(gain, phase)| (*gain, phase - omega * f64::from(frame)))
            })
            .collect()
    }

    /// `(R(ω), G(ω))` over a window holding at least a period: the worst-case ratio of the
    /// largest estimate of the window to the peak, scanned at [`SCAN`] points of the half
    /// period and lowered by the scan's largest error (each candidate `g |sin|` moves by at
    /// most `G` per radian, half a step away), and the largest gain. A period of the window is
    /// enough: later frames repeat its phases.
    fn under_read(detector: Detector, omega: f64) -> (f64, f64) {
        let period = core::f64::consts::TAU / omega;
        let frames = (1_u32..=u32::MAX)
            .find(|frames| f64::from(*frames) > period)
            .expect("a period of frames");
        let all = candidates(detector, omega, frames);
        let largest_gain = all
            .iter()
            .fold(0.0_f64, |largest, (gain, _)| larger(largest, *gain));
        let step = core::f64::consts::PI / f64::from(SCAN);
        let scanned = (0..SCAN).fold(f64::INFINITY, |worst, point| {
            let phase_point = step * f64::from(point);
            let estimate = all.iter().fold(0.0_f64, |best, (gain, phase)| {
                larger(best, gain * libm::sin(phase_point + phase).abs())
            });
            smaller(worst, estimate)
        });
        (scanned - largest_gain * step / 2.0_f64, largest_gain)
    }

    /// `frames` frames of the sine `amplitude · sin(2π share n)` through a protected limiter
    /// with `detector` and the default settings at `rate`, its maximum lookahead 1.5 ms, in
    /// binary64.
    fn limited(
        rate: SampleRate,
        detector: Detector,
        share: f64,
        amplitude: f64,
        frames: usize,
    ) -> (Vec<f64>, usize) {
        let mut stage = OutputStage::<Binary64, f64>::limited(
            TruePeakLimiter::<Binary64>::new(
                rate,
                1,
                Binary64::new(1.5_f64),
                detector,
                LimiterSettings::DEFAULT,
                LimiterMode::Protected,
            )
            .expect("a limiter"),
        );
        let mut out = Vec::with_capacity(frames);
        let mut frame = 0_u32;
        while out.len() < frames {
            let block: Block<Binary64> = core::array::from_fn(|offset| {
                let index = f64::from(frame) + f64::from(u32::try_from(offset).expect("small"));
                Binary64::from_raw(amplitude * libm::sin(core::f64::consts::TAU * share * index))
            });
            let applied = stage.apply(|blocks| blocks.copy_from_slice(&[block]));
            out.extend(applied.iter().flatten().map(|sample| sample.raw()));
            frame = frame.saturating_add(u32::try_from(BLOCK_SIZE).expect("small"));
        }
        (out, stage.latency())
    }

    /// Frames of `milliseconds` at `rate`, rounded to the nearest, at least one
    /// ([`audio_testkit::frames_of_duration`]), as a `u32`, the frame counts of these
    /// measurements.
    fn frames_as_u32(milliseconds: f64, rate: SampleRate) -> u32 {
        u32::try_from(audio_testkit::frames_of_duration(milliseconds, rate)).expect("small")
    }

    #[test]
    fn takes_the_larger_number_as_the_core_tests_do() {
        assert_eq!(larger(1.0_f64, 2.0_f64).to_bits(), 2.0_f64.to_bits());
        assert_eq!(larger(2.0_f64, 1.0_f64).to_bits(), 2.0_f64.to_bits());
        assert_eq!(larger(0.0_f64, -0.0_f64).to_bits(), 0.0_f64.to_bits());
        assert_eq!(larger(-0.0_f64, 0.0_f64).to_bits(), (-0.0_f64).to_bits());
    }

    #[test]
    fn limits_a_sine_within_the_estimators_under_read_and_distorts_it_within_its_gain_range() {
        // Shares of the rate from a tenth to just below half: at 8 kHz, the shortest window
        // (12 frames of lookahead and 2) holds a period from a share of 1/14 up.
        let shares = [0.1_f64, 0.25_f64, 0.4_f64, 0.45_f64, 0.49_f64];
        for rate in matrix::sample_rates() {
            let window = frames_as_u32(1.5_f64, rate) + 2;
            for (share, detector) in shares.into_iter().zip(
                [Detector::Precise, Detector::Standard, Detector::Mastering]
                    .into_iter()
                    .cycle(),
            ) {
                assert!(
                    1.0_f64 / share <= f64::from(window),
                    "a period fits in the window at {} Hz",
                    rate.hz()
                );
                let (low, high) = under_read(detector, core::f64::consts::TAU * share);
                for amplitude in [2.0_f64, 10.0_f64] {
                    // A second of warm-up beyond the latency, then 8,192 frames measured.
                    let warm = usize::try_from(rate.hz()).expect("small");
                    let (out, latency) = limited(
                        rate,
                        detector,
                        share,
                        amplitude,
                        warm + latency_bound(rate) + 8_192,
                    );
                    assert!(
                        latency <= latency_bound(rate),
                        "the latency within its bound"
                    );
                    let tail = &out[out.len() - 8_192..];
                    let measured =
                        measure(tail, rate, share * f64::from(rate.hz())).expect("a sine");
                    // The margin and the control path's roundings, at the one lookahead and
                    // maximum of these limiters.
                    let units = |count: f64| count * libm::exp2(-53.0_f64);
                    let frames = f64::from(frames_as_u32(1.5_f64, rate));
                    let control = units(64.0_f64 * frames) + units(43.0_f64 * frames + 3.0_f64);
                    let (lowest, highest) = (CEILING / high - amplitude * control, CEILING / low);
                    assert!(
                        measured.fundamental <= highest + measured.sine.floor,
                        "true peak {} above {highest} (R {low}) at {share} of {} Hz",
                        measured.fundamental,
                        rate.hz()
                    );
                    assert!(
                        measured.fundamental >= lowest - measured.sine.floor,
                        "true peak {} below {lowest} (G {high}): limited too much",
                        measured.fundamental
                    );
                    // Each sample within half the gain range of the middle sine, and the
                    // rounding of its product (an ulp of the output, doubled).
                    let error = (highest - lowest) / 2.0_f64 + 2.0_f64 * f64::EPSILON * highest;
                    let bounds =
                        sine_bounds(highest.midpoint(lowest), error, &measured).expect("bounds");
                    assert!(
                        measured.thd_plus_n <= bounds.thd_plus_n,
                        "THD+N {} above {} at {share} of {} Hz",
                        measured.thd_plus_n,
                        bounds.thd_plus_n,
                        rate.hz()
                    );
                }
            }
        }
    }

    /// The largest latency of a limiter of 1.5 ms of maximum lookahead at `rate`: its frames
    /// and the longest detector's delay, 64.
    fn latency_bound(rate: SampleRate) -> usize {
        usize::try_from(frames_as_u32(1.5_f64, rate))
            .expect("small")
            .saturating_add(64)
    }

    #[test]
    fn reads_the_peak_low_by_at_most_what_the_spec_states_for_each_detector() {
        // Decision 12's figures, band by band: the largest under-read over shares of the rate
        // from the grid's first point, 0.0025, to each detector's band edge, on a grid of
        // 0.0025, the edge itself included; the figures round the worst point of the grid up:
        // 0.4025, 0.2709 and 0.1253 dB (the scan's error taken off, as `under_read` does), at
        // 0.3425, 0.395 and 0.445 of the rate, which this test finds.
        for (detector, edge, decibels, worst) in [
            (
                Detector::Standard,
                0.417_f64,
                0.45_f64,
                (0.3425_f64, 0.4025_f64),
            ),
            (
                Detector::Precise,
                0.47_f64,
                0.3_f64,
                (0.395_f64, 0.2709_f64),
            ),
            (
                Detector::Mastering,
                0.485_f64,
                0.15_f64,
                (0.445_f64, 0.1253_f64),
            ),
        ] {
            let mut found = (0.0_f64, 0.0_f64);
            // The grid's points from 0.0025, in steps of 0.0025, and the edge.
            for step in 1_u32..=u32::MAX {
                let share = f64::from(step) * 0.0025_f64;
                if share >= edge + 0.0025_f64 {
                    break;
                }
                let point = smaller(share, edge);
                let (low, _) = under_read(detector, core::f64::consts::TAU * point);
                let read = -20.0_f64 * libm::log10(low);
                assert!(
                    read <= decibels,
                    "{detector:?}: {read} dB low at {point} of the rate"
                );
                if read > found.1 {
                    found = (point, read);
                }
            }
            assert!(
                (found.0 - worst.0).abs() < 1e-9_f64 && (found.1 - worst.1).abs() <= 0.000_05_f64,
                "{detector:?}: the worst point {found:?}, {worst:?} stated"
            );
        }
        // Above its band, BS.1770's interpolator rolls off: 2.2 dB at 0.45 of the rate and
        // 14.7 dB at 0.49, decision 12's figures, each within 0.05 dB.
        for (share, decibels) in [(0.45_f64, 2.2_f64), (0.49_f64, 14.7_f64)] {
            let (rolled, _) = under_read(Detector::Standard, core::f64::consts::TAU * share);
            let read = -20.0_f64 * libm::log10(rolled);
            assert!(
                (read - decibels).abs() <= 0.05_f64,
                "the standard's roll-off at {share}: {read} dB"
            );
        }
    }

    /// A double-double number: the unevaluated sum of `high` and `low`, `low` within half an
    /// ulp of `high`, about 106 significant bits.
    #[derive(Clone, Copy, Debug)]
    struct Double {
        /// The leading part.
        high: f64,
        /// The rest.
        low: f64,
    }

    /// A value given as a leading part and a rest, both binary64, computed apart.
    type Pair = (f64, f64);

    /// The double-double 1.
    const ONE: Double = Double {
        high: 1.0_f64,
        low: 0.0_f64,
    };

    /// π/2 as three binary64 numbers, from 80 digits of π: their exact sum is within
    /// `5.6e-50` of π/2 (computed apart).
    const HALF_PI: [f64; 3] = [
        core::f64::consts::FRAC_PI_2,
        6.123_233_995_736_766e-17_f64,
        -1.497_384_904_859_169_8e-33_f64,
    ];

    /// The terms of each series after its first: the next one, of degree 30 or 31 on a
    /// reduced angle of at most π/4 and a little more, is below `2^-110` of the result
    /// (`computes_the_reference_cosine_and_sine_within_two_to_the_minus_100`).
    const TERMS: u32 = 14;

    /// `left + right` exactly, as their rounded sum and its error (Knuth's two-sum).
    fn two_sum(left: f64, right: f64) -> Double {
        let high = left + right;
        let back = high - left;
        Double {
            high,
            low: (left - (high - back)) + (right - back),
        }
    }

    /// `left × right` exactly, as their rounded product and its error (Dekker's product with
    /// Veltkamp's split at `2^27 + 1`), for products far from overflow and the subnormals.
    fn two_product(left: f64, right: f64) -> Double {
        let split = |value: f64| {
            let scaled = 134_217_729.0_f64 * value;
            let high = scaled - (scaled - value);
            (high, value - high)
        };
        let high = left * right;
        let (left_high, left_low) = split(left);
        let (right_high, right_low) = split(right);
        Double {
            high,
            low: ((left_high * right_high - high) + left_high * right_low + left_low * right_high)
                + left_low * right_low,
        }
    }

    impl Double {
        /// `self + other`.
        fn plus(self, other: Self) -> Self {
            let sum = two_sum(self.high, other.high);
            two_sum(sum.high, sum.low + self.low + other.low)
        }

        /// `self × other`.
        fn times(self, other: Self) -> Self {
            let product = two_product(self.high, other.high);
            two_sum(
                product.high,
                product.low + self.high * other.low + self.low * other.high,
            )
        }

        /// `-self / divisor`, the quotient corrected by its exact remainder.
        fn over_negated(self, divisor: f64) -> Self {
            let quotient = self.high / divisor;
            let back = two_product(quotient, divisor);
            let rest = (self.high - back.high - back.low + self.low) / divisor;
            two_sum(-quotient, -rest)
        }

        /// `-self`.
        const fn negated(self) -> Self {
            Self {
                high: -self.high,
                low: -self.low,
            }
        }
    }

    /// `Σ (-1)^n x^(2n + odd) / (2n + odd)!` over the first [`TERMS`] terms after the first:
    /// the sine of `reduced` when `odd`, its cosine otherwise.
    fn series(reduced: Double, odd: bool) -> Double {
        let square = reduced.times(reduced);
        let first = if odd { reduced } else { ONE };
        let start = if odd { 1.0_f64 } else { 0.0_f64 };
        (0..TERMS)
            .fold((first, first, start), |(sum, term, order), _| {
                let next = term
                    .times(square)
                    .over_negated((order + 1.0_f64) * (order + 2.0_f64));
                (sum.plus(next), next, order + 2.0_f64)
            })
            .0
    }

    /// The cosine and sine of the binary64 `angle`, in [0, 2π + π/4), in double-double: the
    /// angle less its nearest multiple `q` of π/2, `q` times [`HALF_PI`]'s three parts taken
    /// away exactly but the last, then each series, turned by `q` quarters.
    fn reference(angle: f64) -> (Double, Double) {
        let quarter = (0_u8..=4)
            .find(|quarter| angle < (f64::from(*quarter) + 0.5_f64) * HALF_PI[0])
            .expect("an angle below 2π + π/4");
        let count = f64::from(quarter);
        let leading = two_product(count, HALF_PI[0]);
        let reduced = two_sum(angle, -leading.high)
            .plus(Double {
                high: -leading.low,
                low: 0.0_f64,
            })
            .plus(two_product(count, HALF_PI[1]).negated())
            .plus(Double {
                high: -count * HALF_PI[2],
                low: 0.0_f64,
            });
        let (cosine, sine) = (series(reduced, false), series(reduced, true));
        match quarter % 4 {
            0 => (cosine, sine),
            1 => (sine.negated(), cosine),
            2 => (cosine.negated(), sine.negated()),
            _ => (sine, cosine.negated()),
        }
    }

    /// The spacing of the binary64 numbers at the exact value `high + low`, normal and nonzero:
    /// an ulp of its binade, half the ulp of `high` when `high` is a power of two and `low`
    /// takes the value below it.
    fn ulp(value: Double) -> f64 {
        let bits = value.high.abs().to_bits();
        let unit = f64::from_bits(
            (bits & 0x7ff0_0000_0000_0000)
                .checked_sub(0x0340_0000_0000_0000)
                .expect("a normal value above 2^-970"),
        );
        let below = bits.trailing_zeros() >= 52
            && value.low.abs() > 0.0_f64
            && (value.high < 0.0_f64) != (value.low < 0.0_f64);
        if below { unit / 2.0_f64 } else { unit }
    }

    /// The longest window the limiter keeps: its largest maximum lookahead
    /// (`Setting::MaximumLookahead`'s range) at the highest rate (`SampleRate::MAX`), in
    /// frames, rounded to the nearest and counted apart from the library's own count
    /// (`audio_testkit::frames_of_duration`), so that
    /// a widened range widens the sweep below; `pins_the_longest_window_to_its_figure` holds
    /// it to the figure the pinned references below are computed at.
    fn longest_window() -> u32 {
        let highest = SampleRate::new(SampleRate::MAX).expect("a rate");
        let frames = audio_testkit::frames_of_duration(
            audio_core::Setting::MaximumLookahead.range().1.raw(),
            highest,
        );
        u32::try_from(frames).expect("a count")
    }

    #[test]
    fn pins_the_longest_window_to_its_figure() {
        // 5 ms at 384 kHz, written apart: the pinned cosines and sines below are computed at
        // it, so a range widened or narrowed fails here first.
        assert_eq!(longest_window(), 1_920, "5 ms at 384 kHz");
    }

    /// How far `computed` is from the exact `value`, in its ulps.
    fn ulps(computed: f64, value: Double) -> f64 {
        ((computed - value.high) - value.low).abs() / ulp(value)
    }

    #[test]
    fn computes_the_reference_cosine_and_sine_within_two_to_the_minus_100() {
        // The next term of each series, at the largest reduced angle (π/4 and the margin of a
        // quarter chosen below its half), is below `2^-110` of the least result there, at
        // least `cos(π/4) > 0.7`, or relative to the sine's leading term for a small angle.
        let largest = core::f64::consts::FRAC_PI_4 + 1e-12_f64;
        let factorial = (1_u32..=30).fold(1.0_f64, |product, factor| product * f64::from(factor));
        assert!(
            libm::pow(largest, 30.0_f64) / factorial < libm::exp2(-110.0_f64) * 0.7_f64,
            "the series' remainder"
        );
        // The angle `2π steps / (length + 1)` as `turned` computes it, and its cosine and sine
        // computed apart in 80-digit decimal arithmetic, as a leading part and a rest: the
        // ends of the longest window, and each quarter, half and three quarters of a turn,
        // where a part is nearest zero.
        let pinned: [(u32, u32, Pair, Pair); 8] = [
            (
                1_u32,
                1_920_u32,
                (0.999_994_650_975_043_5_f64, 2.172_166_467_353_308_5e-18_f64),
                (
                    0.003_270_782_979_804_226_8_f64,
                    -1.610_716_315_959_323_3e-19_f64,
                ),
            ),
            (
                1_920,
                1_920,
                (0.999_994_650_975_043_5, 1.923_021_258_360_331_4e-19),
                (-0.003_270_782_979_804_831_7, -1.690_402_231_899_223_1e-19),
            ),
            (
                1,
                3,
                (6.123_233_995_736_766e-17, -1.497_384_904_859_169_8e-33),
                (1.0, -1.874_699_728_327_322e-33),
            ),
            (
                2,
                3,
                (-1.0, 7.498_798_913_309_288e-33),
                (1.224_646_799_147_353_2e-16, -2.994_769_809_718_34e-33),
            ),
            (
                3,
                3,
                (-1.836_970_198_721_029_7e-16, -7.833_796_929_500_799e-33),
                (-1.0, 1.687_229_755_494_589_8e-32),
            ),
            (
                480,
                1_919,
                (2.832_769_448_823_99e-16, -1.382_333_654_893_748_3e-32),
                (1.0, -4.012_291_375_095_285e-32),
            ),
            (
                960,
                1_919,
                (-1.0, 1.604_916_550_038_114e-31),
                (5.665_538_897_647_98e-16, -2.764_667_309_787_499e-32),
            ),
            (
                165,
                219,
                (-1.071_875_439_572_228_2e-15, -5.713_760_350_581_383e-32),
                (-1.0, 5.744_584_789_790_787e-31),
            ),
        ];
        let mut missed = 0_usize;
        for (steps, length, cosine, sine) in pinned {
            let angle = core::f64::consts::TAU * f64::from(steps) / f64::from(length + 1);
            let (computed_cosine, computed_sine) = reference(angle);
            for (computed, (high, low)) in [(computed_cosine, cosine), (computed_sine, sine)] {
                let error = ((computed.high - high) + (computed.low - low)).abs();
                assert!(
                    error <= libm::exp2(-100.0_f64) * high.abs(),
                    "{steps} steps of {length}: {computed:?} against {high:e} + {low:e}"
                );
            }
            // The cheat it refuses: a reference in plain binary64, `libm`'s own value, misses
            // the pinned value by more than the bound wherever the exact value is not within
            // 2^-100 of a binary64 number: every part here but the six of magnitude 1 less a
            // tiny rest (computed apart).
            missed += [(libm::cos(angle), cosine), (libm::sin(angle), sine)]
                .into_iter()
                .filter(|(plain, (high, low))| {
                    ((plain - high) - low).abs() > libm::exp2(-100.0_f64) * high.abs()
                })
                .count();
        }
        assert_eq!(missed, 10, "the parts a plain reference misses");
    }

    #[test]
    fn computes_an_ulp_in_the_binade_of_the_exact_value() {
        // The cheat the sweep below refuses: a cosine or sine two ulps off measures two, half
        // an ulp off a half, in the binade below 1 as well.
        let exact = |high: f64, low: f64| Double { high, low };
        assert_eq!(
            ulps(1.0_f64 + libm::exp2(-51.0_f64), exact(1.0_f64, 0.0_f64)).to_bits(),
            2.0_f64.to_bits()
        );
        assert_eq!(
            ulps(1.0_f64 - libm::exp2(-53.0_f64), exact(1.0_f64, 0.0_f64)).to_bits(),
            0.5_f64.to_bits()
        );
        assert_eq!(
            ulps(
                1.0_f64 - libm::exp2(-52.0_f64),
                exact(1.0_f64, -libm::exp2(-80.0_f64))
            )
            .to_bits(),
            (2.0_f64 - libm::exp2(-27.0_f64)).to_bits()
        );
        let at = |high: f64, low: f64| ulp(Double { high, low });
        assert_eq!(
            at(1.0_f64, 0.0_f64).to_bits(),
            libm::exp2(-52.0_f64).to_bits()
        );
        assert_eq!(
            at(1.0_f64, 1e-20_f64).to_bits(),
            libm::exp2(-52.0_f64).to_bits()
        );
        assert_eq!(
            at(1.0_f64, -1e-20_f64).to_bits(),
            libm::exp2(-53.0_f64).to_bits()
        );
        assert_eq!(
            at(-1.0_f64, 1e-20_f64).to_bits(),
            libm::exp2(-53.0_f64).to_bits()
        );
        assert_eq!(
            at(-1.0_f64, -1e-20_f64).to_bits(),
            libm::exp2(-52.0_f64).to_bits()
        );
        assert_eq!(
            at(1.5_f64, -1e-20_f64).to_bits(),
            libm::exp2(-52.0_f64).to_bits()
        );
        assert_eq!(
            at(6.123_233_995_736_766e-17_f64, 0.0_f64).to_bits(),
            libm::exp2(-106.0_f64).to_bits()
        );
        assert_eq!(
            at(0.75_f64, 0.0_f64).to_bits(),
            libm::exp2(-53.0_f64).to_bits()
        );
        // Far below 2^-510, where the product of the two parts would underflow to zero.
        assert_eq!(
            at(libm::exp2(-600.0_f64), -libm::exp2(-700.0_f64)).to_bits(),
            libm::exp2(-653.0_f64).to_bits()
        );
    }

    #[test]
    fn turns_every_phasor_part_within_an_ulp_up_to_the_longest_window() {
        // The premise of the limiter's Hann mean (`spec/measurements.md`, "The true-peak
        // limiter", step 4): `libm`'s cosine and sine within an ulp of the exact cosine and
        // sine of every angle `2π steps / (length + 1)` a window of up to the longest
        // ([`longest_window`]) turns,
        // computed as `turned` computes it (audio-core's
        // `turns_no_phasor_part_below_two_to_the_minus_55_up_to_the_longest_window` holds
        // `turned` to these bits), held against the double-double reference with a slack of
        // `2^-40` ulp, far above the reference's own error (at most `2^-47` ulp, above).
        let (parts, worst) = (1_u32..=longest_window())
            .flat_map(|length| (1..=length).map(move |steps| (steps, length)))
            .fold((0_u32, 0.0_f64), |(parts, worst), (steps, length)| {
                let angle = core::f64::consts::TAU * f64::from(steps) / f64::from(length + 1);
                let (cosine, sine) = reference(angle);
                let errors = [ulps(libm::cos(angle), cosine), ulps(libm::sin(angle), sine)];
                for error in errors {
                    assert!(
                        error <= 1.0_f64 - libm::exp2(-40.0_f64),
                        "{steps} steps of {length}: {error} ulp"
                    );
                }
                (parts + 2, larger(worst, larger(errors[0], errors[1])))
            });
        // Every part of every window's phasor, 1,920 × 1,921 of them, and a worst error that
        // is an error.
        assert_eq!(parts, 3_688_320);
        assert!(worst > 0.0_f64 && worst < 1.0_f64, "{worst}");
    }
}
