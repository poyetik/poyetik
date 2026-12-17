//! What the unit tests of several modules of the crate share.

/// The test binary counts heap operations, so that the delivery's memory law can hold what the
/// heap keeps.
#[global_allocator]
static ALLOCATOR: alloc_counter::CountingAllocator = alloc_counter::CountingAllocator;

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// Runs each generic test in both precisions, each instantiation a test of its own: every
/// instantiation of the generic code is covered on its own.
macro_rules! in_both_precisions {
    ($($test:ident),* $(,)?) => {
        /// The tests in binary64, the default precision.
        mod binary64 {
            $(
                #[test]
                fn $test() {
                    super::$test::<crate::Binary64>();
                }
            )*
        }
        /// The tests in binary32.
        mod binary32 {
            $(
                #[test]
                fn $test() {
                    super::$test::<crate::Binary32>();
                }
            )*
        }
    };
}

pub(crate) use in_both_precisions;

/// Every rate of the shared test matrix (`conformance/test-matrix.json`'s `sample_rates`), the
/// one reader of them in the crate's unit tests: `passes_the_sample_rate_to_boxes` pins its
/// output to the matrix's literal list.
pub(crate) fn rates() -> Vec<crate::SampleRate> {
    let json: serde_json::Value =
        serde_json::from_str(include_str!("../../../conformance/test-matrix.json"))
            .expect("valid JSON");
    json["sample_rates"]
        .as_array()
        .expect("a list of rates")
        .iter()
        .map(|hz| {
            crate::SampleRate::new(
                u32::try_from(hz.as_u64().expect("a whole number")).expect("a u32"),
            )
            .expect("a supported rate")
        })
        .collect()
}

/// Frames in `milliseconds` at `rate`, rounded to the nearest, at least one: the test's
/// own reference, counting whole frames until the next would pass the exact duration less
/// half a frame; a duration that is not a number, negative or past what a `u32` counts
/// refused before any count. Its twin of the same name, `audio_testkit::frames_of_duration`,
/// which every test outside this crate uses, is a copy (this crate cannot depend on that
/// one): a fix of either is made to both.
pub(crate) fn frames_of_duration(milliseconds: f64, rate: crate::SampleRate) -> usize {
    let exact = milliseconds * f64::from(rate.hz()) / 1_000.0_f64;
    assert!(
        exact >= 0.0_f64 && exact <= f64::from(u32::MAX),
        "a duration of {milliseconds} ms at {} Hz: not a number, negative or past the count",
        rate.hz()
    );
    // Every count whose next half frame is still within the duration: the count itself.
    (0_u32..=u32::MAX)
        .take_while(|count| f64::from(*count) + 0.5_f64 <= exact)
        .count()
        .max(1)
}

/// The longest window the limiter keeps: its largest maximum lookahead
/// (`Setting::MaximumLookahead`'s range) at the highest rate (`SampleRate::MAX`), counted
/// apart, so that a test bounded by it follows a widened range instead of holding a typed
/// figure. [`counts_the_windows_of_the_ranges_as_the_record_gives_them`] pins it.
pub(crate) fn longest_window() -> usize {
    use crate::host::Raw as _;
    let highest = crate::SampleRate::new(crate::SampleRate::MAX).expect("a rate");
    frames_of_duration(crate::Setting::MaximumLookahead.range().1.raw(), highest)
}

/// The shortest window: the smallest lookahead (`Setting::Lookahead`'s range) at the lowest
/// rate (`SampleRate::MIN`), counted apart.
pub(crate) fn shortest_window() -> usize {
    use crate::host::Raw as _;
    let lowest = crate::SampleRate::new(crate::SampleRate::MIN).expect("a rate");
    frames_of_duration(crate::Setting::Lookahead.range().0.raw(), lowest)
}

#[test]
fn counts_the_windows_of_the_ranges_as_the_record_gives_them() {
    // The figures the specification and the limiter's proofs state (5 ms at 384 kHz, 0.5 ms at
    // 8 kHz), written apart: a range widened or narrowed changes them, and this test says so.
    assert_eq!(longest_window(), 1_920, "5 ms at 384 kHz");
    assert_eq!(shortest_window(), 4, "0.5 ms at 8 kHz");
}

