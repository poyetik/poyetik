//! A second implementation, in Rust, of the derivation of the oracle's plans of limited
//! sines: for every vector of `spec/limited-settling-vectors.json`, the plan (or the
//! refusal) this test derives from the vector's input alone must be the one the vector
//! holds: its kind of
//! refusal, its start, latency and frequency exactly, each other number within a bound
//! derived below (`tooling/oracle/src/limited.ts`, `limitedPlan`; `spec/measurements.md`,
//! "The true-peak limiter", and "Limited-settling vectors").
//!
//! `limited_settling` holds the real limiter to each plan's start; this holds the plans
//! themselves to a second implementation of the same derivation, step by step, with the
//! constants `spec/measurements.md` states, so that a mistake of either implementation
//! (`limitedPlan`'s, which the limiter may happen to meet: a start too late, a range too
//! wide, a refusal of a case it could judge) is caught, and the vectors cannot drift from
//! the derivation. A mistake of the derivation itself, which both implement, is not: its
//! soundness rests on `limited_settling`, which runs the real limiter, and on review.
//!
//! # The bounds
//!
//! Every step is written as the derivation states it, in binary64, in the order of its
//! sums, and its root of a sum of squares is the compensated one V8 computes
//! `Math.hypot` with. Its elementary functions are `libm`'s, each within an ulp of exact
//! as the oracle's JavaScript engine's are, but not always the same ulp: Node 22's V8
//! computes `Math.sin` with an algorithm of its own, and `libm::sin` differed from it by an
//! ulp at 18 of the 1,152 points of the two windowed interpolators (measured on
//! 2026-12-08), which moved four numbers of the plans by one or two ulps. So each number
//! is held within a bound `bounds_of` derives, its terms named there, from the oracle's
//! own bound of a windowed coefficient (`(T + 14)·2^-53` of exact on either side,
//! `kaiser`), a sine or cosine within an ulp on either side, and the roundings of each
//! step; the start, the latency, the frequency and the kind of a refusal stay exact.
//!
//! An exact result is only as sound as the decisions under it: each decision a plan takes
//! (the onset's need against the steady one, the steady peak against the ceiling, the held
//! need's zero, the slow stage's excess against its room, the slow stage's frames and the
//! fast stage's frames rounded up, the margin of every format) must lie farther from its
//! boundary than the bounds of what it compares, or the test fails, naming it. Each decision
//! is a function of its own, held on its boundary, within it and beyond it by a table of
//! controls, since neither coverage nor mutation testing measures an integration test. Its
//! controls, sized apart from the bounds: every coefficient
//! pushed by four times the oracle's bound of a windowed one, toward a larger response,
//! moves the range beyond its bound with every detector, and pushed by half of it stays
//! within every bound with each windowed detector; and every bound lies below a cap of its
//! family (`loose_bounds`), so that each bound inflated by `2^10` fails in some vector.
//!
//! # What is not derived apart
//!
//! The conditioning of the sine fit over the frames measured, which only the refusals
//! "not-measurable" and "no-margin" read, is taken from `audio_testkit::measure`, the twin
//! of the oracle's measurement held to it by the shared measurement vectors
//! (`spec/measurement-vectors.json`); the margin's decision is derived here, and held
//! sound under every conditioning the fit accepts, from 0 to `CONDITIONING_MAX`.

#![forbid(unsafe_code)]

#[cfg(test)]
/// The derivation, in a test module, where tests may `expect`.
mod tests {
    use core::f64::consts::{PI, SQRT_2, TAU};

    use audio_core::SampleRate;
    use audio_testkit::measure::{self, FLOOR, HARMONICS, MAX_FRAMES, MeasureError};
    use serde_json::Value;

    /// The shared vectors: the oracle's plans of sines through the limiter.
    const VECTORS: &str = include_str!("../../../spec/limited-settling-vectors.json");
    /// The recipe of [`AT_EVERY_RATE`]'s values, computed once in decimal arithmetic of 60
    /// digits, its generator recorded in the file.
    const RECIPE: &str = include_str!("../../../spec/limited-keep-vectors.json");

    /// The interpolator of ITU-R BS.1770-4, Annex 2, as the standard prints it: twelve rows
    /// of the four phases.
    const BS1770: [[f64; 4]; 12] = [
        [
            0.001_708_984_375_f64,
            -0.029_174_804_687_5_f64,
            -0.018_920_898_437_5_f64,
            -0.008_300_781_25_f64,
        ],
        [
            0.010_986_328_125_f64,
            0.029_296_875_f64,
            0.033_081_054_687_5_f64,
            0.014_892_578_125_f64,
        ],
        [
            -0.019_653_320_312_5_f64,
            -0.051_757_812_5_f64,
            -0.058_227_539_062_5_f64,
            -0.026_611_328_125_f64,
        ],
        [
            0.033_203_125_f64,
            0.089_111_328_125_f64,
            0.101_562_5_f64,
            0.047_607_421_875_f64,
        ],
        [
            -0.059_448_242_187_5_f64,
            -0.166_503_906_25_f64,
            -0.200_317_382_812_5_f64,
            -0.102_294_921_875_f64,
        ],
        [
            0.137_329_101_562_5_f64,
            0.465_087_890_625_f64,
            0.779_785_156_25_f64,
            0.972_167_968_75_f64,
        ],
        [
            0.972_167_968_75_f64,
            0.779_785_156_25_f64,
            0.465_087_890_625_f64,
            0.137_329_101_562_5_f64,
        ],
        [
            -0.102_294_921_875_f64,
            -0.200_317_382_812_5_f64,
            -0.166_503_906_25_f64,
            -0.059_448_242_187_5_f64,
        ],
        [
            0.047_607_421_875_f64,
            0.101_562_5_f64,
            0.089_111_328_125_f64,
            0.033_203_125_f64,
        ],
        [
            -0.026_611_328_125_f64,
            -0.058_227_539_062_5_f64,
            -0.051_757_812_5_f64,
            -0.019_653_320_312_5_f64,
        ],
        [
            0.014_892_578_125_f64,
            0.033_081_054_687_5_f64,
            0.029_296_875_f64,
            0.010_986_328_125_f64,
        ],
        [
            -0.008_300_781_25_f64,
            -0.018_920_898_437_5_f64,
            -0.029_174_804_687_5_f64,
            0.001_708_984_375_f64,
        ],
    ];

    /// The ceiling of the default settings, in dBTP (decision 12).
    const CEILING_DBTP: f64 = -1.0_f64;

    /// The release of the default settings, in milliseconds (decision 12).
    const RELEASE_MS: f64 = 100.0_f64;

    /// The adaptivity of the default settings' release.
    const ADAPTIVITY: f64 = 0.5_f64;

    /// How much faster the fast release stage is than the release, at an adaptivity of 1.
    const FAST_RELEASE_DIVISOR: f64 = 10.0_f64;

    /// Points of the scan of the under-read over a half period.
    const SCAN: f64 = 4000.0_f64;

    /// The unit roundoff of binary64, `2^-53`.
    const UNIT: f64 = f64::EPSILON / 2.0_f64;

    /// The unit roundoff of binary32, `2^-24`.
    const BINARY32_UNIT: f64 = 1.0_f64 / 16_777_216.0_f64;

    /// The largest binary32 at or below the ceiling `10^(-1/20)`, computed apart: the ceiling
    /// of a render given in binary32, as the oracle's `CEILING32` holds it.
    const CEILING32: f64 = 0.891_250_908_374_786_4_f64;

    /// The margin per frame of the maximum lookahead, `2^-47`.
    const MARGIN_PER_FRAME: f64 = f64::EPSILON * 32.0_f64;

