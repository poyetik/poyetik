//! Tests of the rest figures gate: the true-peak limiter's rest figures, as the specification
//! states them, held to the record's frames.

use super::{LIMITATIONS, MEASUREMENTS, REST_VECTORS, decimals, rest_figures_gate};
use crate::tests::{FAKE_LIMITATIONS, FAKE_MEASUREMENTS, FAKE_REST_RECORD as RECORD, failed};

/// The fragments of `spec/measurements.md` that state the figures, each computed by hand
/// from [`RECORD`]: 297,275/48,000 = 6.1932 s; the switch 340,839/48,000 = 7.1008 s;
/// 43,564/297,275 = 14.655%; at 8 kHz 49,578/8,000 = 6.1973 s and 7,261/49,578 = 14.646%;
/// 308,081/48,000 = 6.4184 s and 32,758/308,081 = 10.633%; 332,685/48,000 = 6.9309 s and
/// 8,154/332,685 = 2.451%; 138,420/48,000 = 2.8838 s, 23,170/8,000 = 2.8963 s,
/// 202,419/48,000 = 4.217 s and 179,434/48,000 = 3.7382 s.
const MEASURED_FRAGMENTS: [&str; 4] = [
    "holds only zeros from 6.19 s on at 48 kHz (6.20 s at 8 kHz) and the switch comes at 7.10 s, 14.7% later (14.6% at 8 kHz)",
    "after one frame 1 dB over, at 48 kHz, from 6.42 s, 10.6% later",
    "after a second 20 dB over, from 6.93 s, 2.5% later",
    "2.88 s after the one frame 0.1 dB over at 48 kHz (2.90 s at 8 kHz), 4.2 s before the switch, and 3.74 s after the second 20 dB over",
];

/// The fragments of `spec/limitations.md` that state the figures, as [`MEASURED_FRAGMENTS`] derives
/// them.
const LIMITED_FRAGMENTS: [&str; 2] = [
    "the switch coming 14.7% later after one frame 0.1 dB over the ceiling at 48 kHz (6.19 s against 7.10 s at the default settings; 14.6%, 6.20 s, at 8 kHz), 2.5% later after a second 20 dB over",
    "(2.88 s after that 0.1 dB over at 48 kHz, 2.90 s at 8 kHz)",
];

/// A text stating `fragments` among other prose, each wrapped over two lines at its first
/// space, so that only a reading across the wrap finds it.
fn text_of(fragments: &[&str]) -> String {
    fragments.iter().fold(String::new(), |mut text, fragment| {
        text.push_str("Some prose, then ");
        text.push_str(&fragment.replacen(' ', "\n  ", 1));
        text.push_str(" and more prose.\n");
        text
    })
}

/// The gate over the texts of [`MEASURED_FRAGMENTS`] and [`LIMITED_FRAGMENTS`] and `record`.
fn gate(record: &str) -> Result<(), crate::Failure> {
    rest_figures_gate(
        &text_of(&MEASURED_FRAGMENTS),
        &text_of(&LIMITED_FRAGMENTS),
        record,
    )
}

#[test]
fn accepts_texts_stating_the_record_s_figures_wrapped_across_their_lines() {
    assert_eq!(gate(RECORD), Ok(()));
    // The wrap is real: the first fragment is split across two lines.
    let first = MEASURED_FRAGMENTS.first().copied().unwrap_or_default();
    assert!(
        !text_of(&MEASURED_FRAGMENTS).contains(first),
        "the fixture wraps"
    );
}

#[test]
fn rounds_in_integers_up_from_above_a_half_and_down_from_below() {
    assert_eq!(decimals(1_249, 1_000, 2), Ok("1.25".to_owned()));
    assert_eq!(
        decimals(1_249, 1_000, 1),
        Ok("1.2".to_owned()),
        "below a half, down"
    );
    assert_eq!(
        decimals(1_251, 1_000, 1),
        Ok("1.3".to_owned()),
        "above a half, up"
    );
    assert_eq!(
        decimals(51, 10_000, 2),
        Ok("0.01".to_owned()),
        "just above, up"
    );
    assert_eq!(
        decimals(49, 10_000, 2),
        Ok("0.00".to_owned()),
        "just below, down"
    );
    assert_eq!(decimals(4, 1_000, 2), Ok("0.00".to_owned()), "down to zero");
    assert_eq!(
        decimals(9_996, 1_000, 2),
        Ok("10.00".to_owned()),
        "up into the next unit"
    );
    assert_eq!(
        decimals(12_500, 10_000, 1),
        Err(format!(
            "{REST_VECTORS}: 12500/10000 lies on a tie at 1 decimals, which the specification \
             cannot round"
        )),
        "a tie"
    );
}