/// The larger of two numbers, the first when they compare equal: `f64::max` is banned
/// (`clippy.toml`), since it may return either zero when they are `+0` and `-0`, a sign that
/// would differ between targets.
pub(crate) fn larger(first: f64, second: f64) -> f64 {
    if second > first { second } else { first }
}

#[test]
fn takes_the_larger_number_and_the_first_of_equal_ones() {
    assert_eq!(
        larger(1.0_f64, 2.0_f64).to_bits(),
        2.0_f64.to_bits(),
        "second"
    );
    assert_eq!(
        larger(2.0_f64, 1.0_f64).to_bits(),
        2.0_f64.to_bits(),
        "first"
    );
    assert_eq!(
        larger(0.0_f64, -0.0_f64).to_bits(),
        0.0_f64.to_bits(),
        "+0 first"
    );
    assert_eq!(
        larger(-0.0_f64, 0.0_f64).to_bits(),
        (-0.0_f64).to_bits(),
        "-0 first"
    );
}

/// The margin the limiter adds to every need above the ceiling, at `frames` of maximum
/// lookahead: `64 × frames × 2^-53` (`spec/measurements.md`, "The true-peak limiter"),
/// computed apart.
pub(crate) fn margin_of(frames: usize) -> f64 {
    64.0_f64 * f64::from(u32::try_from(frames).expect("small")) * libm::exp2(-53.0_f64)
}

/// How far the Hann sums of a window of `length` frames may lie from a reference computed
/// apart in binary64, the plain sum's bound and each of the turning sum's parts', computed
/// from their derivation (`spec/measurements.md`, "The true-peak limiter", step 4), with
/// `u = 2^-53`, for sums exact at most `length - 1` frames before, as the limiter keeps them,
/// and `V`, `largest`, the largest value the sums carried since they were exact (the window
/// and the `length - 1` values before it, which slid out of it since but whose roundings the
/// sums still hold):
/// - the plain sum: `L(L - 1)uV` accumulated, `2(L + 1)uV` per slide, `L - 1` slides;
/// - the turning parts: `L(L + 20)uV` accumulated, `(38L + 37)uV` per slide, carried by
///   `(1 + 29u)` per frame, at most `1 + 2^-37` over `L - 1` frames while
///   `29(L - 1) < 2^16` (`(1 + 29u)^(L-1) ≤ e^y ≤ 1 + y + y²` with `y = 29(L - 1)u` below
///   `2^-37`; the precondition held up to the longest window,
///   `carries_the_turning_sums_within_their_factor_up_to_the_longest_window`);
/// - the reference's own error: its plain sum of `L` terms `L(L - 1)uV`, and its turning
///   parts `L(L + 20)uV` (the angle's three roundings, libm within an ulp, a product and a
///   sum of `L` terms per term, as for the accumulated sums).
///
/// All times `1 + 2^-40` for the sums' error bounds of `L` terms written to first order
/// (`γ_{L-1}` against `(L - 1)u`, below `2^-41` of it).
pub(crate) fn hann_sums_bounds(length: usize, largest: f64) -> (f64, f64) {
    let frames = f64::from(u32::try_from(length).expect("small"));
    let unit = libm::exp2(-53.0_f64) * largest * (1.0_f64 + libm::exp2(-40.0_f64));
    let accumulated = frames * (frames - 1.0_f64);
    let slides = 2.0_f64 * (frames - 1.0_f64) * (frames + 1.0_f64);
    let turning = frames * (frames + 20.0_f64);
    let turned = (frames - 1.0_f64) * (38.0_f64 * frames + 37.0_f64);
    (
        (accumulated + slides + accumulated) * unit,
        ((turning + turned) * (1.0_f64 + libm::exp2(-37.0_f64)) + turning) * unit,
    )
}

#[test]
fn carries_the_turning_sums_within_their_factor_up_to_the_longest_window() {
    // The precondition of `hann_sums_bounds`' factor `1 + 2^-37`: `29(L - 1) < 2^16` for the
    // longest window, the largest maximum lookahead at the highest rate, read from the ranges
    // ([`longest_window`]), in integers.
    let longest = longest_window();
    assert!(29 * (longest - 1) < 1_usize << 16_u32, "{longest} frames");
}

