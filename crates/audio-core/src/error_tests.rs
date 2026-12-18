//! Tests of the engine core's errors and their descriptions.

use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use super::CoreError;
use crate::{Connection, Inlet, NodeId, PortKind};

/// The errors of a delivery, each with its message.
fn errors_of_a_delivery() -> Vec<(CoreError, &'static str)> {
    vec![
        (
            CoreError::CeilingPastLimit(2_097_152),
            "an automatic capacity's ceiling of 2097152 bytes is past its range (at most 2097151)",
        ),
        (
            CoreError::DeferralPastLimit(2_000_000),
            "the longest deferral of 2000000 microseconds is past its range (at most 1000000)",
        ),
        (
            CoreError::EventMemoryRefused(5_000),
            "the target refused memory for the delivery of events (its allocator, or past what it \
             addresses), which reserves 5000 bytes",
        ),
    ]
}

#[test]
fn describes_every_error_of_a_delivery() {
    described(errors_of_a_delivery());
}

#[test]
fn writes_every_range_of_the_crate_in_one_form() {
    // Each error past a range the crate states ends with the range's bound, in the one form
    // its siblings write it, the bound a literal.
    for (error, most) in [
        (CoreError::TooManyNodes(70_000), "(at most 65536)"),
        (CoreError::TooManyConnections(300_000), "(at most 262144)"),
        (CoreError::CeilingPastLimit(2_097_152), "(at most 2097151)"),
        (CoreError::DeferralPastLimit(2_000_000), "(at most 1000000)"),
    ] {
        let message = error.to_string();
        assert!(message.ends_with(most), "{message:?} ends with {most:?}");
    }
}

/// The errors of a patch and its plan, each with its message.
fn errors_of_a_patch() -> Vec<(CoreError, &'static str)> {
    vec![
        (
            CoreError::InvalidSampleRate(5),
            "invalid sample rate: 5 Hz (supported: 8000 to 384000 Hz)",
        ),
        (
            CoreError::DuplicateNode(NodeId(2)),
            "box 2 is declared twice",
        ),
        (
            CoreError::TooManyNodes(70_000),
            "too many boxes: 70000 (at most 65536)",
        ),
        (
            CoreError::TooManyConnections(300_000),
            "too many cables: 300000 (at most 262144)",
        ),
        (
            CoreError::RenderTooLong(9),
            "cannot render 9 frames: too long for memory",
        ),
        (
            CoreError::UnknownObject {
                node: NodeId(3),
                kind: String::from("x~"),
            },
            "box 3: unknown box type \"x~\"",
        ),
        (
            CoreError::InletPastLimit {
                connection: Connection {
                    from: NodeId(1),
                    outlet: 0,
                    to: NodeId(4),
                    inlet: Inlet::Param("gain".into()),
                },
            },
            "the cable from box 1 outlet 0 to box 4 parameter \"gain\" ends on a number past \
             65535, the last of an event inlet",
        ),
        (
            CoreError::UnknownParam {
                node: NodeId(4),
                name: String::from("gain"),
            },
            "box 4: unknown parameter \"gain\"",
        ),
        (
            CoreError::ParamOutOfRange {
                node: NodeId(5),
                name: String::from("gain"),
                value: 1.5_f64.to_bits(),
                minimum: (-0.25_f64).to_bits(),
                maximum: 1.0_f64.to_bits(),
            },
            "box 5: parameter \"gain\": 1.5 is not within [-0.25, 1.0]",
        ),
        (
            // The nearest binary32 to 0.1, which a binary64 bound of 0.1 is below: both said in
            // binary64, where they differ.
            CoreError::ParamOutOfRange {
                node: NodeId(5),
                name: String::from("gain"),
                value: f64::from(0.1_f32).to_bits(),
                minimum: 0.0_f64.to_bits(),
                maximum: 0.1_f64.to_bits(),
            },
            "box 5: parameter \"gain\": 0.10000000149011612 is not within [0.0, 0.1]",
        ),
        (
            CoreError::UnknownNode(NodeId(6)),
            "a cable refers to box 6, which does not exist",
        ),
        (
            CoreError::InvalidOutlet {
                node: NodeId(7),
                outlet: 3,
            },
            "box 7: no outlet 3",
        ),
        (
            CoreError::InvalidInlet {
                node: NodeId(8),
                inlet: 4,
            },
            "box 8: no inlet 4",
        ),
        (
            CoreError::Cycle(vec![NodeId(1), NodeId(9)]),
            "cycle without delay: boxes in it or after it: box 1, box 9",
        ),
    ]
}