#[test]
fn refuses_a_text_stating_another_figure_in_each_fragment() {
    // In each fragment, one figure the record gives replaced by one it does not, in the text
    // the gate reads, wrapped.
    for (path, fragment, figure, planted) in [
        (MEASUREMENTS, 0, "6.19 s", "6.18 s"),
        (MEASUREMENTS, 0, "14.7%", "14.8%"),
        (MEASUREMENTS, 0, "7.10 s", "7.11 s"),
        (MEASUREMENTS, 1, "6.42 s", "6.43 s"),
        (MEASUREMENTS, 1, "10.6%", "10.7%"),
        (MEASUREMENTS, 2, "2.5%", "2.6%"),
        (MEASUREMENTS, 2, "6.93 s", "6.94 s"),
        (MEASUREMENTS, 3, "4.2 s", "4.3 s"),
        (MEASUREMENTS, 3, "3.74 s", "3.75 s"),
        (LIMITATIONS, 0, "6.20 s", "6.21 s"),
        (LIMITATIONS, 0, "14.6%", "14.5%"),
        (LIMITATIONS, 1, "2.90 s", "2.89 s"),
    ] {
        let (mut measured, mut limited) = (MEASURED_FRAGMENTS.to_vec(), LIMITED_FRAGMENTS.to_vec());
        let list = if path == MEASUREMENTS {
            &mut measured
        } else {
            &mut limited
        };
        let original = list.get(fragment).copied().unwrap_or_default();
        let wrong = original.replacen(figure, planted, 1);
        assert_ne!(wrong, original, "{figure} is in fragment {fragment}");
        if let Some(slot) = list.get_mut(fragment) {
            *slot = &wrong;
        }
        assert_eq!(
            rest_figures_gate(&text_of(&measured), &text_of(&limited), RECORD),
            failed(format!(
                "the rest's figures: {path} does not state \"{original}\", as the record's \
                 frames give it"
            )),
            "{planted} in place of {figure}"
        );
    }
}

#[test]
fn refuses_texts_a_record_of_other_frames_does_not_give() {
    // The graze's rest at 48 kHz 480 frames later: 297,755/48,000 = 6.2031 s, and
    // 43,084/297,755 = 14.470%, in the two fragments that state them.
    let record = RECORD.replacen("297275", "297755", 1);
    let measured = MEASURED_FRAGMENTS
        .first()
        .copied()
        .unwrap_or_default()
        .replace("6.19 s on", "6.20 s on")
        .replace("14.7%", "14.5%");
    let limited = LIMITED_FRAGMENTS
        .first()
        .copied()
        .unwrap_or_default()
        .replace("(6.19 s", "(6.20 s")
        .replace("14.7%", "14.5%");
    assert_eq!(
        gate(&record),
        failed(format!(
            "the rest's figures: 2 problems, listed above\n{MEASUREMENTS} does not state \
             \"{measured}\", as the record's frames give it\n{LIMITATIONS} does not state \
             \"{limited}\", as the record's frames give it"
        ))
    );
}

#[test]
fn refuses_a_record_not_in_its_layout() {
    let refused = failed(format!(
        "the rest's figures: {REST_VECTORS} is not in the layout {MEASUREMENTS} gives it (step \
         6, When)"
    ));
    for (record, what) in [
        ("{".to_owned(), "not JSON"),
        ("[]".to_owned(), "not an object"),
        (
            RECORD.replacen("\"measured\": \"2026-11-19\",", "", 1),
            "no date",
        ),
        (
            RECORD.replacen("\"2026-11-19\"", "20261119", 1),
            "a date that is no string",
        ),
        (
            RECORD.replacen("\"measured\"", "\"extra\": 0, \"measured\"", 1),
            "a key more",
        ),
        (
            "{ \"measured\": \"2026-11-19\", \"bursts\": {} }".to_owned(),
            "bursts that are no list",
        ),
        (
            RECORD.replacen(
                ",\n  { \"rate\": 8000, \"frames\": 8000, \"over_db\": 20.0, \"reduced\": 29906, \"zero\": 55448, \"switch\": 56839 }",
                "",
                1,
            ),
            "a burst fewer",
        ),
        (
            RECORD.replacen(
                "\n ]",
                ",\n  { \"rate\": 8000, \"frames\": 8000, \"over_db\": 20.0, \"reduced\": 29906, \"zero\": 55448, \"switch\": 56839 }\n ]",
                1,
            ),
            "a burst more",
        ),
        (
            RECORD.replacen(
                "{ \"rate\": 48000, \"frames\": 1, \"over_db\": 0.1, \"reduced\": 138420, \"zero\": 297275, \"switch\": 340839 }",
                "[48000, 1, 0.1, 138420, 297275, 340839]",
                1,
            ),
            "a burst that is no object",
        ),
        (
            RECORD.replacen("\"switch\": 340839 }", "\"switch\": 340839, \"more\": 1 }", 1),
            "a key more in a burst",
        ),
        (
            RECORD.replacen(", \"switch\": 340839 }", " }", 1),
            "a key fewer in a burst",
        ),
        (RECORD.replacen("\"rate\": 48000", "\"rate\": 44100", 1), "another rate"),
        (RECORD.replacen("\"frames\": 1,", "\"frames\": 2,", 1), "another burst length"),
        (RECORD.replacen("\"over_db\": 0.1", "\"over_db\": 0.2", 1), "another over"),
        (RECORD.replacen("\"over_db\": 0.1", "\"over_db\": \"0.1\"", 1), "an over that is no number"),
        (RECORD.replacen("138420", "0", 1), "a count of 0"),
        (RECORD.replacen("138420", "4294967296", 1), "a count beyond 32 bits"),
        (RECORD.replacen("138420", "138420.5", 1), "a count that is no integer"),
        (RECORD.replacen("297275", "-1", 1), "a negative count"),
        (RECORD.replacen("340839 },", "\"340839\" },", 1), "a switch that is no number"),
        (
            RECORD
                .replacen("\"over_db\": 0.1, \"reduced\": 138420", "\"over_db\": 1.0, \"reduced\": 138420", 1)
                .replacen("\"over_db\": 1.0, \"reduced\": 149226", "\"over_db\": 0.1, \"reduced\": 149226", 1),
            "two bursts in each other's place",
        ),
    ] {
        assert_ne!(record, RECORD, "{what}: the fixture differs");
        assert_eq!(gate(&record), refused, "{what}");
    }
}

