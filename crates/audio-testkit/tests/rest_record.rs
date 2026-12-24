//! The rest's record as the specification states it (`spec/measurements.md`, "The true-peak
//! limiter", step 6, *When*, and `spec/limitations.md`): every second and every share it gives
//! is recomputed here from the record's frames, and a text stating another figure is refused.
//!
//! The frames are the record of `audio-core`'s
//! `rests_some_time_after_every_window_and_its_input_given_back`, measured on 2026-11-19 at the
//! default settings and a maximum of 5 ms, in binary64, which asserts them exactly against the
//! limiter; they are retyped here, since a proof of the specification's arithmetic reaches no
//! code of `audio-core` and so lives outside its unit tests (decided 2026-11-17), and a test
//! crate cannot read another crate's test code. The two tables are tied by review.

#![forbid(unsafe_code)]

#[cfg(test)]
/// The record's arithmetic, in a test module, where tests may `expect`.
mod tests {
    /// The specification's two texts, read whole.
    const MEASUREMENTS: &str = include_str!("../../../spec/measurements.md");
    /// See [`MEASUREMENTS`].
    const LIMITATIONS: &str = include_str!("../../../spec/limitations.md");

    /// One burst of the record: its rate in hertz, the frames after it of the last gain below 1
    /// and of the first frame from which every path holds only zeros.
    struct Burst {
        /// The rate, in hertz.
        hz: u64,
        /// The frames after the burst of the last gain below 1.
        reduced: u64,
        /// The frames after the burst of the first frame from which every path is at rest.
        zero: u64,
    }

    /// After one frame 0.1 dB over the ceiling, at 48 kHz.
    const GRAZE_48: Burst = Burst {
        hz: 48_000,
        reduced: 138_420,
        zero: 297_275,
    };
    /// After one frame 1 dB over, at 48 kHz.
    const ONE_DB_48: Burst = Burst {
        hz: 48_000,
        reduced: 149_226,
        zero: 308_081,
    };
    /// After a second 20 dB over, at 48 kHz.
    const SUSTAINED_48: Burst = Burst {
        hz: 48_000,
        reduced: 179_434,
        zero: 332_685,
    };
    /// After one frame 0.1 dB over, at 8 kHz.
    const GRAZE_8: Burst = Burst {
        hz: 8_000,
        reduced: 23_170,
        zero: 49_578,
    };
    /// After a second 20 dB over, at 8 kHz.
    const SUSTAINED_8: Burst = Burst {
        hz: 8_000,
        reduced: 29_906,
        zero: 55_448,
    };

    /// The switch's frames after the last need at `hz`, `K + 1`, as the record's test computes
    /// it: `round(71/c) + 3`, `c = 1 - e^(-1/f)` for the default release of `f = hz/10` frames.
    fn switch(hz: u64) -> u64 {
        let rate = f64::from(u32::try_from(hz).expect("a rate of the record"));
        let share = 1.0_f64 - libm::exp(-1.0_f64 / (rate / 10.0_f64));
        let frames = libm::round(71.0_f64 / share) + 3.0_f64;
        (0_u32..=u32::MAX)
            .find(|each| f64::from(*each) >= frames)
            .map(u64::from)
            .expect("a count")
    }

    /// `numerator / denominator` rounded to `digits` decimals, in integers, as the specification
    /// writes it: no tie occurs in the record (asserted), so the tie rule is never reached.
    fn decimals(numerator: u64, denominator: u64, digits: u32) -> String {
        let scale = 10_u64.checked_pow(digits).expect("a few digits");
        let scaled = numerator.checked_mul(scale).expect("a record's figure");
        let whole = scaled
            .checked_div(denominator)
            .expect("a rate or a count above 0");
        let rest = scaled
            .checked_rem(denominator)
            .expect("a rate or a count above 0");
        let twice = rest.checked_mul(2).expect("below twice the denominator");
        assert_ne!(
            twice, denominator,
            "{numerator}/{denominator} is a tie at {digits} digits"
        );
        let rounded = whole
            .checked_add(u64::from(twice > denominator))
            .expect("a record's figure");
        let width = usize::try_from(digits).expect("a few digits");
        format!(
            "{}.{:0width$}",
            rounded.checked_div(scale).expect("a scale above 0"),
            rounded.checked_rem(scale).expect("a scale above 0")
        )
    }