#[test]
fn bounds_the_hann_sums_by_their_derivation() {
    // Computed apart at one and four frames: `(0 + 0 + 0)`, `(21 + 0)(1 + 2^-37) + 21`; and
    // `(12 + 30 + 12)`, `(96 + 3 × 189)(1 + 2^-37) + 96`, in units of `2^-53` times the
    // largest value and `1 + 2^-40`; and at 1,920 frames, the longest window, with exact
    // fractions: 14,741,758, and 147,530,843.001046 (to within `2^-50` of it).
    let unit = libm::exp2(-53.0_f64) * 2.0_f64 * (1.0_f64 + libm::exp2(-40.0_f64));
    let grown = 1.0_f64 + libm::exp2(-37.0_f64);
    for (length, plain, turning) in [
        (1, 0.0_f64, 21.0_f64 * grown + 21.0_f64),
        (4, 54.0_f64, 663.0_f64 * grown + 96.0_f64),
    ] {
        assert_eq!(
            hann_sums_bounds(length, 2.0_f64),
            (plain * unit, turning * unit),
            "{length} frames"
        );
    }
    assert_eq!(
        longest_window(),
        1_920,
        "the longest window these figures are for"
    );
    let (plain, turning) = hann_sums_bounds(longest_window(), 2.0_f64);
    for (got, wanted) in [
        (plain, 14_741_758.0_f64),
        (turning, 147_530_843.001_046_33_f64),
    ] {
        assert!(
            (got / unit - wanted).abs() <= libm::exp2(-50.0_f64) * wanted,
            "1,920 frames: {} against {wanted}",
            got / unit
        );
    }
}

/// The control path's rounding bound at a lookahead of `frames`, `(43 frames + 3) × 2^-53`
/// (`spec/measurements.md`, "The true-peak limiter"), computed apart.
pub(crate) fn rounding_of(frames: usize) -> f64 {
    (43.0_f64 * f64::from(u32::try_from(frames).expect("small")) + 3.0_f64) * libm::exp2(-53.0_f64)
}

/// How `detector` reads a constant, per unit of it: the largest of its candidates, the
/// interval's own samples (gain 1) and each phase of its interpolator (the sum of its taps;
/// `spec/measurements.md`, "The true-peak limiter"), computed from its coefficients once it
/// lies within 2^-40 of the value stated apart: 1 + 13/8192 for the standard detector, whose
/// outer phases sum BS.1770's taps to that, and 1 for the windowed ones, whose phases sum to
/// 1 within a few ulps.
pub(crate) fn constant_reading(detector: crate::Detector) -> f64 {
    let computed = detector
        .coefficients()
        .chunks_exact(detector.taps())
        .map(|phase| {
            phase
                .iter()
                .fold(0.0_f64, |sum, tap| sum + crate::host::Raw::raw(*tap))
        })
        .fold(1.0_f64, larger);
    let stated = match detector {
        crate::Detector::Standard => 1.0_f64 + 13.0_f64 / 8_192.0_f64,
        crate::Detector::Precise | crate::Detector::Mastering => 1.0_f64,
    };
    assert!(
        (computed - stated).abs() <= libm::exp2(-40.0_f64),
        "{detector:?} reads a constant {computed} times, {stated} stated"
    );
    computed
}

/// The steady output of a constant `level` above every need held before it, through a
/// limiter of `detector` with `maximum` frames of maximum lookahead under the ceiling of
/// amplitude `ceiling`, once its window and smoothing hold that constant's need alone, and
/// how far the computed output may lie from it.
///
/// The need is `1 - c / (g·level) + E` (`g` the detector's reading of a constant,
/// [`constant_reading`]; `E` the margin, [`margin_of`]), every stage holds it, so the output
/// is `level × (c / (g·level) - E) = c/g - level·E`; computed, within `level·ρ` (the control
/// path's rounding, [`rounding_of`], which a gain near zero carries whole) and `2^-20·c`,
/// above the roundings of the ceiling to binary32, the gain and its product in either
/// precision (each within 2^-24 of it). A gain stuck low after a change, by far less than a
/// decibel, lies outside it.
pub(crate) fn exact_steady(
    ceiling: f64,
    detector: crate::Detector,
    maximum: usize,
    level: f64,
) -> (f64, f64) {
    (
        ceiling / constant_reading(detector) - level * margin_of(maximum),
        level * rounding_of(maximum) + libm::exp2(-20.0_f64) * ceiling,
    )
}