#[test]
fn refuses_a_rate_whose_bursts_give_two_switches() {
    let refused = failed(format!(
        "the rest's figures: {REST_VECTORS}: the bursts of one rate give two switches, which \
         come at the same frame after every burst"
    ));
    for (record, what) in [
        (
            RECORD.replacen(
                "\"zero\": 308081, \"switch\": 340839",
                "\"zero\": 308081, \"switch\": 340840",
                1,
            ),
            "1 dB over at 48 kHz",
        ),
        (
            RECORD.replacen(
                "\"zero\": 332685, \"switch\": 340839",
                "\"zero\": 332685, \"switch\": 340840",
                1,
            ),
            "the sustained over at 48 kHz",
        ),
        (
            RECORD.replacen(
                "\"zero\": 55448, \"switch\": 56839",
                "\"zero\": 55448, \"switch\": 56840",
                1,
            ),
            "the sustained over at 8 kHz",
        ),
    ] {
        assert_ne!(record, RECORD, "{what}: the fixture differs");
        assert_eq!(gate(&record), refused, "{what}");
    }
}

#[test]
fn refuses_a_figure_on_a_tie() {
    // The graze's rest at 48 kHz on a tie at two decimals, of both parities: 297,360 frames,
    // 6.195 s (619.5 hundredths), and 296,880 frames, 6.185 s (618.5 hundredths). Its lead
    // stays off a tie at one decimal: (340,839 - 297,360) · 1000 / 297,360 lies between 146 and
    // 147 tenths of a percent, (340,839 - 296,880) · 1000 / 296,880 between 148 and 149, both
    // more than 0.2 of a tenth from a half.
    for zero in ["297360", "296880"] {
        assert_eq!(
            gate(&RECORD.replacen("297275", zero, 1)),
            failed(format!(
                "the rest's figures: {REST_VECTORS}: {zero}/48000 lies on a tie at 2 decimals, \
                 which the specification cannot round"
            )),
            "{zero} frames"
        );
    }
}

#[test]
fn refuses_a_sustained_over_whose_figures_differ_at_the_two_rates() {
    let refused = failed(format!(
        "the rest's figures: {REST_VECTORS}: the sustained over's figures differ at 48 and 8 kHz, \
         which the specification states once"
    ));
    // At 8 kHz, its rest 80 frames later (6.94 s), its lead lower, and its gain back 80 frames
    // later (3.75 s), each alone.
    for (record, what) in [
        (RECORD.replacen("55448", "55528", 1), "the rest"),
        (RECORD.replacen("29906", "29986", 1), "the gain back"),
    ] {
        assert_ne!(record, RECORD, "{what}: the fixture differs");
        assert_eq!(gate(&record), refused, "{what}");
    }
}

#[test]
fn accepts_the_fake_repository_s_texts_and_record() {
    // The fake repository's step passes on them (each_gate_refuses_through_the_step_that_runs_it).
    assert_eq!(
        rest_figures_gate(FAKE_MEASUREMENTS, FAKE_LIMITATIONS, RECORD),
        Ok(())
    );
}

#[test]
fn declares_neither_text_as_any_crate_s_test_data() {
    // The gate reads the two texts so that no crate's tests do: as any crate's test data, an
    // edit of either would widen that crate's mutation testing (#24 step 303).
    let declaring: Vec<(&str, &str)> = crate::RUST_CRATES
        .iter()
        .flat_map(|krate| {
            krate
                .test_data
                .iter()
                .filter(|path| [MEASUREMENTS, LIMITATIONS].contains(path))
                .map(|path| (krate.name, *path))
        })
        .collect();
    assert_eq!(declaring, Vec::<(&str, &str)>::new());
}