    /// The seconds `frames` last at `hz`, to two decimals.
    fn seconds(frames: u64, hz: u64) -> String {
        decimals(frames, hz, 2)
    }

    /// The share by which the switch comes later than the first frame at rest, in percent to one
    /// decimal.
    fn lead(burst: &Burst) -> String {
        let lead = switch(burst.hz)
            .checked_sub(burst.zero)
            .and_then(|frames| frames.checked_mul(100))
            .expect("the switch after the rest");
        decimals(lead, burst.zero, 1)
    }

    /// Every fragment the two texts must state, with the text that states it.
    fn fragments() -> Vec<(&'static str, String)> {
        let (graze, graze_8) = (&GRAZE_48, &GRAZE_8);
        // The specification gives the sustained over once, for both rates: they must agree.
        assert_eq!(
            seconds(SUSTAINED_48.zero, 48_000),
            seconds(SUSTAINED_8.zero, 8_000),
            "the sustained over's rest at both rates"
        );
        assert_eq!(
            lead(&SUSTAINED_48),
            lead(&SUSTAINED_8),
            "the sustained over's lead at both rates"
        );
        assert_eq!(
            seconds(SUSTAINED_48.reduced, 48_000),
            seconds(SUSTAINED_8.reduced, 8_000),
            "the sustained over's return at both rates"
        );
        let switch_48 = switch(48_000);
        vec![
            (
                "measurements",
                format!(
                    "holds only zeros from {} s on at 48 kHz ({} s at 8 kHz) and the switch comes at {} s, {}% later ({}% at 8 kHz)",
                    seconds(graze.zero, 48_000),
                    seconds(graze_8.zero, 8_000),
                    seconds(switch_48, 48_000),
                    lead(graze),
                    lead(graze_8)
                ),
            ),
            (
                "measurements",
                format!(
                    "after one frame 1 dB over, at 48 kHz, from {} s, {}% later",
                    seconds(ONE_DB_48.zero, 48_000),
                    lead(&ONE_DB_48)
                ),
            ),
            (
                "measurements",
                format!(
                    "after a second 20 dB over, from {} s, {}% later",
                    seconds(SUSTAINED_48.zero, 48_000),
                    lead(&SUSTAINED_48)
                ),
            ),
            (
                "measurements",
                format!(
                    "{} s after the one frame 0.1 dB over at 48 kHz ({} s at 8 kHz), {} s before the switch, and {} s after the second 20 dB over",
                    seconds(graze.reduced, 48_000),
                    seconds(graze_8.reduced, 8_000),
                    decimals(
                        switch_48
                            .checked_sub(graze.reduced)
                            .expect("the switch after the gain's return"),
                        48_000,
                        1
                    ),
                    seconds(SUSTAINED_48.reduced, 48_000)
                ),
            ),
            (
                "limitations",
                format!(
                    "the switch coming {}% later after one frame 0.1 dB over the ceiling at 48 kHz ({} s against {} s at the default settings; {}%, {} s, at 8 kHz), {}% later after a second 20 dB over",
                    lead(graze),
                    seconds(graze.zero, 48_000),
                    seconds(switch_48, 48_000),
                    lead(graze_8),
                    seconds(graze_8.zero, 8_000),
                    lead(&SUSTAINED_48)
                ),
            ),
            (
                "limitations",
                format!(
                    "({} s after that 0.1 dB over at 48 kHz, {} s at 8 kHz)",
                    seconds(graze.reduced, 48_000),
                    seconds(graze_8.reduced, 8_000)
                ),
            ),
        ]
    }