#[test]
fn reads_a_constant_through_each_detector_as_stated() {
    assert_eq!(
        constant_reading(crate::Detector::Standard).to_bits(),
        1.001_586_914_062_5_f64.to_bits(),
        "the largest sum of BS.1770's phases, exactly"
    );
    for detector in [crate::Detector::Precise, crate::Detector::Mastering] {
        assert!(
            (constant_reading(detector) - 1.0_f64).abs() <= libm::exp2(-48.0_f64),
            "{detector:?}"
        );
    }
}

/// A protected limiter at 48 kHz for `channels` channels, with the standard detector, a
/// maximum lookahead and a lookahead of 0.5 ms (24 frames, a latency of 30), a release of
/// 100 ms, an adaptivity of 0.5 and a ceiling of `decibels` dBTP: the one the tests of the
/// plan, the renderer and the output stage limit with.
pub(crate) fn limiter_at<S: crate::Sample>(
    channels: usize,
    decibels: f64,
) -> crate::TruePeakLimiter<S> {
    crate::TruePeakLimiter::new(
        crate::SampleRate::new(48_000).expect("a rate"),
        u16::try_from(channels).expect("few channels"),
        crate::Binary64::new(0.5_f64),
        crate::Detector::Standard,
        crate::LimiterSettings::new(
            crate::Binary64::new(decibels),
            crate::Binary64::new(0.5_f64),
            crate::Binary64::new(100.0_f64),
            crate::Binary64::new(0.5_f64),
        )
        .expect("settings"),
        crate::LimiterMode::Protected,
    )
    .expect("a limiter")
}

/// [`limiter_at`] at the default ceiling, -1 dBTP.
pub(crate) fn limiter<S: crate::Sample>(channels: usize) -> crate::TruePeakLimiter<S> {
    limiter_at(channels, -1.0_f64)
}

/// The place of `refused`'s variant among [`crate::SendError`]'s, a breach by its own
/// ([`breach_place`]), by an exhaustive match, so that a test naming each refusal cannot leave
/// a new one out: it does not compile without a place.
pub(crate) const fn send_error_place(refused: &crate::SendError) -> usize {
    match refused {
        crate::SendError::Breach(breach) => breach_place(breach),
        crate::SendError::NoRoom => 6,
        crate::SendError::Stopped => 7,
    }
}

/// The places a function's exhaustive match gives, in the order its arms are written, read
/// from `source` between the function's `name` and the next line holding only `}`; or why
/// they are not one arm per variant: an arm of several patterns or a wildcard.
pub(crate) fn arm_places(source: &str, name: &str) -> Result<Vec<usize>, String> {
    let start = source
        .find(&format!("const fn {name}("))
        .ok_or_else(|| format!("no `{name}`"))?;
    let body = source.get(start..).unwrap_or_default();
    let end = body
        .find("\n}\n")
        .ok_or_else(|| format!("no end of `{name}`"))?;
    let mut places = Vec::new();
    for line in body.get(..end).unwrap_or_default().lines() {
        let Some((pattern, place)) = line.trim().split_once(" => ") else {
            continue;
        };
        if pattern.contains(" | ") || pattern.starts_with('_') {
            return Err(format!("`{name}`: `{pattern}` is not one variant"));
        }
        if let Some(Ok(place)) = place.strip_suffix(',').map(str::parse::<usize>) {
            places.push(place);
        }
    }
    Ok(places)
}

