//! The global allocator of this crate's test binary, and the tests of its library's own
//! functions.

use alloc::borrow::Cow;

use audio_core::PortSpec;

use super::CountingAllocator;

/// The inlet of the boxes of the laws' tests, the box laws' and the driven laws'.
pub(crate) const IN: PortSpec = PortSpec {
    name: Cow::Borrowed("in"),
    description: Cow::Borrowed("a signal"),
    kind: audio_core::PortKind::Signal,
};

/// The outlet of the boxes of the laws' tests.
pub(crate) const OUT: PortSpec = PortSpec {
    name: Cow::Borrowed("out"),
    description: Cow::Borrowed("a signal"),
    kind: audio_core::PortKind::Signal,
};

/// The test binary of this crate counts heap operations, like every box test binary must.
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[test]
fn counts_the_frames_of_a_duration_to_the_nearest_and_at_least_one() {
    use audio_core::host::Raw as _;
    let at = |hz| audio_core::SampleRate::new(hz).expect("a rate");
    for (hz, milliseconds, frames) in [
        (48_000, 1.5_f64, 72),
        (48_000, 5.0_f64, 240),
        (48_000, 0.01_f64, 1),
        // Half a frame: the next one.
        (48_000, 1.0_f64 / 96.0_f64, 1),
        (48_000, 1.5_f64 / 48.0_f64, 2),
        (44_100, 5.0_f64, 221),
        (44_100, 1.5_f64, 66),
        // The ends of the windows: the smallest lookahead at the lowest rate and the largest
        // maximum lookahead at the highest, as the ranges give them (held below).
        (8_000, 0.5_f64, 4),
        (384_000, 5.0_f64, 1_920),
        // None: at least one.
        (48_000, 0.0_f64, 1),
    ] {
        assert_eq!(
            super::frames_of_duration(milliseconds, at(hz)),
            frames,
            "{milliseconds} ms at {hz} Hz"
        );
    }
    // The rows of the windows' ends are those of the code's ranges: a range or a rate bound
    // changed fails here, and the rows are to be recomputed.
    let lookahead = audio_core::Setting::Lookahead.range().0.raw();
    let maximum = audio_core::Setting::MaximumLookahead.range().1.raw();
    assert_eq!(
        (audio_core::SampleRate::MIN, lookahead.to_bits()),
        (8_000, 0.5_f64.to_bits()),
        "the shortest window's row"
    );
    assert_eq!(
        (audio_core::SampleRate::MAX, maximum.to_bits()),
        (384_000, 5.0_f64.to_bits()),
        "the longest window's row"
    );
}

#[test]
#[should_panic(expected = "a duration of NaN ms at 48000 Hz")]
fn refuses_a_duration_that_is_not_a_number() {
    let _: usize = super::frames_of_duration(
        f64::NAN,
        audio_core::SampleRate::new(48_000).expect("a rate"),
    );
}

#[test]
#[should_panic(expected = "a duration of -1 ms at 48000 Hz")]
fn refuses_a_negative_duration() {
    let _: usize = super::frames_of_duration(
        -1.0_f64,
        audio_core::SampleRate::new(48_000).expect("a rate"),
    );
}

#[test]
#[should_panic(expected = "a duration of 100000000000 ms at 48000 Hz")]
fn refuses_a_duration_past_the_count() {
    // 4.8·10^12 frames, past the 2^32 - 1 a `u32` counts.
    let _: usize = super::frames_of_duration(
        1e11_f64,
        audio_core::SampleRate::new(48_000).expect("a rate"),
    );
}

#[test]
fn counts_each_detectors_delay_apart() {
    use audio_core::Detector;
    assert_eq!(
        Detector::ALL.map(super::detector_delay),
        [6, 16, 64],
        "standard, precise, mastering"
    );
}

#[test]
fn finds_the_first_difference_of_two_renders() {
    use super::first_difference;
    assert_eq!(first_difference(&[], &[]), None, "both empty");
    assert_eq!(first_difference(&[1, 2, 3], &[1, 2, 3]), None, "equal");
    assert_eq!(
        first_difference(&[7, 2, 3], &[8, 2, 3]),
        Some((0, Some(7), Some(8))),
        "the first"
    );
    assert_eq!(
        first_difference(&[1, 2, 3], &[1, 2, 4]),
        Some((2, Some(3), Some(4))),
        "the last"
    );
    assert_eq!(
        first_difference(&[1, 5, 3], &[1, 6, 4]),
        Some((1, Some(5), Some(6))),
        "the first of two"
    );
    assert_eq!(
        first_difference(&[1, 2], &[1, 2, 9]),
        Some((2, None, Some(9))),
        "a longer second"
    );
    assert_eq!(
        first_difference(&[1, 2, 9], &[1, 2]),
        Some((2, Some(9), None)),
        "a longer first"
    );
}