#[test]
fn describes_every_error() {
    described(errors_of_a_patch());
}

/// The errors of a cable by its end, each with its message: a cable ends on an inlet by its
/// index or on a parameter by its name, and says which.
fn errors_of_a_cable() -> Vec<(CoreError, &'static str)> {
    vec![
        (
            CoreError::DuplicateConnection(Connection {
                from: NodeId(1),
                outlet: 0,
                to: NodeId(2),
                inlet: Inlet::Port(1),
            }),
            "the cable from box 1 outlet 0 to box 2 inlet 1 is listed twice",
        ),
        (
            CoreError::DuplicateConnection(Connection {
                from: NodeId(1),
                outlet: 0,
                to: NodeId(2),
                inlet: Inlet::Param(Box::from("frequency")),
            }),
            "the cable from box 1 outlet 0 to box 2 parameter \"frequency\" is listed twice",
        ),
        (
            CoreError::KindMismatch {
                connection: Connection {
                    from: NodeId(1),
                    outlet: 0,
                    to: NodeId(6),
                    inlet: Inlet::Param(Box::from("frequency")),
                },
                outlet: PortKind::Signal,
                inlet: PortKind::Event,
            },
            "the cable from box 1 outlet 0 to box 6 parameter \"frequency\" joins an outlet of kind signal to an inlet of kind event",
        ),
        (
            CoreError::KindMismatch {
                connection: Connection {
                    from: NodeId(3),
                    outlet: 2,
                    to: NodeId(4),
                    inlet: Inlet::Port(1),
                },
                outlet: PortKind::Event,
                inlet: PortKind::Signal,
            },
            "the cable from box 3 outlet 2 to box 4 inlet 1 joins an outlet of kind event to an inlet of kind signal",
        ),
    ]
}

#[test]
fn describes_every_error_of_a_cable_by_its_end() {
    described(errors_of_a_cable());
}

/// Asserts that each error reads as its message, and that no message repeats a word.
fn described(cases: Vec<(CoreError, &str)>) {
    for (error, message) in cases {
        assert_eq!(error.to_string(), message, "message of {error:?}");
        assert!(!repeats_a_word(message), "{message} repeats a word");
    }
}

/// Whether a word appears twice in a row within a list item, ignoring numbers
/// between them ("box: box 2", "box 1 box 9"): such messages read badly. Items of
/// a comma-separated list ("box 1, box 9") may repeat their noun.
fn repeats_a_word(message: &str) -> bool {
    message.split(", ").any(|item| {
        let words: Vec<&str> = item
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| {
                !word.is_empty() && !word.chars().all(|character| character.is_ascii_digit())
            })
            .collect();
        words.windows(2).any(|pair| pair[0] == pair[1])
    })
}

#[test]
fn spots_repeated_words() {
    assert!(repeats_a_word("duplicate box: box 2"), "colon between");
    assert!(repeats_a_word("involving box 1 box 9"), "number between");
    assert!(!repeats_a_word("box 1, outlet 2"), "different words");
    assert!(!repeats_a_word("involving box 1, box 9"), "a list");
}

#[test]
fn is_a_standard_error() {
    let error: &dyn core::error::Error = &CoreError::DuplicateNode(NodeId(1));
    assert!(error.source().is_none(), "no underlying cause");
}