#[test]
fn reads_each_arm_s_place_and_refuses_an_arm_of_several_variants() {
    const SOURCE: &str = include_str!("lib_tests.rs");
    // Each breach's place is its arm's rank, and a send error's follow them: no two share one.
    assert_eq!(
        arm_places(SOURCE, "breach_place"),
        Ok((0..6).collect::<Vec<usize>>())
    );
    assert_eq!(arm_places(SOURCE, "send_error_place"), Ok(vec![6, 7]));
    // A wildcard or an arm of two variants is refused, never read as one place; two arms of
    // one place are read as written, which the order above refuses.
    assert_eq!(
        arm_places("const fn f(x) {\n    A | B => 0,\n}\n", "f"),
        Err(String::from("`f`: `A | B` is not one variant"))
    );
    assert_eq!(
        arm_places("const fn f(x) {\n    _ => 0,\n}\n", "f"),
        Err(String::from("`f`: `_` is not one variant"))
    );
    assert_eq!(
        arm_places("const fn f(x) {\n    A => 0,\n    B => 0,\n}\n", "f"),
        Ok(vec![0, 0])
    );
    assert_eq!(arm_places("", "f"), Err(String::from("no `f`")));
    assert_eq!(
        arm_places("const fn f(x) {", "f"),
        Err(String::from("no end of `f`"))
    );
}

/// The place of `breach`'s variant among [`crate::Breach`]'s, in the order an outbox checks
/// them, by an exhaustive match.
pub(crate) const fn breach_place(breach: &crate::Breach) -> usize {
    match breach {
        crate::Breach::NotEventOutlet { .. } => 0,
        crate::Breach::PastBlock { .. } => 1,
        crate::Breach::NoCause { .. } => 2,
        crate::Breach::AwayFromCause { .. } => 3,
        crate::Breach::OutOfOrder { .. } => 4,
        crate::Breach::OverDeclared => 5,
    }
}

/// The sample rates of the shared test matrix in hertz, as [`rates`] reads them.
pub(crate) fn matrix_rates() -> Vec<u32> {
    rates().into_iter().map(crate::SampleRate::hz).collect()
}

/// Deterministic draws of 64-bit patterns, without a dependency: `SplitMix64` (Steele, Lea and
/// Flood, 2014), as `spec/measurements.md` defines it. The one copy of this crate's tests (the math
/// layer's, the reduction tests, the limiter's and the plan's event laws draw from it);
/// `audio-core` cannot use the battery's (`audio_battery::splitmix64`), which depends on it.
pub(crate) mod splitmix {
    /// The state of the generator.
    pub(crate) struct Draws(pub(crate) u64);

    impl Draws {
        /// A generator from a fixed seed.
        pub(crate) const fn new() -> Self {
            Self(0x5059_0006)
        }

        /// The next 64 bits.
        pub(crate) const fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut mixed = self.0;
            mixed = (mixed ^ (mixed >> 30_u32)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            mixed = (mixed ^ (mixed >> 27_u32)).wrapping_mul(0x94d0_49bb_1331_11eb);
            mixed ^ (mixed >> 31_u32)
        }
    }
}

#[test]
fn draws_splitmix64_from_its_published_values() {
    // SplitMix64's first outputs from the state 0, computed apart from this code.
    let mut draws = splitmix::Draws(0);
    assert_eq!(
        [draws.next(), draws.next()],
        [0xe220_a839_7b1d_cdaf, 0x6e78_9e6a_a1b9_65f4]
    );
}

/// A text of a module's description, as the format writes it: the one writer of a
/// description's parts, for the tests of its reader and of the module's interface.
pub(crate) fn text(value: &[u8]) -> Vec<u8> {
    let length = u32::try_from(value.len()).expect("a text of a description");
    [length.to_le_bytes().as_slice(), value].concat()
}

/// A port of a module's description: its name, its description text, its kind.
pub(crate) fn port(name: &str, description: &str, kind: u8) -> Vec<u8> {
    [
        text(name.as_bytes()),
        text(description.as_bytes()),
        vec![kind],
    ]
    .concat()
}

/// A list of items of a module's description, as the format writes it.
pub(crate) fn list(items: &[Vec<u8>]) -> Vec<u8> {
    let count = u32::try_from(items.len()).expect("a list of a description");
    [count.to_le_bytes().to_vec(), items.concat()].concat()
}

#[test]
fn tells_changes_apart_by_every_field_a_float_by_its_bits() {
    let param = crate::ParamRef {
        node: crate::NodeId(1),
        instance: 0,
        param: 0,
    };
    let change = crate::Change::at(64, param, 0.0_f64, Some(20));
    assert_eq!(
        change,
        crate::Change::at(64, param, 0.0_f64, Some(20)),
        "the same"
    );
    let other = crate::ParamRef { param: 1, ..param };
    for (changed, what) in [
        (
            crate::Change::at(64, param, -0.0_f64, Some(20)),
            "a zero of the other sign",
        ),
        (
            crate::Change::at(65, param, 0.0_f64, Some(20)),
            "another frame",
        ),
        (
            crate::Change::at(64, other, 0.0_f64, Some(20)),
            "another parameter",
        ),
        (crate::Change::at(64, param, 0.0_f64, None), "another ramp"),
    ] {
        assert_ne!(change, changed, "{what}");
    }
}