    /// A render format, as the vectors name its allowance.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Format {
        /// Computed and given in binary64.
        Binary64,
        /// Computed in binary64, given in binary32.
        Binary64AsBinary32,
        /// Computed and given in binary32.
        Binary32,
    }

    impl Format {
        /// Every format.
        const ALL: [Self; 3] = [Self::Binary64, Self::Binary64AsBinary32, Self::Binary32];

        /// The key of its allowance in a plan.
        const fn key(self) -> &'static str {
            match self {
                Self::Binary64 => "binary64",
                Self::Binary64AsBinary32 => "binary64-as-binary32",
                Self::Binary32 => "binary32",
            }
        }

        /// Whether binary32 computes it (the limiter's input and its estimates).
        fn computes_in_binary32(self) -> bool {
            self == Self::Binary32
        }

        /// The format of the precision that computes it, whose sine the limiter receives:
        /// binary32 for a binary32 render, binary64 otherwise.
        fn computing(self) -> Self {
            if self.computes_in_binary32() {
                Self::Binary32
            } else {
                Self::Binary64
            }
        }

        /// The unit roundoff of the precision that computes it.
        fn computing_unit(self) -> f64 {
            if self.computes_in_binary32() {
                BINARY32_UNIT
            } else {
                UNIT
            }
        }
    }

    /// A detector's interpolator: its phases, tap `k` multiplying the sample `k` frames
    /// before the newest.
    struct Interpolator {
        /// Its phases.
        phases: Vec<Vec<f64>>,
        /// Its taps per phase.
        taps: f64,
        /// Whether its coefficients are exact on both sides (BS.1770's table), or computed,
        /// each within `(taps + 14)·2^-53` of exact on either side (the windowed ones).
        exact: bool,
    }

    impl Interpolator {
        /// Frames the detector looks behind its input: half its taps.
        fn delay(&self) -> f64 {
            self.taps / 2.0_f64
        }
    }

    /// A vector's input.
    struct Input {
        /// In hertz.
        rate: f64,
        /// The same rate, as the engine takes it.
        sample_rate: SampleRate,
        /// The detector's name.
        detector: String,
        /// In milliseconds.
        lookahead: f64,
        /// In hertz.
        frequency: f64,
        /// Peak value.
        amplitude: f64,
        /// In radians, at frame 0.
        phase: f64,
        /// How many full-scale sines it is summed from, its amplitude their count; `None`
        /// for one sine.
        cables: Option<f64>,
        /// The case's frames.
        frames: f64,
    }

    /// What the derivation gives: a plan with the bound of each of its numbers, or the kind
    /// of its refusal.
    enum Derived {
        /// The plan's fields, as the vectors hold them, and the bound each may lie off the
        /// oracle's, laid out alike (0 for the counts and the frequency, exact on both sides).
        Plan(Value, Value),
        /// The kind of the refusal, and the start where the plan knows it: a case ending
        /// before its start is refused with the start it would have had.
        Refused(&'static str, Option<f64>),
    }

    /// The larger and smaller of two numbers, compared and selected (`f64::max` and
    /// `f64::min` may return either zero of two that compare equal).
    trait Select {
        /// The larger of `self` and `other`, `self` when they compare equal.
        fn larger(self, other: Self) -> Self;
        /// The smaller of `self` and `other`, `self` when they compare equal.
        fn smaller(self, other: Self) -> Self;
    }

    impl Select for f64 {
        fn larger(self, other: Self) -> Self {
            if other > self { other } else { self }
        }

        fn smaller(self, other: Self) -> Self {
            if other < self { other } else { self }
        }
    }

    /// The numbers `0, 1, 2, …` below `end`, as binary64 values.
    fn counted(end: f64) -> impl Iterator<Item = f64> {
        (0_u32..)
            .map(f64::from)
            .take_while(move |&count| count < end)
    }

    /// A field of `value` that must be a number.
    fn number(value: &Value, key: &str) -> f64 {
        value[key]
            .as_f64()
            .unwrap_or_else(|| panic!("{key}: not a number in {value}"))
    }

    /// The modified Bessel function `I0(x)` by its series, summed until a term no longer
    /// changes the sum.
    fn bessel_i0(value: f64) -> f64 {
        let half = value / 2.0_f64;
        let mut term = 1.0_f64;
        let mut sum = 0.0_f64;
        let mut order = 1.0_f64;
        loop {
            let next = sum + term;
            if next.to_bits() == sum.to_bits() {
                return sum;
            }
            sum = next;
            term *= libm::pow(half / order, 2.0_f64);
            order += 1.0_f64;
        }
    }

    /// The Kaiser-windowed sinc of decision 12 for `phases` phases of `taps` taps, each
    /// phase scaled to a unit gain at DC.
    fn kaiser(phases: u32, taps: u32, beta: f64) -> Interpolator {
        let (count, length) = (f64::from(phases), f64::from(taps));
        let centre = (count * length - 1.0_f64) / 2.0_f64;
        let point = |index: f64| {
            let offset = index - centre;
            let angle = (PI * offset) / count;
            let ratio = offset / centre;
            (libm::sin(angle) / angle) * bessel_i0(beta * (1.0_f64 - ratio * ratio).sqrt())
        };
        Interpolator {
            taps: length,
            exact: false,
            phases: (0..phases)
                .map(|phase| {
                    let raw: Vec<f64> = (0..taps)
                        .map(|tap| point(f64::from(tap) * count + f64::from(phase)))
                        .collect();
                    let gain = raw
                        .iter()
                        .fold(0.0_f64, |sum, coefficient| sum + coefficient);
                    raw.iter().map(|coefficient| coefficient / gain).collect()
                })
                .collect(),
        }
    }

    /// The interpolator of the detector named `name`.
    fn interpolator(name: &str) -> Interpolator {
        match name {
            "standard" => Interpolator {
                taps: 12.0_f64,
                exact: true,
                phases: (0..4)
                    .map(|phase| BS1770.iter().map(|row| row[phase]).collect())
                    .collect(),
            },
            "precise" => kaiser(4, 32, 2.5_f64),
            "mastering" => kaiser(8, 128, 5.0_f64),
            other => panic!("no detector {other}"),
        }
    }

    /// `√(Σ x²)` as JavaScript's `Math.hypot` computes it in V8: each value over the largest
    /// magnitude, their squares summed with Kahan's compensation, the root times that
    /// magnitude.
    fn hypot(values: &[f64]) -> f64 {
        let largest = values
            .iter()
            .fold(0.0_f64, |max, value| max.larger(value.abs()));
        if largest == 0.0_f64 {
            return 0.0_f64;
        }
        let (mut sum, mut compensation) = (0.0_f64, 0.0_f64);
        for value in values {
            let scaled = value.abs() / largest;
            let summand = scaled * scaled - compensation;
            let preliminary = sum + summand;
            compensation = (preliminary - sum) - summand;
            sum = preliminary;
        }
        sum.sqrt() * largest
    }

    /// `(R, G, a)` for a sine of `omega` radians per frame: the worst ratio of the detector's
    /// largest estimate to the sine's peak over a period, scanned at `SCAN` points of a half
    /// period and lowered by the scan's largest error, the largest gain of its candidates,
    /// and a bound of the magnitude of every angle whose sine the scan takes.
    fn under_read(omega: f64, interpolator: &Interpolator) -> (f64, f64, f64) {
        let delay = interpolator.delay();
        let mut candidates = vec![
            (1.0_f64, -delay * omega),
            (1.0_f64, -(delay - 1.0_f64) * omega),
        ];
        for phase in &interpolator.phases {
            let (mut real, mut imaginary) = (0.0_f64, 0.0_f64);
            let mut tap = 0.0_f64;
            for coefficient in phase {
                real += coefficient * libm::cos(omega * tap);
                imaginary -= coefficient * libm::sin(omega * tap);
                tap += 1.0_f64;
            }
            candidates.push((hypot(&[real, imaginary]), libm::atan2(imaginary, real)));
        }
        let periods = libm::floor(TAU / omega) + 1.0_f64;
        let high = candidates
            .iter()
            .fold(f64::NEG_INFINITY, |max, &(gain, _)| max.larger(gain));
        let step = PI / SCAN;
        let mut low = f64::INFINITY;
        for point in counted(SCAN) {
            let at = step * point;
            let mut largest = 0.0_f64;
            for frame in counted(periods) {
                let shift = omega * frame;
                for &(gain, phase) in &candidates {
                    let shifted = phase - shift;
                    largest = largest.larger(gain * libm::sin(at + shifted).abs());
                }
            }
            low = low.smaller(largest);
        }
        let turned = candidates
            .iter()
            .fold(0.0_f64, |max, &(_, phase)| max.larger(phase.abs()));
        (
            low - (high * step) / 2.0_f64,
            high,
            PI + turned + periods * omega,
        )
    }

    /// The ceiling of the default settings as an amplitude.
    fn ceiling() -> f64 {
        libm::pow(10.0_f64, CEILING_DBTP / 20.0_f64)
    }

    /// The lowest ceiling the engine compares a need with, in any render format (the oracle's
    /// `lowestCeiling`): the ceiling rounded toward zero in binary32, as a binary32 render's
    /// ceiling is, which lies below the engine's binary64 ceiling at its lowest,
    /// `ceiling()·(1 - 6u)` (`3u` and `2u` apart, and the product's rounding), as
    /// [`takes_as_its_lowest_ceiling_the_binary32_one_below_the_binary64_bound`] holds from the
    /// real constant. Written apart from the oracle's bit step: in [1/2, 1), where the ceiling
    /// lies, binary32's step is `2^-24`, so rounding toward zero is a floor at that step, and
    /// both scalings by `2^24` are exact.
    fn lowest_ceiling() -> f64 {
        binary32_floor(ceiling())
    }

    /// `value`, in [1/2, 1), rounded toward zero in binary32: a floor at binary32's step there,
    /// `2^-24`, both scalings exact.
    fn binary32_floor(value: f64) -> f64 {
        let step = 16_777_216.0_f64;
        libm::floor(value * step) / step
    }

    /// Whether `ceiling`'s binary32 floor lies below the engine's binary64 ceiling at its
    /// lowest, `ceiling·(1 - 6u)`, so that it is the lowest ceiling in every format.
    fn binary32_lies_lowest(ceiling: f64) -> bool {
        binary32_floor(ceiling) < ceiling * (1.0_f64 - 6.0_f64 * UNIT)
    }

    /// Whether the held need is exactly zero once the onset has left the window (the oracle's
    /// `heldIsZero`): the steady peak plus the largest estimate error over the formats at or
    /// below the lowest ceiling the engine compares it with.
    fn held_is_zero(peak: f64, error: f64) -> bool {
        peak + error <= lowest_ceiling()
    }

    /// Frames of `milliseconds` at `rate`, rounded to the nearest, halves up, at least one.
    fn frames_of(milliseconds: f64, rate: f64) -> f64 {
        let exact = (milliseconds * rate) / 1000.0_f64;
        let floor = libm::floor(exact);
        let rounded = if exact - floor >= 0.5_f64 {
            floor + 1.0_f64
        } else {
            floor
        };
        rounded.larger(1.0_f64)
    }

    /// `frequency` folded into `[0, rate / 2]`.
    fn fold(frequency: f64, rate: f64) -> f64 {
        let reduced = frequency % rate;
        reduced.smaller(rate - reduced)
    }

    /// The ideal sine of `input` at frame `index`, zero before frame 0, its phase reduced
    /// exactly first.
    fn signal(input: &Input, index: f64) -> f64 {
        if index < 0.0_f64 {
            0.0_f64
        } else {
            input.amplitude
                * libm::sin(
                    (TAU * ((input.frequency * index) % input.rate)) / input.rate + input.phase,
                )
        }
    }

    /// The detector's estimate at `frame`: the largest magnitude of the interval's ends and
    /// of each phase's sum.
    fn estimate(interpolator: &Interpolator, input: &Input, frame: f64) -> f64 {
        let delay = interpolator.delay();
        let mut largest = signal(input, frame - delay)
            .abs()
            .larger(signal(input, frame - delay + 1.0_f64).abs());
        for phase in &interpolator.phases {
            let mut sum = 0.0_f64;
            let mut tap = 0.0_f64;
            for coefficient in phase {
                sum += coefficient * signal(input, frame - tap);
                tap += 1.0_f64;
            }
            largest = largest.larger(sum.abs());
        }
        largest
    }

    /// The reduction an estimate `peak` needs: `max(0, (peak - c) / max(peak, c))`.
    fn need(peak: f64) -> f64 {
        let limit = ceiling();
        ((peak - limit) / peak.larger(limit)).larger(0.0_f64)
    }

    /// The largest sum of a phase's coefficient magnitudes, at least 1.
    fn spread(interpolator: &Interpolator) -> f64 {
        interpolator.phases.iter().fold(1.0_f64, |max, phase| {
            max.larger(
                phase
                    .iter()
                    .fold(0.0_f64, |sum, coefficient| sum + coefficient.abs()),
            )
        })
    }

    /// The bound of the ideal sine's error in the precision of `format`.
    fn sine_error_bound(amplitude: f64, frames: f64, format: Format) -> f64 {
        let magnitude = amplitude.abs();
        if magnitude == 0.0_f64 {
            return 0.0_f64;
        }
        let exponent = libm::ceil(libm::log2(magnitude));
        let accumulated =
            TAU * frames * libm::pow(2.0_f64, -52.0_f64) + libm::pow(2.0_f64, -48.0_f64);
        match format {
            Format::Binary64 => {
                libm::pow(2.0_f64, exponent.larger(-968.0_f64) - 54.0_f64) + magnitude * accumulated
            }
            Format::Binary64AsBinary32 => {
                libm::pow(2.0_f64, exponent.larger(-101.0_f64) - 25.0_f64) + magnitude * accumulated
            }
            Format::Binary32 => {
                libm::pow(2.0_f64, exponent.larger(-101.0_f64) - 25.0_f64)
                    + magnitude
                        * (libm::pow(2.0_f64, -22.0_f64)
                            + libm::pow(2.0_f64, -25.0_f64)
                            + libm::pow(2.0_f64, -33.0_f64)
                            + accumulated)
            }
        }
    }

    /// The bound of the error of a sum of `cables` full-scale sines in the precision of
    /// `format` (the oracle's `summedSineErrorBound`): each cable's error, the additions'
    /// `u·(1 + e)·(3 + 4 + … + k)` in any order of two-input additions, and, given as
    /// binary32, the sum's rounding at delivery.
    fn summed_sine_error_bound(cables: f64, frames: f64, format: Format) -> f64 {
        let accumulated =
            TAU * frames * libm::pow(2.0_f64, -52.0_f64) + libm::pow(2.0_f64, -48.0_f64);
        let (cable, unit) = if format == Format::Binary32 {
            (
                libm::pow(2.0_f64, -22.0_f64)
                    + libm::pow(2.0_f64, -25.0_f64)
                    + libm::pow(2.0_f64, -33.0_f64)
                    + accumulated,
                libm::pow(2.0_f64, -24.0_f64),
            )
        } else {
            (
                libm::pow(2.0_f64, -54.0_f64) + accumulated,
                libm::pow(2.0_f64, -53.0_f64),
            )
        };
        // 3 + 4 + … + k: the sum 1 + 2 + … + k less 1 + 2.
        let partials = cables * (cables + 1.0_f64) / 2.0_f64 - 3.0_f64;
        let delivered = if format == Format::Binary64AsBinary32 {
            libm::pow(2.0_f64, libm::ceil(libm::log2(cables)) - 25.0_f64)
        } else {
            0.0_f64
        };
        cables * cable + unit * (1.0_f64 + cable) * partials + delivered
    }

    /// The bound of the error of `input`'s sine in the precision of `format`: one sine's, or
    /// its cables' sum's.
    fn input_error_bound(input: &Input, format: Format) -> f64 {
        input.cables.map_or_else(
            || sine_error_bound(input.amplitude, input.frames, format),
            |cables| summed_sine_error_bound(cables, input.frames, format),
        )
    }

    /// Whether `value` is a binary32 value, a normal one or zero: its significand fits 24
    /// bits and its exponent binary32's normal range.
    fn is_binary32(value: f64) -> bool {
        let bits = value.to_bits();
        let exponent = (bits >> 52_u32) & 0x7ff;
        value == 0.0_f64 || (bits.trailing_zeros() >= 29_u32 && (897..=1150).contains(&exponent))
    }

    /// The error of the engine's peak estimate.
    fn estimate_error(interpolator: &Interpolator, input: &Input, format: Format) -> f64 {
        let taps = interpolator.taps;
        let spreading = spread(interpolator);
        let magnitude = input.amplitude.abs();
        let narrowed = if format == Format::Binary32
            && interpolator
                .phases
                .iter()
                .any(|phase| phase.iter().any(|&coefficient| !is_binary32(coefficient)))
        {
            BINARY32_UNIT
        } else {
            0.0_f64
        };
        let smallest = if format.computes_in_binary32() {
            libm::pow(2.0_f64, -126.0_f64)
        } else {
            libm::pow(2.0_f64, -1022.0_f64)
        };
        let roundings = libm::ceil(taps / 16.0_f64) + 4.0_f64;
        // The oracle's response, its angles, `G`'s root (`Math.hypot`, within `3.25u`) and
        // `R`'s scan (its `responseError`).
        let response =
            (taps + 1.0_f64 + 3.4_f64 * PI * (taps - 1.0_f64) + 3.25_f64 + 7.0_f64 + 21.6_f64 * PI)
                * UNIT
                * spreading
                + 1.7_f64 * PI * taps * UNIT;
        let coefficients = if interpolator.exact {
            0.0_f64
        } else {
            2.0_f64 * taps * (taps + 14.0_f64) * UNIT
        };
        let summed = ((roundings + 1.0_f64) * format.computing_unit() + narrowed) * spreading
            + response
            + coefficients;
        spreading * input_error_bound(input, format.computing())
            + summed * magnitude
            + 2.0_f64 * taps * smallest
    }

    /// The error of the engine's need.
    fn control_error(
        interpolator: &Interpolator,
        input: &Input,
        format: Format,
        lookahead: f64,
    ) -> f64 {
        estimate_error(interpolator, input, format) / ceiling()
            + (43.0_f64 * lookahead + 3.0_f64) * UNIT
            + slow_stall(input.rate)
            + release_remainder(lookahead)
    }

    /// The share of the control error the engine spends after the release stages: the Hann
    /// mean's and the gain's roundings, `43·L·u`.
    fn after_stages(lookahead: f64) -> f64 {
        43.0_f64 * lookahead * UNIT
    }

    /// The remainder `t` the control error holds for the release stages to end within,
    /// chosen as `ρ = (43L + 3)·u` (finding C02 of the catch-up review of the audio
    /// hardening).
    fn release_remainder(lookahead: f64) -> f64 {
        (43.0_f64 * lookahead + 3.0_f64) * UNIT
    }

    /// What the error holds beyond the need's own, the release's edge: what the stages leave
    /// after them (`ρ'`), the slow stage's stall and the remainder, summed first, as the
    /// oracle's `released` and `heldExcessOf` compute it.
    fn release_edge(rate: f64, lookahead: f64) -> f64 {
        after_stages(lookahead) + slow_stall(rate) + release_remainder(lookahead)
    }

    /// The most the held need can exceed the steady need, `D_b`: the error but the release's
    /// edge ([`release_edge`]), one subtraction, so that the plan's excess, the release's
    /// domain and its room all take the same value.
    fn held_excess_bound(error: f64, rate: f64, lookahead: f64) -> f64 {
        error - release_edge(rate, lookahead)
    }

    /// The most the slow stage can stall above a falling held need: `2u·(τ + 1)`.
    fn slow_stall(rate: f64) -> f64 {
        2.0_f64 * UNIT * ((RELEASE_MS * rate) / 1000.0_f64 + 1.0_f64)
    }

    /// The share a one-pole of `milliseconds` keeps per frame at `rate`.
    fn keep(milliseconds: f64, rate: f64) -> f64 {
        libm::exp(-1000.0_f64 / (milliseconds * rate))
    }

    /// The fast stage's keep at `rate`, raised by `4u`: the slowest it can release (the
    /// oracle's `fastKeep`).
    fn fast_keep(rate: f64) -> f64 {
        let fast_release =
            RELEASE_MS * (1.0_f64 - ADAPTIVITY) + (RELEASE_MS / FAST_RELEASE_DIVISOR) * ADAPTIVITY;
        keep(fast_release, rate) + 4.0_f64 * UNIT
    }

    /// The slow stage's keep at `rate`, lowered by `4u`: the fastest it can rise (`slowKeep`).
    fn slow_keep(rate: f64) -> f64 {
        keep(RELEASE_MS, rate) - 4.0_f64 * UNIT
    }

    /// The slow stage's keep at `rate`, raised by `4u`: the slowest it can fall
    /// (`slowFallKeep`).
    fn slow_fall_keep(rate: f64) -> f64 {
        keep(RELEASE_MS, rate) + 4.0_f64 * UNIT
    }

    /// Asserts the release's domain, as the oracle's `released` refuses outside it: a finite
    /// error above what the stages leave after them, their stall and the remainder, and a held
    /// excess from 0 to `D_b`. The edge is held a number first, so that the comparison, after
    /// `error.is_finite()`, refuses an error at or below it as its negation `!(error <= edge)`
    /// would: the two differ only at an edge that is not a number.
    fn assert_release_domain(error: f64, rate: f64, lookahead: f64, excess: f64) {
        let edge = release_edge(rate, lookahead);
        assert!(
            !edge.is_nan(),
            "the release's edge is a number: got {edge} at {rate} Hz and {lookahead} frames"
        );
        let largest = held_excess_bound(error, rate, lookahead);
        assert!(
            error.is_finite() && error > edge && excess >= 0.0_f64 && excess <= largest,
            "the release takes an error above {edge} and a held excess from 0 to {largest}: got {error} and {excess}"
        );
    }

    /// The slow stage's excess above the held need it falls toward, `steady + excess`, by
    /// frame `settled - 1`, the room it must fall within, `D_b - excess + t`, and the frames it
    /// takes to (unrounded, 0 when it is within already).
    fn slow_return(
        onset: f64,
        steady: f64,
        error: f64,
        (rate, settled, lookahead): (f64, f64, f64),
        excess: f64,
    ) -> (f64, f64, f64) {
        assert_release_domain(error, rate, lookahead, excess);
        let above =
            (onset + error) * (1.0_f64 - libm::pow(slow_keep(rate), settled)) - steady - excess;
        let room =
            held_excess_bound(error, rate, lookahead) - excess + release_remainder(lookahead);
        // An excess at or below its room takes no frame: the logarithm of 1, exactly +0.
        let frames = libm::log(above.larger(room) / room) / -libm::log(slow_fall_keep(rate));
        (above, room, frames)
    }

    /// The frames after `settled - 1` from which both release stages are within the steady
    /// need plus the error less `ρ'`, the larger of the fast stage's and the slow stage's
    /// ([`slow_return`]).
    fn released(
        onset: f64,
        steady: f64,
        error: f64,
        (rate, settled, lookahead): (f64, f64, f64),
        excess: f64,
    ) -> f64 {
        assert_release_domain(error, rate, lookahead, excess);
        // A steady need is a need, finite and 0 or more, as the oracle's `released` refuses.
        assert!(
            steady.is_finite() && steady >= 0.0_f64,
            "the release takes a finite steady need of 0 or more: got {steady}"
        );
        // Written as the oracle's `!(onset > steady)`: a NaN onset takes no release.
        if onset.partial_cmp(&steady) != Some(core::cmp::Ordering::Greater) {
            return 0.0_f64;
        }
        // The slow stage's rise is derived only within its share of the need, for at most the
        // frames that keep it there (the oracle's `riseShare`, `1 - 1/c`,
        // `c = 2 - 5/τ - 2.01·(1 - k)`, and `riseFrames`, `floor(ln(1 - share) / ln(k_s))`).
        let frames = RELEASE_MS * rate / 1000.0_f64;
        let share = 1.0_f64
            - 1.0_f64
                / (2.0_f64 - 5.0_f64 / frames - 2.01_f64 * (1.0_f64 - keep(RELEASE_MS, rate)));
        let rise = libm::floor(libm::log(1.0_f64 - share) / libm::log(slow_keep(rate)));
        assert!(
            settled <= rise,
            "the slow stage's rise is derived only within its share of the onset's need: {settled} frames at {rate} Hz reach beyond it"
        );
        let fast_frames = libm::ceil(
            libm::log((onset + error) / (steady + error - after_stages(lookahead)))
                / -libm::log(fast_keep(rate)),
        );
        let (_, _, slow_frames) =
            slow_return(onset, steady, error, (rate, settled, lookahead), excess);
        fast_frames.larger(libm::ceil(slow_frames))
    }

    /// The allowance of `format`: `(below, above)`.
    fn allowance(
        within: (f64, f64),
        input: &Input,
        error: f64,
        margin: f64,
        format: Format,
    ) -> (f64, f64) {
        let sample = format.computing_unit();
        let given = if format == Format::Binary64 {
            UNIT
        } else {
            BINARY32_UNIT
        };
        let delivered = if format == Format::Binary64AsBinary32 {
            BINARY32_UNIT
        } else {
            0.0_f64
        };
        let flushed = if format == Format::Binary64 {
            libm::pow(2.0_f64, -1022.0_f64)
        } else {
            libm::pow(2.0_f64, -126.0_f64)
        };
        let magnitude = input.amplitude.abs();
        let sine = input_error_bound(input, format.computing());
        (
            sine + magnitude * (error + margin)
                + within.0 * (5.0_f64 * UNIT + 2.0_f64 * given)
                + within.1 * (3.0_f64 * sample + delivered)
                + flushed,
            sine + magnitude * error + within.1 * (5.0_f64 * UNIT + sample + delivered) + flushed,
        )
    }

    /// Whether a fit of `conditioning` leaves the fundamental of a render within `error` of a
    /// sine of `amplitude` a margin above that error, its largest floor included
    /// (`spec/measurements.md`, "The oracle").
    fn has_margin(amplitude: f64, error: f64, conditioning: f64) -> bool {
        let unknowns = 2.0_f64 * f64::from(HARMONICS) + 1.0_f64;
        let fitted = ((2.0_f64 * unknowns).sqrt() * (1.0_f64 + conditioning).sqrt())
            / (1.0_f64 - conditioning);
        let floor =
            2.0_f64 * FLOOR * ((1.0_f64 + SQRT_2) * amplitude.abs() + (1.0_f64 + fitted) * error);
        let total = error + floor;
        amplitude.abs()
            - (total * (2.0_f64 * (1.0_f64 + conditioning)).sqrt()) / (1.0_f64 - conditioning)
            > 0.0_f64
    }

    /// The conditioning of the sine fit of `frequency` over `frames` frames of `input`'s
    /// rate, or `None` when the fit is refused, from `audio_testkit::measure`.
    fn conditioning(frequency: f64, input: &Input, frames: f64) -> Option<f64> {
        if frames < 1.0_f64 {
            return None;
        }
        let samples: Vec<f64> = counted(frames)
            .map(|frame| libm::sin((TAU * ((frequency * frame) % input.rate)) / input.rate))
            .collect();
        match measure::measure(&samples, input.sample_rate, frequency) {
            Ok(measured) => Some(measured.sine.conditioning),
            Err(MeasureError::TooShort { .. } | MeasureError::Unresolvable { .. }) => None,
            Err(other) => panic!("the sine fit at {frequency} Hz: {other}"),
        }
    }

    /// How far two derivations of the same plan may lie apart, each bound computed from
    /// the formulas below and the real values of the derivation (module doc, "The bounds").
    struct Bounds {
        /// The ceiling `c`, as either side computes it.
        ceiling: f64,
        /// `G`, the largest gain.
        gain: f64,
        /// `R`, the under-read.
        read: f64,
        /// A phase's sum of a signal's samples.
        peak: f64,
        /// The spread `H`.
        spread: f64,
    }

    /// The slack that covers the second-order terms of every bound: each bound is first
    /// order in `u` and in the bounds of `G`, `H` and `c`, which `bounds_of` asserts below
    /// `2^-35` of their values, so the terms it leaves out are below `2^-35` of it.
    const SECOND_ORDER: f64 = 1.000_000_001_f64;

    /// The bounds of a derivation through `interpolator` (taps `T`, spread `H`, gain `G`,
    /// largest angle scanned `a`) of a sine of `magnitude`, `u = 2^-53`:
    /// - a coefficient: `e_c = 2·(T + 14)·u` (the oracle's bound of each side, `kaiser`), 0
    ///   for BS.1770's table;
    /// - a sine or cosine of `libm` and of JavaScript, each within an ulp of exact, at most
    ///   1: `4u` apart;
    /// - a phase's response, `T` products and their sum: `T·e_c + 4u·H + 2·T·u·H`;
    /// - `G`, the largest root of a sum of two squares (`Math.hypot`, V8's `MathHypot`, and
    ///   this file's copy of it, `hypot`, each within `3.25u` relative for two arguments):
    ///   `√2·e_r + 6.5u·G`;
    /// - `R`: each candidate's `g·|sin(t + ψ)|` moves by its gain's bound, by its phase's
    ///   (`atan2` within an ulp of `π` on either side, `4πu·g`, and the response's own,
    ///   `√2·e_r`), by the two roundings of its angle on either side (`8u·a·g`) and by its
    ///   sine's (`4u·g`); the minimum of maxima moves by no more, and the scan's correction
    ///   by `e_G·π / (2·SCAN)`;
    /// - the ceiling, `10^(-1/20)` within an ulp on either side: `4u·c`;
    /// - a sample of the sine, its sine and its product with the amplitude: `6u·|A|`;
    /// - a peak estimate, `T` products of a coefficient and a sample and their sum:
    ///   `T·e_c·|A| + 6u·|A|·H + 2·T·u·H·|A|`, or a sample's own;
    /// - the spread, `T` magnitudes summed: `T·e_c + 2·T·u·H`.
    fn bounds_of(interpolator: &Interpolator, magnitude: f64, gain: f64, angle: f64) -> Bounds {
        let taps = interpolator.taps;
        let spread = spread(interpolator);
        let coefficient = if interpolator.exact {
            0.0_f64
        } else {
            2.0_f64 * (taps + 14.0_f64) * UNIT
        };
        let trigonometric = 4.0_f64 * UNIT;
        let response = taps * coefficient + trigonometric * spread + 2.0_f64 * taps * UNIT * spread;
        let largest = SQRT_2 * response + 6.5_f64 * UNIT * gain;
        let read = largest
            + SQRT_2 * response
            + gain * (4.0_f64 * PI * UNIT + 8.0_f64 * UNIT * angle + trigonometric)
            + largest * PI / (2.0_f64 * SCAN);
        let signal = 6.0_f64 * UNIT * magnitude;
        let bounds = Bounds {
            ceiling: 4.0_f64 * UNIT * ceiling(),
            gain: largest,
            read,
            peak: signal.larger(
                taps * coefficient * magnitude
                    + signal * spread
                    + 2.0_f64 * taps * UNIT * spread * magnitude,
            ),
            spread: taps * coefficient + 2.0_f64 * taps * UNIT * spread,
        };
        for (name, relative) in [
            ("G", bounds.gain / gain),
            ("H", bounds.spread / spread),
            ("c", bounds.ceiling / ceiling()),
        ] {
            assert!(
                relative < libm::pow(2.0_f64, -35.0_f64),
                "{name}'s bound, {relative:e} of it, is first order"
            );
        }
        bounds
    }

    /// `interpolator` with every coefficient `c_j` of each phase moved by `push` along
    /// `sign(cos(ω·j + θ))`, `θ` the angle of the phase's response at `omega`, so that the
    /// response's magnitude grows by `push · Σ |cos(ω·j + θ)|`: the most a phase's gain
    /// can move when each coefficient moves by `push`, short of a factor of about `2/π`.
    fn pushed(mut interpolator: Interpolator, omega: f64, push: f64) -> Interpolator {
        for phase in &mut interpolator.phases {
            let (mut real, mut imaginary) = (0.0_f64, 0.0_f64);
            for (coefficient, tap) in phase.iter().zip(counted(f64::INFINITY)) {
                real += coefficient * libm::cos(omega * tap);
                imaginary -= coefficient * libm::sin(omega * tap);
            }
            let angle = libm::atan2(imaginary, real);
            for (coefficient, tap) in phase.iter_mut().zip(counted(f64::INFINITY)) {
                *coefficient += push * libm::copysign(1.0_f64, libm::cos(omega * tap + angle));
            }
        }
        interpolator
    }

    /// The bound of `quotient = c / denominator` given the bound of the denominator: the
    /// ceiling's, the denominator's, and the division's rounding on either side.
    fn quotient_bound(bounds: &Bounds, denominator: f64, moved: f64) -> f64 {
        let limit = ceiling();
        (bounds.ceiling * denominator + limit * moved) / (denominator * (denominator - moved))
            + 2.0_f64 * UNIT * limit / denominator
    }

    /// The bound of a need of a peak moved by `moved`: `need` is `1/c`-Lipschitz in the
    /// peak and in the ceiling, and its difference and quotient round by `u` each, at most 1,
    /// on either side.
    fn need_bound(bounds: &Bounds, moved: f64) -> f64 {
        (moved + bounds.ceiling) / ceiling() + 4.0_f64 * UNIT
    }

    /// The bound of `x` mod 1 as an argument of `ceil` is sound: `x` lies farther from every
    /// whole number than `moved`.
    fn clear_of_whole(value: f64, moved: f64) -> bool {
        (value - libm::floor(value)).smaller(libm::ceil(value) - value) > moved
    }

    /// The bound of the steady need: 0 where the steady peak, moved by its bound `moved`, lies
    /// below the ceiling `limit` by more than the ceiling's own bound, the need then exactly
    /// zero on either side (as `least` and the onset's decision, both needs zero, take it);
    /// `bound` otherwise.
    fn steady_need_bound(
        (peak, moved): (f64, f64),
        (limit, ceiling_bound): (f64, f64),
        bound: f64,
    ) -> f64 {
        if peak + moved + ceiling_bound < limit {
            0.0_f64
        } else {
            bound
        }
    }

    /// The onset's need against the steady one, when either may be above zero: unsound when
    /// they lie apart by no more than `bound`, the sum of their bounds, so that the rounding
    /// could reverse which is larger.
    fn onset_decision(onset: f64, steady: f64, bound: f64, both_zero: bool) -> Option<String> {
        (!both_zero && (onset - steady).abs() <= bound)
            .then(|| format!("the onset's need {onset} against the steady {steady}"))
    }

    /// The steady peak against the ceiling: unsound when it lies within `bound` of it.
    fn ceiling_decision(peak: f64, limit: f64, bound: f64) -> Option<String> {
        ((peak - limit).abs() <= bound)
            .then(|| format!("the steady peak {peak} against the ceiling"))
    }

    /// The held need's zero: unsound when the steady peak plus the largest estimate error lies
    /// within `bound` of the ceiling less `4u` (`margin` its distance, signed).
    fn held_zero_decision(margin: f64, bound: f64) -> Option<String> {
        (margin.abs() <= bound).then(|| format!("the held need's zero, {margin} from the ceiling"))
    }

    /// The bound of the slow stage's excess above the held need ([`slow_return`]), each input given
    /// with its own bound: the onset's need, the steady need's bound, the smallest error with the
    /// largest error's bound, and the rate with the frames settled. It sums the onset's and the
    /// steady need's bounds, the error's, `8u` of the onset plus the error for the product, the
    /// power and the subtractions, and the slow keep's own error raised to the frames settled: the
    /// oracle's `exp` and `libm::exp` each within an ulp (`u`, the keeps lying in [0.5, 1)) of
    /// exact, and `u` more for the `4u` shift, so the two keeps lie within `3u` of each other
    /// (finding C30b of the catch-up review of the audio hardening), which moves `k^settled` by at
    /// most `settled·3u·(k + 3u)^(settled - 1)` (the mean value theorem, `k` the twin's keep),
    /// times the onset plus the error.
    fn slow_excess_bound(
        (onset, onset_bound): (f64, f64),
        steady_bound: f64,
        (smallest, largest_error_bound): (f64, f64),
        (rate, settled): (f64, f64),
    ) -> f64 {
        let keeps_apart = 3.0_f64 * UNIT;
        onset_bound
            + largest_error_bound
            + 8.0_f64 * UNIT * (onset + smallest)
            + steady_bound
            + settled
                * keeps_apart
                * libm::pow(slow_keep(rate) + keeps_apart, settled - 1.0_f64)
                * (onset + smallest)
    }

    /// The slow stage's excess against its room: unsound when they lie within `bound`.
    fn slow_excess_decision(above: f64, room: f64, bound: f64) -> Option<String> {
        ((above - room).abs() <= bound)
            .then(|| format!("the slow stage's excess {above} against its room {room}"))
    }

    /// The slow stage's frames, rounded up: unsound when they lie within `bound` of a whole
    /// frame.
    fn slow_frames_decision(frames: f64, bound: f64) -> Option<String> {
        (!clear_of_whole(frames, bound))
            .then(|| format!("the slow stage's frames {frames}, rounded up"))
    }

    /// The fast stage's frames, rounded up: unsound when they lie within `bound` of a whole
    /// frame.
    fn fast_frames_decision(frames: f64, bound: f64) -> Option<String> {
        (!clear_of_whole(frames, bound))
            .then(|| format!("the fast stage's frames {frames}, rounded up"))
    }

    /// The margin of the format `key`: unsound when its decision differs between the lenient
    /// and the strict ends of the bounds.
    fn margin_decision(lenient: bool, strict: bool, key: &str) -> Option<String> {
        (lenient != strict).then(|| format!("the margin in {key}"))
    }

    /// The plan of `input`, or the kind of its refusal, as `limitedPlan` derives it, every
    /// coefficient pushed by `push` toward a larger response of its phase ([`pushed`]; 0 for
    /// the plan itself); and every decision the plan takes nearer its boundary than the
    /// bounds allow (none when the bounds make it sound).
    #[expect(
        clippy::too_many_lines,
        reason = "it follows limitedPlan's steps in their order, each with its bound and its decision, so that a reader compares the two step by step"
    )]
    fn plan(input: &Input, push: f64) -> (Derived, Vec<String>) {
        let mut unsound = Vec::new();
        let frequency = fold(input.frequency, input.rate);
        let lookahead = frames_of(input.lookahead, input.rate);
        let window = lookahead + 2.0_f64;
        if frequency <= 0.0_f64 || frequency >= input.rate / 2.0_f64 {
            return (
                Derived::Refused("not-between-dc-and-nyquist", None),
                unsound,
            );
        }
        if input.rate / frequency > window {
            return (Derived::Refused("period-exceeds-window", None), unsound);
        }
        let interpolator = pushed(
            interpolator(&input.detector),
            (TAU * frequency) / input.rate,
            push,
        );
        let (low, high, angle) = under_read((TAU * frequency) / input.rate, &interpolator);
        let magnitude = input.amplitude.abs();
        let bounds = bounds_of(&interpolator, magnitude, high, angle);
        let limit = ceiling();
        let within = (
            magnitude.smaller(limit / high),
            magnitude.smaller(limit / low),
        );
        // `min(A, c/x)` is `A` itself on either side when `A` lies below `c/x` by more
        // than the quotient's bound: exact, bound 0.
        let least = |denominator: f64, moved: f64| {
            let bound = quotient_bound(&bounds, denominator, moved);
            if magnitude < limit / denominator - bound {
                0.0_f64
            } else {
                bound
            }
        };
        let within_bounds = (least(high, bounds.gain), least(low, bounds.read));
        let taps = interpolator.taps;
        let (mut onset, mut onset_peak) = (f64::NEG_INFINITY, 0.0_f64);
        for frame in counted(taps - 1.0_f64) {
            let peak = estimate(&interpolator, input, frame);
            onset = onset.larger(need(peak));
            onset_peak = onset_peak.larger(peak);
        }
        let onset_bound = need_bound(&bounds, bounds.peak);
        let steady = need(magnitude * high);
        let steady_bound = steady_need_bound(
            (
                magnitude * high,
                magnitude * bounds.gain + 2.0_f64 * UNIT * magnitude * high,
            ),
            (limit, bounds.ceiling),
            need_bound(
                &bounds,
                magnitude * bounds.gain + 2.0_f64 * UNIT * magnitude * high,
            ),
        );
        let margin = lookahead * MARGIN_PER_FRAME;
        let error = |format| control_error(&interpolator, input, format, lookahead);
        let error_bound = |format: Format| {
            let estimated = estimate_error(&interpolator, input, format);
            let unit = format.computing_unit();
            let sensitivity = input_error_bound(input, format.computing())
                + ((libm::ceil(taps / 16.0_f64) + 5.0_f64) * unit
                    + BINARY32_UNIT
                    + (taps + 1.0_f64) * UNIT)
                    * magnitude;
            let moved = bounds.spread * sensitivity + 16.0_f64 * UNIT * estimated;
            moved / limit
                + estimated * bounds.ceiling / (limit * limit)
                + 8.0_f64 * UNIT * error(format)
        };
        let largest_error_bound = Format::ALL
            .into_iter()
            .fold(0.0_f64, |max, format| max.larger(error_bound(format)));
        let settled = taps - 2.0_f64 + window;
        let smallest = Format::ALL
            .into_iter()
            .fold(f64::INFINITY, |min, format| min.smaller(error(format)))
            + margin;
        // The held need is zero only where even the largest estimate error over the formats
        // leaves the steady peak at or below the engine's ceiling (the oracle's `heldIsZero`);
        // otherwise it may exceed steady by D_b, from the smallest error, where every condition
        // of the release is hardest.
        let largest_estimate = Format::ALL.into_iter().fold(0.0_f64, |max, format| {
            max.larger(estimate_error(&interpolator, input, format))
        });
        let excess = if steady == 0.0_f64 && held_is_zero(magnitude * high, largest_estimate) {
            0.0_f64
        } else {
            held_excess_bound(smallest, input.rate, lookahead)
        };
        // Both needs are exactly 0 on either side when both peaks lie below the ceiling by
        // more than their bounds; otherwise they must lie apart by more than theirs.
        let unlimited = |peak: f64, moved: f64| peak + moved + bounds.ceiling < limit;
        let both_zero = unlimited(onset_peak, bounds.peak)
            && unlimited(
                magnitude * high,
                magnitude * bounds.gain + 2.0_f64 * UNIT * magnitude * high,
            );
        unsound.extend(onset_decision(
            onset,
            steady,
            onset_bound + steady_bound,
            both_zero,
        ));
        if onset > steady {
            unsound.extend(ceiling_decision(
                magnitude * high,
                limit,
                magnitude * bounds.gain + bounds.ceiling + 2.0_f64 * UNIT * magnitude * high,
            ));
            // The held need is zero only where even the largest estimate error leaves the steady
            // peak at or below the engine's ceiling: a decision clear of its boundary by more
            // than the bounds of the peak and the ceiling.
            if steady == 0.0_f64 {
                let margin_to_ceiling =
                    magnitude * high + largest_estimate - ceiling() * (1.0_f64 - 4.0_f64 * UNIT);
                unsound.extend(held_zero_decision(
                    margin_to_ceiling,
                    magnitude * bounds.gain + bounds.ceiling + 2.0_f64 * UNIT * magnitude * high,
                ));
            }
            // The slow stage's excess against its room, and its frames rounded up: each
            // clear of its boundary by more than the bounds of its inputs.
            let (above, room, slow_frames) = slow_return(
                onset,
                steady,
                smallest,
                (input.rate, settled, lookahead),
                excess,
            );
            let above_bound = slow_excess_bound(
                (onset, onset_bound),
                steady_bound,
                (smallest, largest_error_bound),
                (input.rate, settled),
            );
            unsound.extend(slow_excess_decision(
                above,
                room,
                above_bound + largest_error_bound,
            ));
            if slow_frames > 0.0_f64 {
                let fall = -libm::log(slow_fall_keep(input.rate));
                let relative = (above_bound / above + largest_error_bound / room + 4.0_f64 * UNIT)
                    / fall
                    + slow_frames * (8.0_f64 * UNIT / fall + 4.0_f64 * UNIT);
                unsound.extend(slow_frames_decision(slow_frames, relative));
            }
        }
        let decayed = released(
            onset,
            steady,
            smallest,
            (input.rate, settled, lookahead),
            excess,
        );
        // The frames the fast stage takes, rounded up, when it has any to take.
        if onset > steady {
            let falling = -libm::log(fast_keep(input.rate));
            let target = steady + smallest - after_stages(lookahead);
            let ratio = libm::log((onset + smallest) / target);
            let ratio_bound = (onset_bound + largest_error_bound) / (onset + smallest)
                + (steady_bound + largest_error_bound) / target
                + 4.0_f64 * UNIT
                + 4.0_f64 * UNIT * ratio.abs();
            let value = ratio / falling;
            unsound.extend(fast_frames_decision(
                value,
                ratio_bound / falling + value * (8.0_f64 * UNIT / falling + 4.0_f64 * UNIT),
            ));
        }
        let delay = lookahead + interpolator.delay();
        // From `max(T1, T1 - 1 + j) + L - 1`: every release the Hann window reads holds a whole
        // window of steady estimates; never before the latency, by at least `T/2 + L - 1`
        // frames (the oracle's step 6).
        let start = settled - 1.0_f64 + decayed.larger(1.0_f64) + lookahead - 1.0_f64;
        // A case ending before its start, refused as the oracle refuses it: not measurable.
        if input.frames < start {
            return (Derived::Refused("not-measurable", Some(start)), unsound);
        }
        let measured = (input.frames - start).smaller(f64::from(MAX_FRAMES));
        let Some(fit) = conditioning(frequency, input, measured) else {
            return (Derived::Refused("not-measurable", None), unsound);
        };
        let middle = f64::midpoint(within.0, within.1);
        let middle_bound =
            f64::midpoint(within_bounds.0, within_bounds.1) + 2.0_f64 * UNIT * middle;
        let mut allowances = serde_json::Map::new();
        let mut allowance_bounds = serde_json::Map::new();
        for format in Format::ALL {
            let (below, above) = allowance(within, input, error(format), margin, format);
            let sample = format.computing_unit();
            let given = if format == Format::Binary64 {
                UNIT
            } else {
                BINARY32_UNIT
            };
            let delivered = if format == Format::Binary64AsBinary32 {
                BINARY32_UNIT
            } else {
                0.0_f64
            };
            let moved = magnitude * error_bound(format);
            let bound = (
                moved
                    + within_bounds.0 * (5.0_f64 * UNIT + 2.0_f64 * given)
                    + within_bounds.1 * (3.0_f64 * sample + delivered)
                    + 16.0_f64 * UNIT * below,
                moved
                    + within_bounds.1 * (5.0_f64 * UNIT + sample + delivered)
                    + 16.0_f64 * UNIT * above,
            );
            let limited = (within.1 - within.0) / 2.0_f64 + below.larger(above);
            let limited_bound = middle_bound + bound.0.larger(bound.1) + 4.0_f64 * UNIT * limited;
            // `has_margin` grows with the amplitude and falls with the error and the
            // conditioning: the decision is sound when it is the same at both extremes of
            // the bounds and of every conditioning the fit accepts.
            let lenient = has_margin(middle + middle_bound, limited - limited_bound, 0.0_f64);
            let strict = has_margin(
                middle - middle_bound,
                limited + limited_bound,
                measure::CONDITIONING_MAX,
            );
            unsound.extend(margin_decision(lenient, strict, format.key()));
            if !has_margin(middle, limited, fit) {
                return (Derived::Refused("no-margin", None), unsound);
            }
            assert_eq!(
                allowances.insert(
                    format.key().to_owned(),
                    serde_json::json!({ "below": below, "above": above }),
                ),
                None,
                "one allowance per format"
            );
            assert_eq!(
                allowance_bounds.insert(
                    format.key().to_owned(),
                    serde_json::json!({
                        "below": bound.0 * SECOND_ORDER,
                        "above": bound.1 * SECOND_ORDER,
                    }),
                ),
                None,
                "one bound per format"
            );
        }
        (
            Derived::Plan(
                serde_json::json!({
                    "frequency": frequency,
                    "latency": delay,
                    "start": start,
                    "within": { "lowest": within.0, "highest": within.1 },
                    "onset": onset,
                    "steady": steady,
                    "allowances": allowances,
                }),
                serde_json::json!({
                    "frequency": 0.0_f64,
                    "latency": 0.0_f64,
                    "start": 0.0_f64,
                    "within": {
                        "lowest": within_bounds.0 * SECOND_ORDER,
                        "highest": within_bounds.1 * SECOND_ORDER,
                    },
                    "onset": onset_bound * SECOND_ORDER,
                    "steady": steady_bound * SECOND_ORDER,
                    "allowances": allowance_bounds,
                }),
            ),
            unsound,
        )
    }

    /// The most cables a summed sine is summed from, as the vectors' file holds it: the
    /// oracle's `MAX_CABLES`, written there by its generator, whose reader holds the file to it,
    /// so that every reader of the vectors reads one source.
    fn most_cables() -> f64 {
        let root: Value = serde_json::from_str(VECTORS).expect("the vectors read");
        number(&root, "max_cables")
    }

    /// The count of cables of a vector's `input`, absent for one sine: read as the oracle's
    /// reader of the vectors reads it (`settling-vectors.test.ts`, `inputOf`), whole, from 2 to
    /// `most` (the file's, [`most_cables`]), its amplitude that count; the same two refusals, in
    /// the same words.
    ///
    /// # Errors
    ///
    /// When the cables are not a whole number from 2 to `most`, or the amplitude is not their
    /// count.
    fn cables_of(input: &Value, most: f64) -> Result<Option<f64>, String> {
        let Some(cables) = input.get("cables") else {
            return Ok(None);
        };
        let count = cables
            .as_f64()
            .filter(|&count| {
                (2.0_f64..=most).contains(&count) && libm::trunc(count).to_bits() == count.to_bits()
            })
            .ok_or_else(|| "a count of cables out of the parser's range".to_owned())?;
        let amplitude = number(input, "amplitude");
        if amplitude.to_bits() != count.to_bits() {
            return Err(format!(
                "a summed sine's amplitude, {amplitude}, is not its count of cables, {count}"
            ));
        }
        Ok(Some(count))
    }

    #[test]
    fn reads_a_summed_sines_cables_only_from_2_to_the_files_most_whole_its_amplitude_their_count() {
        let input = |amplitude: f64, cables: Value| serde_json::json!({ "amplitude": amplitude, "cables": cables });
        let most = most_cables();
        // The oracle's bound, which its own tests pin, read from the file; above the fixtures'.
        assert!(most >= 4.0_f64, "the file's most cables, {most}");
        assert_eq!(
            cables_of(&serde_json::json!({ "amplitude": 0.5_f64 }), most),
            Ok(None)
        );
        for whole in [2.0_f64, 4.0_f64, most] {
            assert_eq!(
                cables_of(&input(whole, whole.into()), most),
                Ok(Some(whole))
            );
        }
        for cables in [
            Value::from(1.0_f64),
            Value::from(most + 1.0_f64),
            Value::from(2.5_f64),
            Value::from("4"),
        ] {
            let amplitude = cables.as_f64().unwrap_or(4.0_f64);
            assert_eq!(
                cables_of(&input(amplitude, cables), most),
                Err("a count of cables out of the parser's range".to_owned())
            );
        }
        // The bound is the one given: one more, and one past the file's count reads.
        assert_eq!(
            cables_of(
                &input(most + 1.0_f64, (most + 1.0_f64).into()),
                most + 1.0_f64
            ),
            Ok(Some(most + 1.0_f64))
        );
        assert_eq!(
            cables_of(&input(3.0_f64, 4.0_f64.into()), most),
            Err("a summed sine's amplitude, 3, is not its count of cables, 4".to_owned())
        );
    }

    /// Every vector's name, input and plan (or refusal).
    fn vectors() -> Vec<(String, Input, Value)> {
        let root: Value = serde_json::from_str(VECTORS).expect("the vectors read");
        assert_eq!(root["scheme"], "limited-settling/2", "the vectors' scheme");
        let most = most_cables();
        root["vectors"]
            .as_array()
            .expect("a list of vectors")
            .iter()
            .map(|vector| {
                let input = &vector["input"];
                (
                    vector["name"].as_str().expect("a name").to_owned(),
                    Input {
                        rate: number(input, "rate"),
                        sample_rate: SampleRate::new(
                            u32::try_from(input["rate"].as_u64().expect("a whole rate"))
                                .expect("a rate below 2^32"),
                        )
                        .expect("a supported rate"),
                        detector: input["detector"].as_str().expect("a detector").to_owned(),
                        lookahead: number(input, "lookahead_ms"),
                        frequency: number(input, "frequency"),
                        amplitude: number(input, "amplitude"),
                        phase: number(input, "phase"),
                        cables: cables_of(input, most).unwrap_or_else(|error| panic!("{error}")),
                        frames: number(input, "frames"),
                    },
                    vector["plan"].clone(),
                )
            })
            .collect()
    }

    /// The paths of a plan's numbers, as the vectors lay them out.
    fn paths() -> Vec<Vec<&'static str>> {
        let mut paths = vec![
            vec!["start"],
            vec!["latency"],
            vec!["frequency"],
            vec!["within", "lowest"],
            vec!["within", "highest"],
            vec!["onset"],
            vec!["steady"],
        ];
        for format in Format::ALL {
            for side in ["below", "above"] {
                paths.push(vec!["allowances", format.key(), side]);
            }
        }
        paths
    }

    /// The number at `path` in `plan`, if there is one.
    fn at(plan: &Value, path: &[&str]) -> Option<f64> {
        path.iter()
            .try_fold(plan, |value, key| value.get(*key))?
            .as_f64()
    }

    /// Every difference between the `derived` plan or refusal and the `expected` one: each
    /// number compared within its bound (exactly where the bound is 0), a refusal by its
    /// kind.
    fn differences(derived: &Derived, expected: &Value) -> Vec<String> {
        match (derived, expected.get("refused").and_then(Value::as_str)) {
            (Derived::Refused(kind, _), Some(wanted)) if *kind == wanted => Vec::new(),
            (Derived::Refused(kind, _), wanted) => {
                vec![format!(
                    "refused as {kind}, where the vector holds {wanted:?}"
                )]
            }
            (Derived::Plan(..), Some(wanted)) => {
                vec![format!(
                    "a plan, where the vector holds the refusal {wanted}"
                )]
            }
            (Derived::Plan(plan, bounds), None) => {
                let mut found: Vec<String> = paths()
                    .into_iter()
                    .filter_map(|path| {
                        let (ours, theirs) = (at(plan, &path), at(expected, &path));
                        let bound = at(bounds, &path).expect("a bound for every number");
                        let same =
                            matches!((ours, theirs), (Some(mine), Some(held)) if (mine - held).abs() <= bound);
                        (!same).then(|| {
                            format!(
                                "{}: {ours:?} derived, {theirs:?} held, within {bound:e}",
                                path.join(".")
                            )
                        })
                    })
                    .collect();
                let keys = |value: &Value| {
                    value
                        .as_object()
                        .map(|object| object.keys().cloned().collect::<Vec<_>>())
                };
                if keys(plan) != keys(expected) {
                    found.push(format!(
                        "keys {:?} derived, {:?} held",
                        keys(plan),
                        keys(expected)
                    ));
                }
                found
            }
        }
    }

    /// The largest bound of each family of numbers a plan accepts, against its value: the
    /// range within `2^-35` of its value, as `G`, `H` and `c` ([`bounds_of`]); a need, at most
    /// 1, within `2^-32`; an allowance within `2^-24` of its value in binary64, `2^-30`
    /// given as binary32, `2^-36` in binary32. Each lies a few powers of two above the
    /// largest the vectors give (measured 2026-12-08: the range `1.2e-11` of it, a need
    /// `2.6e-11`, an allowance `9.7e-9`, `9.4e-11` and `1.6e-12` of it), so that each
    /// bound inflated by `2^10` fails in some vector, whatever its derivation.
    fn loose_bounds(plan: &Value, bounds: &Value) -> Vec<String> {
        paths()
            .into_iter()
            .filter_map(|path| {
                let value = at(plan, &path).expect("a number").abs();
                let bound = at(bounds, &path).expect("a bound");
                let cap = match path[0] {
                    "within" => libm::pow(2.0_f64, -35.0_f64) * value,
                    "onset" | "steady" => libm::pow(2.0_f64, -32.0_f64),
                    "allowances" => match path[1] {
                        "binary64" => libm::pow(2.0_f64, -24.0_f64) * value,
                        "binary64-as-binary32" => libm::pow(2.0_f64, -30.0_f64) * value,
                        _ => libm::pow(2.0_f64, -36.0_f64) * value,
                    },
                    _ => 0.0_f64,
                };
                (bound > cap).then(|| format!("{}: bound {bound:e} above {cap:e}", path.join(".")))
            })
            .collect()
    }

    /// `value` with every number multiplied by `factor`.
    fn scaled(value: &Value, factor: f64) -> Value {
        match value {
            Value::Number(number) => {
                serde_json::json!(number.as_f64().expect("a number") * factor)
            }
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(key, inner)| (key.clone(), scaled(inner, factor)))
                    .collect(),
            ),
            other @ (Value::Null | Value::Bool(_) | Value::String(_) | Value::Array(_)) => {
                other.clone()
            }
        }
    }

    #[test]
    fn takes_the_held_excess_bound_into_the_release_s_domain_at_every_rounding() {
        // Light review of catch-up run 10, finding L2-1: D_b written as three subtractions
        // rounded above the domain's one, error - (ρ' + σ + t), and the release refused its
        // own plan's excess. The forms differ only where the error's unit in the last place
        // exceeds the edge's terms (found by a sweep, 2026-12-17; no plan's error is that
        // large); this error at 8 kHz with a lookahead of one frame is one such.
        let (error, rate, lookahead) = (21.778_478_667_044_446_f64, 8_000.0_f64, 1.0_f64);
        let sequential =
            error - after_stages(lookahead) - slow_stall(rate) - release_remainder(lookahead);
        assert!(sequential > error - release_edge(rate, lookahead));
        let excess = held_excess_bound(error, rate, lookahead);
        assert_eq!(
            excess.to_bits(),
            (error - release_edge(rate, lookahead)).to_bits()
        );
        assert_release_domain(error, rate, lookahead, excess);
    }

    #[test]
    fn takes_the_held_need_as_zero_only_at_or_below_the_binary32_ceiling() {
        // Light review of catch-up run 10, finding L1-1: the old threshold, the binary64
        // ceiling less 4u, took a held need above a binary32 render's ceiling as zero.
        let lowest = CEILING32;
        assert_eq!(lowest_ceiling().to_bits(), lowest.to_bits());
        assert!(held_is_zero(lowest, 0.0_f64));
        assert!(held_is_zero(lowest - 1e-3_f64, 1e-3_f64));
        assert!(!held_is_zero(f64::from_bits(lowest.to_bits() + 1), 0.0_f64));
        assert!(held_is_zero(f64::from_bits(lowest.to_bits() - 1), 0.0_f64));
        assert!(!held_is_zero(lowest - 1e-3_f64, 2e-3_f64));
        let old = ceiling() * (1.0_f64 - 4.0_f64 * UNIT);
        assert!(!held_is_zero(old, 0.0_f64));
        assert!(!held_is_zero(f64::midpoint(old, lowest), 0.0_f64));
    }

    #[test]
    fn takes_as_its_lowest_ceiling_the_binary32_one_below_the_binary64_bound() {
        // Third light review of the fixes of the catch-up review of the audio hardening,
        // finding 3 of reviewer S2: the twin of the oracle's lowestCeiling, which rounds the
        // ceiling itself. The ceiling lies about 2.98e-8 above its binary32 floor, about half a
        // binary32 step, far beyond the 6u, about 6.7e-16, that the engine's binary64 ceiling
        // may lie below it: the binary32 floor is the lowest in every format.
        let lowest = CEILING32;
        assert_eq!(binary32_floor(ceiling()).to_bits(), lowest.to_bits());
        assert!(binary32_lies_lowest(ceiling()));
        assert_eq!(
            binary32_floor(ceiling() * (1.0_f64 - 6.0_f64 * UNIT)).to_bits(),
            lowest.to_bits(),
            "the factor changes no bit"
        );
        assert_eq!(lowest_ceiling().to_bits(), lowest.to_bits());
        // The cheat it catches: a ceiling within 6u above its binary32 floor, whose floor
        // would not lie below the binary64 bound.
        let planted = lowest * (1.0_f64 + 3.0_f64 * UNIT);
        assert_eq!(binary32_floor(planted).to_bits(), lowest.to_bits());
        assert!(!binary32_lies_lowest(planted));
    }

    #[test]
    fn refuses_an_error_at_below_and_not_a_number_of_the_release_s_edge_each_message_whole() {
        // The edge at 48 kHz and 72 frames: ρ' + σ + t, 15,797 units of 2^-53, asserted apart.
        let at = (48_000.0_f64, 84.0_f64, 72.0_f64);
        let edge = 15_797.0_f64 * UNIT;
        assert_eq!(release_edge(at.0, at.2).to_bits(), edge.to_bits());
        let below = f64::from_bits(edge.to_bits() - 1);
        // Each error with the largest excess its message names: the error less the edge, 0 at
        // the edge, one ulp of the edge below it, NaN for NaN.
        for (error, largest) in [(edge, 0.0_f64), (below, below - edge), (f64::NAN, f64::NAN)] {
            assert_eq!(
                panic_message(|| released(1.0_f64, 0.0_f64, error, at, 0.0_f64)),
                Some(format!(
                    "the release takes an error above {edge} and a held excess from 0 to {largest}: got {error} and 0"
                )),
                "the error {error}"
            );
        }
        // One ulp above the edge, the error is in its domain: a release, not a refusal.
        let above = f64::from_bits(edge.to_bits() + 1);
        assert_eq!(
            panic_message(|| released(1.0_f64, 0.0_f64, above, at, 0.0_f64)),
            None
        );
    }

    #[test]
    fn refuses_a_release_edge_that_is_not_a_number_before_its_comparison() {
        // The domain's comparison `error > edge` follows `error.is_finite()`, so that its
        // negation `!(error <= edge)` differs from it only at an edge that is not a number:
        // the edge is held a number before it is compared, and every input that makes it so,
        // a rate or a lookahead that is not a number, or infinities of opposite signs (the
        // stall's rate and the stages' lookahead, in either orientation), is refused by that
        // hold, never by the comparison.
        for (rate, lookahead, message) in [
            (
                f64::NAN,
                72.0_f64,
                "the release's edge is a number: got NaN at NaN Hz and 72 frames",
            ),
            (
                48_000.0_f64,
                f64::NAN,
                "the release's edge is a number: got NaN at 48000 Hz and NaN frames",
            ),
            (
                f64::INFINITY,
                f64::NEG_INFINITY,
                "the release's edge is a number: got NaN at inf Hz and -inf frames",
            ),
            (
                f64::NEG_INFINITY,
                f64::INFINITY,
                "the release's edge is a number: got NaN at -inf Hz and inf frames",
            ),
        ] {
            assert_eq!(
                panic_message(|| assert_release_domain(1.0_f64, rate, lookahead, 0.0_f64)),
                Some(message.to_owned()),
                "{rate} Hz, {lookahead} frames"
            );
        }
    }

    #[test]
    #[should_panic(
        expected = "the slow stage's rise is derived only within its share of the onset's need: 552 frames at 8000 Hz reach beyond it"
    )]
    fn refuses_a_slow_stage_risen_beyond_its_derived_share() {
        // Its last frame at 8 kHz, 551 (the oracle's tests compute it apart), takes a release.
        assert!(
            released(
                1.0_f64,
                0.999_f64,
                0.01_f64,
                (8000.0_f64, 551.0_f64, 72.0_f64),
                0.0_f64
            ) > 0.0_f64,
            "the last frame of its share"
        );
        let _beyond = released(
            1.0_f64,
            0.999_f64,
            0.01_f64,
            (8000.0_f64, 552.0_f64, 72.0_f64),
            0.0_f64,
        );
    }

    #[test]
    fn refuses_a_held_excess_above_its_largest_and_below_0_each_message_whole() {
        let at = (48_000.0_f64, 84.0_f64, 72.0_f64);
        let edge = 15_797.0_f64 * UNIT;
        let largest = 1e-3_f64 - edge;
        // Above the largest, one ulp above it, and the least below 0, the negative subnormal next
        // to -0.
        let below_zero = f64::from_bits((-0.0_f64).to_bits() + 1);
        assert!(below_zero < 0.0_f64);
        for excess in [1e-3_f64, f64::from_bits(largest.to_bits() + 1), below_zero] {
            assert_eq!(
                panic_message(|| slow_return(1.0_f64, 0.0_f64, 1e-3_f64, at, excess)),
                Some(format!(
                    "the release takes an error above {edge} and a held excess from 0 to {largest}: got 0.001 and {excess}"
                )),
                "the excess {excess}"
            );
        }
        assert_eq!(
            panic_message(|| slow_return(1.0_f64, 0.0_f64, 1e-3_f64, at, largest)),
            None
        );
    }

    /// The whole message `run` panics with, or `None` when it returns: a refusal asserted
    /// whole, never by a prefix every refusal shares.
    fn panic_message<R>(run: impl FnOnce() -> R + core::panic::UnwindSafe) -> Option<String> {
        let payload = std::panic::catch_unwind(run).err()?;
        payload.downcast_ref::<String>().cloned().or_else(|| {
            payload
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
        })
    }

    /// The input of step 128's examples: a 1 kHz sine at `amplitude`, phase π/2, over
    /// `frames` at 48 kHz, through the standard detector at a lookahead of 1.5 ms.
    fn example(amplitude: f64, frames: f64) -> Input {
        Input {
            rate: 48_000.0_f64,
            sample_rate: SampleRate::HZ_48000,
            detector: "standard".to_owned(),
            lookahead: 1.5_f64,
            frequency: 1000.0_f64,
            amplitude,
            phase: core::f64::consts::FRAC_PI_2,
            cables: None,
            frames,
        }
    }

    /// The start `derived` gives: an accepted plan's, exact (its bound 0), or a refusal's for
    /// a case ending before it.
    fn start_of(derived: &Derived) -> Option<f64> {
        match derived {
            Derived::Plan(plan, bounds) => {
                assert_eq!(
                    at(bounds, &["start"]),
                    Some(0.0_f64),
                    "a start held exactly"
                );
                at(plan, &["start"])
            }
            Derived::Refused(_, start) => *start,
        }
    }

    #[test]
    fn plans_step_128_s_examples_at_the_starts_the_oracle_s_tests_hold() {
        // Light review of catch-up run 10, finding L1-2: the oracle's tests hold these starts
        // as derived apart by these plans, which kept no test of them. Over 130,000 frames,
        // 0.89 (a steady need of zero) and 0.8906 (above one) are planned; over 4,000 frames,
        // each and 0.875 are refused as ending before the start they carry.
        for (amplitude, frames, refused, start) in [
            (0.89_f64, 130_000.0_f64, false, 74_202.0_f64),
            (0.8906_f64, 130_000.0_f64, false, 106_898.0_f64),
            (0.89_f64, 4_000.0_f64, true, 90_548.0_f64),
            (0.8906_f64, 4_000.0_f64, true, 106_898.0_f64),
            (0.875_f64, 4_000.0_f64, true, 89_875.0_f64),
        ] {
            let (derived, unsound) = plan(&example(amplitude, frames), 0.0_f64);
            let context = format!("{amplitude} over {frames} frames");
            assert_eq!(
                unsound,
                Vec::<String>::new(),
                "{context}: no decision at its boundary"
            );
            assert_eq!(
                matches!(derived, Derived::Refused("not-measurable", _)),
                refused,
                "{context}: refused as ending before its start"
            );
            assert_eq!(
                start_of(&derived).map(f64::to_bits),
                Some(start.to_bits()),
                "{context}: the start"
            );
        }
    }

    #[test]
    fn carries_no_start_for_a_refusal_that_knows_none() {
        // A full-scale sine at phase 0 ending where it settles, 155 frames (the oracle's case
        // of that name), is refused by the fit, not by its length: it carries no start.
        let input = Input {
            phase: 0.0_f64,
            ..example(1.0_f64, 155.0_f64)
        };
        let (derived, _unsound) = plan(&input, 0.0_f64);
        assert!(matches!(derived, Derived::Refused("not-measurable", None)));
    }

    /// The binary64 `written` as its bits, `0x` and sixteen lowercase hexadecimal digits.
    fn from_bits(written: &str) -> Option<f64> {
        let digits = written.strip_prefix("0x")?;
        (digits.len() == 16
            && digits
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')))
        .then(|| u64::from_str_radix(digits, 16).ok().map(f64::from_bits))
        .flatten()
    }

    #[test]
    fn reads_a_recipe_s_binary64_only_in_its_one_form() {
        assert_eq!(
            from_bits("0x3ff0000000000000").map(f64::to_bits),
            Some(1.0_f64.to_bits())
        );
        for written in [
            "0x3FF0000000000000",
            "0x3ff000000000000",
            "3ff0000000000000",
            "0x3ff00000000000000",
            "0x+ff0000000000000",
        ] {
            assert_eq!(from_bits(written), None, "{written}");
        }
    }

    #[test]
    fn holds_the_values_at_every_rate_to_the_recipe_that_computes_them() {
        let recipe: Value = serde_json::from_str(RECIPE).expect("the recipe reads");
        assert_eq!(
            recipe["prec"].as_u64(),
            Some(60_u64),
            "decimal arithmetic of 60 digits"
        );
        let rows = recipe["rates"].as_array().expect("a list of rows");
        assert_eq!(rows.len(), AT_EVERY_RATE.len(), "a row per rate");
        for (row, (hz, fast, slow, stall, fast_frames, slow_frames)) in
            rows.iter().zip(AT_EVERY_RATE)
        {
            let bits = |key: &str| from_bits(row[key].as_str().expect("bits")).map(f64::to_bits);
            let count = |key: &str| row[key].as_u64().expect("a count");
            assert_eq!(row["rate"].as_u64(), Some(u64::from(hz)), "the rate");
            assert_eq!(
                (bits("fast"), bits("slow")),
                (Some(fast.to_bits()), Some(slow.to_bits())),
                "{hz} Hz: the keeps"
            );
            for (key, value) in [
                ("stall", stall),
                ("fast_frames", fast_frames),
                ("slow_frames", slow_frames),
            ] {
                assert_eq!(count(key).to_string(), value.to_string(), "{hz} Hz: {key}");
            }
            // The comment above states each count at least 0.014 of a frame from an integer:
            // the recipe's distances of the two stages' unrounded frames, in millionths.
            let gaps = row["nearest_integer"].as_array().expect("the distances");
            assert_eq!(gaps.len(), 3, "{hz} Hz: a distance for each count");
            for (gap, stage) in gaps.iter().zip(["fast", "slow"]) {
                let millionths = gap
                    .as_str()
                    .and_then(|text| text.strip_prefix("0."))
                    .and_then(|digits| digits.parse::<u32>().ok())
                    .expect("a distance below 1, in millionths");
                assert!(
                    millionths >= 14_000,
                    "{hz} Hz: the {stage} stage's frames lie {millionths} millionths of a frame from an integer"
                );
            }
        }
    }

    #[test]
    fn refuses_an_infinite_error_with_an_infinite_excess_too() {
        // Light review of catch-up run 10, finding L1-3: an infinite error passed the domain,
        // its targets and room infinite, and the release's frames NaN.
        let at = (48_000.0_f64, 84.0_f64, 72.0_f64);
        let edge = release_edge(at.0, at.2);
        assert_eq!(edge.to_bits(), (15_797.0_f64 * UNIT).to_bits());
        for excess in [0.0_f64, f64::INFINITY] {
            assert_eq!(
                panic_message(|| released(1.0_f64, 0.0_f64, f64::INFINITY, at, excess)),
                Some(format!(
                    "the release takes an error above {edge} and a held excess from 0 to inf: got inf and {excess}"
                ))
            );
        }
    }

    #[test]
    fn refuses_a_steady_need_that_is_not_a_finite_need() {
        // Light review of catch-up run 10, finding L1-3: a NaN steady need made the onset not
        // above it, 0 frames, a start at once with nothing raised.
        let at = (48_000.0_f64, 84.0_f64, 72.0_f64);
        for steady in [f64::NAN, -1e-12_f64, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                panic_message(|| released(1.0_f64, steady, 1e-3_f64, at, 0.0_f64)),
                Some(format!(
                    "the release takes a finite steady need of 0 or more: got {steady}"
                ))
            );
        }
        assert!(released(1.0_f64, 0.0_f64, 1e-3_f64, at, 0.0_f64) > 0.0_f64);
    }

    #[test]
    fn takes_no_release_for_an_onset_not_above_steady_a_nan_one_included() {
        let at = (48_000.0_f64, 84.0_f64, 72.0_f64);
        assert_eq!(
            released(f64::NAN, 0.0_f64, 1e-3_f64, at, 0.0_f64).to_bits(),
            0_u64
        );
        assert_eq!(
            released(0.5_f64, 0.5_f64, 1e-3_f64, at, 0.0_f64).to_bits(),
            0_u64
        );
    }

    /// At each rate of the test matrix, computed apart in decimal arithmetic of 60 digits and
    /// rounded once to the nearest binary64, as the oracle's test of the same name holds them:
    /// the keeps `exp(-1000/(55·rate))` and `exp(-10/rate)`, the stall `2·(rate/10 + 1)` in
    /// units of 2^-53, and the frames the fast and the slow stage take from an onset of 1e-3
    /// over a steady need of 0, an error of 1e-9, 84 frames settled and a lookahead of 72
    /// frames, rounded up (each at least 0.014 of a frame from an integer); the recipe,
    /// `spec/limited-keep-vectors.json`, computes each, held by
    /// [`holds_the_values_at_every_rate_to_the_recipe_that_computes_them`].
    const AT_EVERY_RATE: [(u32, f64, f64, f64, f64, f64); 8] = [
        (
            8000,
            0.997_729_853_416_463,
            0.998_750_780_924_580_9,
            1602.0,
            6079.0,
            9209.0,
        ),
        (
            11_025,
            0.998_352_214_585_298_4,
            0.999_093_381_748_438_3,
            2207.0,
            8378.0,
            12_353.0,
        ),
        (
            16_000,
            0.998_864_281_780_294_2,
            0.999_375_195_271_816_3,
            3202.0,
            12_158.0,
            17_350.0,
        ),
        (
            22_050,
            0.999_175_767_613_135_4,
            0.999_546_588_083_036,
            4412.0,
            16_756.0,
            23_218.0,
        ),
        (
            44_100,
            0.999_587_798_851_674_4,
            0.999_773_268_337_894_7,
            8822.0,
            33_511.0,
            43_424.0,
        ),
        (
            48_000,
            0.999_621_283_852_283_4,
            0.999_791_688_366_548_6,
            9602.0,
            36_474.0,
            46_861.0,
        ),
        (
            96_000,
            0.999_810_623_994_506,
            0.999_895_838_758_492_2,
            19_202.0,
            72_948.0,
            87_120.0,
        ),
        (
            384_000,
            0.999_952_652_636_073_4,
            0.999_973_958_672_414_6,
            76_802.0,
            291_791.0,
            295_616.0,
        ),
    ];

    #[test]
    fn keeps_each_stage_s_share_and_waits_for_the_slow_stage_at_every_rate_of_the_matrix() {
        let rates: Vec<u32> = AT_EVERY_RATE.iter().map(|row| row.0).collect();
        assert_eq!(rates, audio_testkit::matrix::SAMPLE_RATES.to_vec());
        for (hz, fast, slow, stall, fast_frames, slow_frames) in AT_EVERY_RATE {
            let rate = f64::from(hz);
            // Each keep lies in [0.5, 1), where 4·2^-53 is four ulps: the shifts are exact.
            assert_eq!(
                fast_keep(rate).to_bits(),
                (fast + 4.0_f64 * UNIT).to_bits(),
                "{hz} Hz"
            );
            assert_eq!(
                slow_keep(rate).to_bits(),
                (slow - 4.0_f64 * UNIT).to_bits(),
                "{hz} Hz"
            );
            assert_eq!(
                slow_fall_keep(rate).to_bits(),
                (slow + 4.0_f64 * UNIT).to_bits(),
                "{hz} Hz"
            );
            assert_eq!(
                slow_stall(rate).to_bits(),
                (stall * UNIT).to_bits(),
                "{hz} Hz"
            );
            // The slow stage decides at this rate.
            assert!(slow_frames > fast_frames, "{hz} Hz");
            assert_eq!(
                released(
                    1e-3_f64,
                    0.0_f64,
                    1e-9_f64,
                    (rate, 84.0_f64, 72.0_f64),
                    0.0_f64
                )
                .to_bits(),
                slow_frames.to_bits(),
                "{hz} Hz"
            );
        }
    }

    /// Each decision of a plan, on its boundary, within it and beyond it, with values exact in
    /// binary64: the first two reported, whole, the third not. Neither coverage nor mutation
    /// testing measures an integration test, so these controls stand in for them: a decision
    /// that never reports, or compares the other way, fails a row.
    #[test]
    fn reports_each_decision_on_and_within_its_boundary_and_none_beyond() {
        let some = |text: &str| Some(text.to_owned());
        for (bound, reported) in [(0.25_f64, true), (0.5_f64, true), (0.125_f64, false)] {
            let expect = |text: &str| if reported { some(text) } else { None };
            assert_eq!(
                onset_decision(0.75_f64, 0.5_f64, bound, false),
                expect("the onset's need 0.75 against the steady 0.5"),
                "{bound}"
            );
            assert_eq!(
                onset_decision(0.5_f64, 0.75_f64, bound, false),
                expect("the onset's need 0.5 against the steady 0.75"),
                "{bound}"
            );
            assert_eq!(
                ceiling_decision(1.25_f64, 1.0_f64, bound),
                expect("the steady peak 1.25 against the ceiling"),
                "{bound}"
            );
            assert_eq!(
                ceiling_decision(0.75_f64, 1.0_f64, bound),
                expect("the steady peak 0.75 against the ceiling"),
                "{bound}"
            );
            assert_eq!(
                held_zero_decision(-0.25_f64, bound),
                expect("the held need's zero, -0.25 from the ceiling"),
                "{bound}"
            );
            assert_eq!(
                held_zero_decision(0.25_f64, bound),
                expect("the held need's zero, 0.25 from the ceiling"),
                "{bound}"
            );
            assert_eq!(
                slow_excess_decision(0.75_f64, 0.5_f64, bound),
                expect("the slow stage's excess 0.75 against its room 0.5"),
                "{bound}"
            );
            assert_eq!(
                slow_excess_decision(0.5_f64, 0.75_f64, bound),
                expect("the slow stage's excess 0.5 against its room 0.75"),
                "{bound}"
            );
            // A quarter of a frame above a whole one, and below the next.
            assert_eq!(
                slow_frames_decision(2.25_f64, bound),
                expect("the slow stage's frames 2.25, rounded up"),
                "{bound}"
            );
            assert_eq!(
                slow_frames_decision(2.75_f64, bound),
                expect("the slow stage's frames 2.75, rounded up"),
                "{bound}"
            );
            assert_eq!(
                fast_frames_decision(2.25_f64, bound),
                expect("the fast stage's frames 2.25, rounded up"),
                "{bound}"
            );
            assert_eq!(
                fast_frames_decision(2.75_f64, bound),
                expect("the fast stage's frames 2.75, rounded up"),
                "{bound}"
            );
        }
        // Both needs zero on either side: no decision to report, however near.
        assert_eq!(onset_decision(0.75_f64, 0.5_f64, 0.5_f64, true), None);
        assert_eq!(
            margin_decision(true, false, "binary32"),
            some("the margin in binary32")
        );
        assert_eq!(
            margin_decision(false, true, "binary64"),
            some("the margin in binary64")
        );
        assert_eq!(margin_decision(true, true, "binary64"), None);
        assert_eq!(margin_decision(false, false, "binary64"), None);
    }

    /// The steady need's bound: 0 where the steady peak lies below the ceiling by more than both
    /// bounds, the need exactly zero, its bound otherwise, the sum on the boundary included (a
    /// declared extension of finding C30a of the catch-up review of the audio hardening: without
    /// it, the fast stage's frames of a sine whose steady sine needs nothing took the steady need's
    /// bound over a target as small as the error).
    #[test]
    fn takes_a_steady_need_provably_zero_as_exact() {
        assert_eq!(
            steady_need_bound((0.5_f64, 0.125_f64), (1.0_f64, 0.25_f64), 0.375_f64).to_bits(),
            0.0_f64.to_bits()
        );
        // On the boundary: 0.5 + 0.25 + 0.25 reaches the ceiling.
        assert_eq!(
            steady_need_bound((0.5_f64, 0.25_f64), (1.0_f64, 0.25_f64), 0.375_f64).to_bits(),
            0.375_f64.to_bits()
        );
        assert_eq!(
            steady_need_bound((1.5_f64, 0.25_f64), (1.0_f64, 0.25_f64), 0.375_f64).to_bits(),
            0.375_f64.to_bits()
        );
    }

    /// The slow keep's own error raised to the frames settled, at a long window, 330 frames
    /// settled at 48 kHz, the keeps `3u` apart: an excess whose distance to its room lies
    /// beyond the bound the term would give at `2u` and within the bound at `3u`, both written
    /// apart, is reported, and is not without the term, so that the term is in the bound at
    /// `3u`.
    #[test]
    fn bounds_the_slow_excess_by_the_keep_s_error_raised_to_the_frames_settled() {
        let (onset, onset_bound, steady_bound) = (0.2_f64, 1e-15_f64, 1e-15_f64);
        let (smallest, largest_error_bound) = (1e-9_f64, 1e-18_f64);
        let (rate, settled) = (48_000.0_f64, 330.0_f64);
        // The bound's other terms, written apart: the inputs' bounds and 8u of onset + error.
        let without =
            onset_bound + largest_error_bound + 8.0_f64 * UNIT * (onset + smallest) + steady_bound;
        // The term: settled·3u·(k + 3u)^(settled - 1)·(onset + error).
        let term = settled
            * 3.0_f64
            * UNIT
            * libm::pow(slow_keep(rate) + 3.0_f64 * UNIT, settled - 1.0_f64)
            * (onset + smallest);
        assert!(
            term > 4.0_f64 * without,
            "the term weighs: {term} against {without}"
        );
        let room = 0.125_f64;
        // Five sixths of the term: beyond what 2u gives (two thirds), within 3u.
        let above = room + without + term * 5.0_f64 / 6.0_f64;
        let bound = slow_excess_bound(
            (onset, onset_bound),
            steady_bound,
            (smallest, largest_error_bound),
            (rate, settled),
        );
        assert_eq!(
            slow_excess_decision(above, room, bound),
            Some(format!(
                "the slow stage's excess {above} against its room {room}"
            ))
        );
        assert_eq!(slow_excess_decision(above, room, without), None);
    }

    #[test]
    fn derives_every_vector_s_plan_or_refusal_within_its_bounds() {
        let mut failures = Vec::new();
        let mut kinds = Vec::new();
        // The caps' control: every bound but the exact ones, inflated by 2^10, is refused in
        // some vector.
        let mut inflated = Vec::new();
        for (name, input, expected) in vectors() {
            let (derived, unsound) = plan(&input, 0.0_f64);
            if let Derived::Plan(held, bounds) = &derived {
                failures.extend(
                    loose_bounds(held, bounds)
                        .into_iter()
                        .map(|loose| format!("{name}: {loose}")),
                );
                inflated.extend(
                    loose_bounds(held, &scaled(bounds, 1024.0_f64))
                        .into_iter()
                        .filter_map(|loose| loose.split(':').next().map(str::to_owned)),
                );
            }
            if let Derived::Refused(kind, _) = derived {
                kinds.push(kind);
            }
            failures.extend(
                differences(&derived, &expected)
                    .into_iter()
                    .chain(unsound.into_iter().map(|decision| {
                        format!("{decision} lies within the bounds of its boundary")
                    }))
                    .map(|difference| format!("{name}: {difference}")),
            );
        }
        assert_eq!(failures, Vec::<String>::new(), "the plans derived apart");
        inflated.sort_unstable();
        inflated.dedup();
        let mut bounded: Vec<String> = paths()
            .into_iter()
            .filter(|path| !matches!(path[0], "start" | "latency" | "frequency"))
            .map(|path| path.join("."))
            .collect();
        bounded.sort_unstable();
        assert_eq!(inflated, bounded, "every bound inflated by 2^10 refused");
        kinds.sort_unstable();
        kinds.dedup();
        assert_eq!(
            kinds,
            [
                "no-margin",
                "not-between-dc-and-nyquist",
                "not-measurable",
                "period-exceeds-window",
            ],
            "every kind of refusal derived"
        );
    }

    #[test]
    fn tells_a_number_off_beyond_its_bound_and_a_refusal_of_another_kind() {
        let (name, input, expected) = vectors()
            .into_iter()
            .find(|(_, _, plan)| plan.get("refused").is_none())
            .expect("an accepted vector");
        let (derived, unsound) = plan(&input, 0.0_f64);
        assert_eq!(unsound, Vec::<String>::new(), "{name}: sound");
        assert_eq!(
            differences(&derived, &expected),
            Vec::<String>::new(),
            "{name}"
        );
        let Derived::Plan(_, bounds) = &derived else {
            panic!("{name}: a plan derived");
        };
        for path in paths() {
            let bound = at(bounds, &path).expect("a bound");
            let mut moved = expected.clone();
            let slot = path.iter().fold(&mut moved, |value, key| {
                value.get_mut(*key).expect("a field")
            });
            let value = slot.as_f64().expect("a number");
            let beyond = value + 3.0_f64 * bound;
            *slot = serde_json::json!(f64::from_bits(beyond.to_bits() + 1));
            assert_eq!(
                differences(&derived, &moved).len(),
                1,
                "{name}: {} moved beyond its bound {bound:e}",
                path.join(".")
            );
        }
        let mut extra = expected;
        assert_eq!(
            extra
                .as_object_mut()
                .expect("a JSON map")
                .insert("rate".to_owned(), serde_json::json!(1_u32)),
            None,
            "no rate in a plan"
        );
        assert_eq!(differences(&derived, &extra).len(), 1, "{name}: a key more");
        assert_eq!(
            differences(
                &Derived::Refused("no-margin", None),
                &serde_json::json!({ "refused": "not-measurable" })
            ),
            ["refused as no-margin, where the vector holds Some(\"not-measurable\")"],
            "a refusal of another kind"
        );
        assert_eq!(
            differences(&derived, &serde_json::json!({ "refused": "no-margin" })),
            ["a plan, where the vector holds the refusal no-margin"],
            "a plan where a refusal is held"
        );
    }

    #[test]
    fn credits_each_side_s_hypot_the_3_25u_its_code_bounds() {
        // `G` is the root of a sum of two squares on either side, JavaScript's `Math.hypot`
        // (V8's MathHypot) and this file's copy of it (`hypot`), each at most `3.25u`
        // relative for two arguments: `6.5u` of the gain apart. Read as the difference of
        // the gain's bound at two gains a power of two apart, the response's term cancelling.
        for name in ["mastering", "precise", "standard"] {
            let interpolator = interpolator(name);
            let low = bounds_of(&interpolator, 1.0_f64, 1.0_f64, 0.0_f64).gain;
            let high = bounds_of(&interpolator, 1.0_f64, 2.0_f64, 0.0_f64).gain;
            let per_gain = (high - low) / UNIT;
            assert!(
                (per_gain - 6.5_f64).abs() < 1e-6_f64,
                "{name}: the gain's bound grows by {per_gain}u a unit of gain, not 6.5u"
            );
        }
    }

    #[test]
    fn refuses_coefficients_pushed_four_times_their_bound_with_every_detector() {
        // The control that the bounds bite, sized apart from them: every coefficient pushed
        // by four times the oracle's bound of a windowed one, `2·(T + 14)·2^-53` (its doc
        // comment, `kaiser`), toward a larger response, grows the largest gain by about
        // `(2/π)·T` times that, beyond the gain's bound, about `√2·T` times the coefficient's;
        // so the lowest of the range, `c / G` below a sine of full scale, moves beyond its
        // bound. BS.1770's exact table is pushed by the same size.
        let mut bitten = Vec::new();
        for (name, input, expected) in vectors() {
            let limited = expected.get("refused").is_none() && input.amplitude >= 1.0_f64;
            if !limited || bitten.contains(&input.detector) {
                continue;
            }
            let interpolator = interpolator(&input.detector);
            let omega = (TAU * fold(input.frequency, input.rate)) / input.rate;
            // A gain above 1 is a phase's (the interval's ends have 1), which the push moves.
            if under_read(omega, &interpolator).1 <= 1.0_f64 {
                continue;
            }
            let taps = interpolator.taps;
            let push = 4.0_f64 * 2.0_f64 * (taps + 14.0_f64) * UNIT;
            // A windowed detector's coefficients pushed by half their bound stay within
            // every bound; BS.1770's table is exact, its bound holds no coefficient term.
            if !interpolator.exact {
                let (within_half, _) = plan(&input, push / 8.0_f64);
                assert_eq!(
                    differences(&within_half, &expected),
                    Vec::<String>::new(),
                    "{name}: coefficients pushed half their bound stay within every bound"
                );
            }
            let (derived, _) = plan(&input, push);
            let found = differences(&derived, &expected);
            assert!(
                found
                    .iter()
                    .any(|difference| difference.starts_with("within.lowest: ")),
                "{name}: the lowest of coefficients pushed four times their bound is seen, {found:?}"
            );
            bitten.push(input.detector);
        }
        bitten.sort_unstable();
        assert_eq!(
            bitten,
            ["mastering", "precise", "standard"],
            "every detector bitten"
        );
    }
}