    /// The text with every run of white space made one space, so that a rewrap changes nothing.
    fn joined(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The fragments the two texts do not state, as `(text, fragment)`.
    fn unstated(measurements: &str, limitations: &str) -> Vec<(&'static str, String)> {
        let (measurements, limitations) = (joined(measurements), joined(limitations));
        fragments()
            .into_iter()
            .filter(|(text, fragment)| {
                let source = if *text == "measurements" {
                    &measurements
                } else {
                    &limitations
                };
                !source.contains(fragment.as_str())
            })
            .collect()
    }

    #[test]
    fn derives_the_record_s_figures_apart_from_its_frames() {
        // Each figure computed by hand from the frames: 297,275/48,000 = 6.1932 s; the switch
        // 340,839 frames, 7.1008 s; (340,839 - 297,275)/297,275 = 14.655%; at 8 kHz 56,839
        // frames, 49,578/8,000 = 6.1973 s, 7,261/49,578 = 14.646%; 138,420/48,000 = 2.8838 s,
        // 23,170/8,000 = 2.8963 s; (340,839 - 138,420)/48,000 = 4.217 s.
        assert_eq!(
            (switch(48_000), switch(8_000)),
            (340_839, 56_839),
            "the switch at both rates"
        );
        assert_eq!(
            seconds(GRAZE_48.zero, 48_000),
            "6.19",
            "the graze's rest at 48 kHz"
        );
        assert_eq!(
            seconds(switch(48_000), 48_000),
            "7.10",
            "the switch at 48 kHz"
        );
        assert_eq!(
            (lead(&GRAZE_48), lead(&GRAZE_8)),
            ("14.7".to_owned(), "14.6".to_owned()),
            "the graze's leads"
        );
        assert_eq!(
            seconds(GRAZE_8.zero, 8_000),
            "6.20",
            "the graze's rest at 8 kHz"
        );
        assert_eq!(
            (seconds(ONE_DB_48.zero, 48_000), lead(&ONE_DB_48)),
            ("6.42".to_owned(), "10.6".to_owned()),
            "1 dB over"
        );
        assert_eq!(
            (seconds(SUSTAINED_48.zero, 48_000), lead(&SUSTAINED_48)),
            ("6.93".to_owned(), "2.5".to_owned()),
            "20 dB over"
        );
        assert_eq!(
            (
                seconds(GRAZE_48.reduced, 48_000),
                seconds(GRAZE_8.reduced, 8_000)
            ),
            ("2.88".to_owned(), "2.90".to_owned()),
            "the graze's return"
        );
        assert_eq!(
            seconds(SUSTAINED_48.reduced, 48_000),
            "3.74",
            "the sustained over's return"
        );
        assert_eq!(
            decimals(
                switch(48_000).checked_sub(GRAZE_48.reduced).expect("after"),
                48_000,
                1
            ),
            "4.2",
            "the gain's lead on the switch"
        );
    }

    #[test]
    fn rounds_in_integers_up_from_above_a_half_and_down_from_below() {
        assert_eq!(decimals(1_249, 1_000, 2), "1.25", "two digits");
        assert_eq!(decimals(1_249, 1_000, 1), "1.2", "below a half, down");
        assert_eq!(decimals(1_251, 1_000, 1), "1.3", "above a half, up");
        assert_eq!(decimals(51, 10_000, 2), "0.01", "just above a half, up");
        assert_eq!(
            decimals(49, 10_000, 2),
            "0.00",
            "just below a half, down to zero"
        );
        assert_eq!(decimals(4, 1_000, 2), "0.00", "down to zero");
    }

    #[test]
    #[should_panic(expected = "12500/10000 is a tie at 1 digits")]
    fn refuses_to_round_a_tie() {
        let _tie = decimals(12_500, 10_000, 1);
    }

    #[test]
    fn states_the_rest_s_figures_as_the_record_gives_them() {
        assert_eq!(
            unstated(MEASUREMENTS, LIMITATIONS),
            Vec::new(),
            "every figure stated as the record gives it"
        );
    }

    #[test]
    fn refuses_a_text_stating_another_figure_in_each_fragment() {
        // In each fragment of each text, one figure the record gives replaced by one it does not.
        for (fragment, figure, planted) in [
            (0, "6.19 s", "6.18 s"),
            (0, "14.7%", "14.8%"),
            (1, "6.42 s", "6.43 s"),
            (2, "2.5%", "2.6%"),
            (3, "4.2 s", "4.3 s"),
            (4, "7.10 s", "7.11 s"),
            (5, "2.90 s", "2.89 s"),
        ] {
            let (text, original) = fragments().swap_remove(fragment);
            let wrong_fragment = original.replacen(figure, planted, 1);
            assert_ne!(
                wrong_fragment, original,
                "{figure} is in fragment {fragment}"
            );
            let (measurements, limitations) = if text == "measurements" {
                (
                    MEASUREMENTS.replacen(&original, &wrong_fragment, 1),
                    LIMITATIONS.to_owned(),
                )
            } else {
                (
                    MEASUREMENTS.to_owned(),
                    LIMITATIONS.replacen(&original, &wrong_fragment, 1),
                )
            };
            assert_eq!(
                unstated(&measurements, &limitations),
                vec![(text, original)],
                "{planted} in place of {figure}"
            );
        }
    }
}