/// The equalities of changes, boxes and patches hold in one direction only, a float by its bits
/// (finding C07 of the deep review of catch-up run 10): two patches whose boxes differ by a zero's
/// sign are unequal; a NaN change and a NaN box, each built twice, equal themselves; and two NaNs
/// of different payloads do not. Each assertion fails on IEEE equality.
#[test]
fn compares_patches_and_nans_by_their_bits() {
    let node = |value: f64| crate::Node {
        id: crate::NodeId(1),
        kind: "osc~".into(),
        params: core::iter::once(("frequency".into(), value)).collect(),
    };
    let patch = |value: f64| crate::Patch::new(vec![node(value)], Vec::new()).expect("a patch");
    assert_ne!(
        patch(0.0_f64),
        patch(-0.0_f64),
        "a patch, a zero of the other sign"
    );
    assert_eq!(patch(f64::NAN), patch(f64::NAN), "a NaN patch, built twice");
    assert_eq!(node(f64::NAN), node(f64::NAN), "a NaN box, built twice");
    let other = f64::from_bits(f64::NAN.to_bits() | 1);
    assert!(other.is_nan(), "another NaN payload is a NaN");
    assert_ne!(node(f64::NAN), node(other), "two NaN payloads");
    let param = crate::ParamRef {
        node: crate::NodeId(1),
        instance: 0,
        param: 0,
    };
    let change = |value: f64| crate::Change::at(64, param, value, Some(20));
    assert_eq!(
        change(f64::NAN),
        change(f64::NAN),
        "a NaN change, built twice"
    );
    let other_f64 = f64::from_bits(f64::NAN.to_bits() | 1);
    assert!(other_f64.is_nan(), "another NaN payload is a NaN");
    assert_ne!(change(f64::NAN), change(other_f64), "two NaN payloads");
}

#[test]
fn tells_boxes_apart_by_every_field_a_float_by_its_bits() {
    let node = |id: u32, kind: &str, params: &[(&str, f64)]| crate::Node {
        id: crate::NodeId(id),
        kind: kind.into(),
        params: params
            .iter()
            .map(|&(name, value)| (name.into(), value))
            .collect(),
    };
    let one = node(1, "osc~", &[("frequency", 0.0_f64)]);
    assert_eq!(one, node(1, "osc~", &[("frequency", 0.0_f64)]), "the same");
    for (changed, what) in [
        (
            node(1, "osc~", &[("frequency", -0.0_f64)]),
            "a zero of the other sign",
        ),
        (node(2, "osc~", &[("frequency", 0.0_f64)]), "another id"),
        (
            node(1, "dac~", &[("frequency", 0.0_f64)]),
            "another box type",
        ),
        (node(1, "osc~", &[("phase", 0.0_f64)]), "another parameter"),
        (node(1, "osc~", &[]), "a parameter fewer"),
        (
            node(1, "osc~", &[("frequency", 0.0_f64), ("phase", 0.0_f64)]),
            "a parameter more",
        ),
    ] {
        assert_ne!(one, changed, "{what}");
        assert_ne!(changed, one, "{what}, the other way");
    }
    // Two values binary32 reads alike are two boxes: a box holds its values in binary64.
    // 1 + 2^-40, exact: 2^-40 is 4096 units in the last place of 1.
    let above = 1.000_000_000_000_909_5_f64;
    assert_eq!(above.to_bits() - 1.0_f64.to_bits(), 4096, "1 + 2^-40");
    assert_ne!(
        node(1, "osc~", &[("frequency", 1.0_f64)]),
        node(1, "osc~", &[("frequency", above)]),
        "1 + 2^-40"
    );
}

/// `count`, a frame or a place of a block's events, as the `u32` an event carries: past its
/// range, its largest value, which no test's block or list reaches.
pub(crate) fn narrow(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}