/// The errors of hosts and modes, each with its message.
fn errors_of_hosts_and_modes() -> Vec<(CoreError, &'static str)> {
    vec![
        (
            CoreError::TooManyChannels {
                direction: crate::Direction::Inputs,
                count: 513,
            },
            "too many input channels: 513 (at most 512)",
        ),
        (
            CoreError::OfflineOnly {
                node: NodeId(6),
                kind: String::from("analyze~"),
            },
            "box 6: \"analyze~\" runs offline only, not in a live plan",
        ),
        (
            CoreError::Unbuilt {
                node: NodeId(4),
                kind: String::from("osc~"),
                frames: 128,
            },
            "box 4: \"osc~\" is not built for engine blocks of 128 frame(s)",
        ),
        (
            CoreError::StageChannels { plan: 2, stage: 3 },
            "the output stage has 3 channels, the plan has 2",
        ),
        (
            CoreError::PastTheEnd { length: 4_800 },
            "cannot render past the end of a render of 4800 frames",
        ),
        (
            CoreError::UsedStage,
            "the output stage applied a block already: a render starts with a new one",
        ),
    ]
}

#[test]
fn describes_the_errors_of_hosts_and_modes() {
    described(errors_of_hosts_and_modes());
}

/// A refused value said by its bits when it is a NaN, its payload and its sign included,
/// and a bound of -0 by its sign (finding D2-3 of the third deep review of #12 block 3).
#[test]
fn says_a_refused_nan_by_its_bits() {
    assert_eq!(
        CoreError::ParamOutOfRange {
            node: NodeId(5),
            name: String::from("gain"),
            value: 0xFFF8_0000_0000_0001,
            minimum: (-0.0_f64).to_bits(),
            maximum: 0.1_f64.to_bits(),
        }
        .to_string(),
        "box 5: parameter \"gain\": NaN (0xFFF8000000000001) is not within [-0.0, 0.1]"
    );
}

/// The place of `error`'s variant among [`CoreError`]'s, by an exhaustive match: a new variant
/// does not compile without a place.
const fn place(error: &CoreError) -> usize {
    match error {
        CoreError::InvalidSampleRate(_) => 0,
        CoreError::DuplicateNode(_) => 1,
        CoreError::DuplicateConnection(_) => 2,
        CoreError::TooManyNodes(_) => 3,
        CoreError::TooManyConnections(_) => 4,
        CoreError::RenderTooLong(_) => 5,
        CoreError::CeilingPastLimit(_) => 6,
        CoreError::DeferralPastLimit(_) => 7,
        CoreError::EventMemoryRefused(_) => 8,
        CoreError::UnknownObject { .. } => 9,
        CoreError::InletPastLimit { .. } => 10,
        CoreError::UnknownParam { .. } => 11,
        CoreError::KindMismatch { .. } => 12,
        CoreError::ParamOutOfRange { .. } => 13,
        CoreError::UnknownNode(_) => 14,
        CoreError::InvalidOutlet { .. } => 15,
        CoreError::InvalidInlet { .. } => 16,
        CoreError::Cycle(_) => 17,
        CoreError::TooManyChannels { .. } => 18,
        CoreError::OfflineOnly { .. } => 19,
        CoreError::Unbuilt { .. } => 20,
        CoreError::StageChannels { .. } => 21,
        CoreError::UsedStage => 22,
        CoreError::PastTheEnd { .. } => 23,
    }
}

#[test]
fn gives_each_variant_its_own_place_in_the_order_written() {
    // Each place is the arm's rank: no two variants share one, so that a test collecting
    // every place holds every variant (one value each), a new variant unlisted included.
    const SOURCE: &str = include_str!("error_tests.rs");
    let places = crate::tests::arm_places(SOURCE, "place");
    assert_eq!(places, Ok((0..24).collect::<Vec<usize>>()));
}

#[test]
fn describes_every_variant_in_one_of_its_tests() {
    // The tests named "every" together hold each variant of the error, by its place.
    let mut places: Vec<usize> = errors_of_a_delivery()
        .iter()
        .chain(&errors_of_a_patch())
        .chain(&errors_of_a_cable())
        .chain(&errors_of_hosts_and_modes())
        .map(|(error, _)| place(error))
        .collect();
    places.sort_unstable();
    places.dedup();
    assert_eq!(places, (0..24).collect::<Vec<usize>>());
}
