//! Tests of patch reading.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use audio_core::host::{Fault, TextKind, needs_escape, text_fault};
use audio_core::{Connection, CoreError, Inlet, Node, NodeId, Patch};

use super::{
    DRAFT, DRAFT_FORMAT, FORMAT, MAX_MESSAGE_CHARS, MAX_PATCH_BYTES, PatchError, PortIndex, Read,
    parse_patch, read_patch, safe_message,
};

const EXAMPLE: &str = r#"{
  "format": 1,
  "nodes": [
    { "id": 1, "box": "osc~", "params": { "frequency": 440 } },
    { "id": 2, "box": "dac~" }
  ],
  "connections": [
    { "from": [1, 0], "to": [2, 0] },
    { "from": [1, 0], "to": [2, 1] }
  ]
}"#;

fn invalid(json: &str) -> String {
    match parse_patch(json) {
        Err(PatchError::Invalid(reason)) => reason,
        other => panic!("expected an invalid patch, got {other:?}"),
    }
}

fn connection(from: u32, outlet: usize, to: u32, inlet: u16) -> Connection {
    Connection {
        from: NodeId(from),
        outlet,
        to: NodeId(to),
        inlet: Inlet::Port(inlet),
    }
}

/// The patch [`EXAMPLE`] holds, built apart from the reader.
fn example_patch() -> Result<Patch, PatchError> {
    let mut params = BTreeMap::new();
    let _: Option<f64> = params.insert(String::from("frequency"), 440.0_f64);
    Patch::new(
        vec![
            Node {
                id: NodeId(1),
                kind: String::from("osc~"),
                params,
            },
            Node {
                id: NodeId(2),
                kind: String::from("dac~"),
                params: BTreeMap::new(),
            },
        ],
        vec![connection(1, 0, 2, 0), connection(1, 0, 2, 1)],
    )
    .map_err(PatchError::Patch)
}

#[test]
fn reads_the_specification_example() {
    assert_eq!(
        parse_patch(EXAMPLE),
        example_patch(),
        "the example of spec/patch-format.md"
    );
}

#[test]
fn reads_an_empty_patch_and_the_largest_id() {
    assert_eq!(
        parse_patch(r#"{"format": 1, "nodes": [], "connections": []}"#),
        Ok(Patch::default()),
        "empty"
    );
    let patch =
        parse_patch(r#"{"format":1,"nodes":[{"id":4294967295,"box":"x"}],"connections":[]}"#);
    assert_eq!(
        patch.map(|parsed| parsed.nodes().map(|node| node.id).collect::<Vec<_>>()),
        Ok(vec![NodeId(u32::MAX)]),
        "u32::MAX"
    );
}

#[test]
fn reads_port_indices_from_0_to_65535_only() {
    let with_ports = |outlet: &str, inlet: &str| {
        format!(
            r#"{{"format":1,"nodes":[],"connections":[{{"from":[1,{outlet}],"to":[2,{inlet}]}}]}}"#
        )
    };
    assert_eq!(
        parse_patch(&with_ports("65535", "0"))
            .map(|patch| patch.connections().cloned().collect::<Vec<_>>()),
        Ok(vec![connection(1, 65_535, 2, 0)]),
        "the largest outlet"
    );
    assert_eq!(
        parse_patch(&with_ports("0", "65535"))
            .map(|patch| patch.connections().cloned().collect::<Vec<_>>()),
        Ok(vec![connection(1, 0, 2, 65_535)]),
        "the largest inlet"
    );
    // The same refusal on every target, whatever the width of its pointers.
    assert_eq!(
        invalid(&with_ports("65536", "0")),
        "invalid value: integer `65536`, expected u16 at line 1 column 54",
        "outlet 65536"
    );
    assert_eq!(
        invalid(&with_ports("0", "65536")),
        "invalid value: integer `65536`, expected u16 at line 1 column 65",
        "inlet 65536"
    );
    assert_eq!(
        invalid(&with_ports("4294967296", "0")),
        "invalid value: integer `4294967296`, expected u16 at line 1 column 59",
        "beyond 32 bits"
    );
}

#[test]
fn refuses_repeated_nodes_cables_and_parameters() {
    assert_eq!(
        parse_patch(
            r#"{"format":1,"nodes":[{"id":1,"box":"x"},{"id":1,"box":"y"}],"connections":[]}"#
        ),
        Err(PatchError::Patch(CoreError::DuplicateNode(NodeId(1)))),
        "node"
    );
    assert_eq!(
        parse_patch(
            r#"{"format":1,"nodes":[],"connections":[{"from":[1,0],"to":[2,0]},{"from":[1,0],"to":[2,0]}]}"#
        ),
        Err(PatchError::Patch(CoreError::DuplicateConnection(
            connection(1, 0, 2, 0)
        ))),
        "cable"
    );
    let reason = invalid(
        r#"{"format":1,"nodes":[{"id":1,"box":"x","params":{"a":1,"a":2}}],"connections":[]}"#,
    );
    assert!(reason.contains("parameter `a` is given twice"), "{reason}");
    let mistyped =
        invalid(r#"{"format":1,"nodes":[{"id":1,"box":"x","params":[1]}],"connections":[]}"#);
    assert!(
        mistyped.contains("an object of parameter values"),
        "{mistyped}"
    );
}

#[test]
fn refuses_documents_beyond_the_size_limit() {
    let padding = |bytes: usize| {
        let base = r#"{"format":1,"nodes":[],"connections":[]}"#;
        format!("{base}{}", " ".repeat(bytes - base.len()))
    };
    assert_eq!(
        parse_patch(&padding(MAX_PATCH_BYTES)),
        Ok(Patch::default()),
        "exactly at the limit"
    );
    assert_eq!(
        parse_patch(&padding(MAX_PATCH_BYTES + 1)),
        Err(PatchError::TooLarge(MAX_PATCH_BYTES + 1)),
        "one byte more"
    );
}

#[test]
fn a_module_describes_its_box_type_in_at_most_a_patch_s_size() {
    assert_eq!(
        usize::try_from(audio_core::host::DESCRIPTION_BYTES_MAX),
        Ok(MAX_PATCH_BYTES),
        "one limit, stated in two crates"
    );
}

/// A box type's description refuses in its texts exactly the characters a message escapes
/// (`spec/box-contract.md`, section 4): every code point, a description text refusing none
/// beside those of the one predicate [`safe_message`] escapes by, which its tests hold to
/// `spec/safe-message-vectors.json`.
#[test]
fn a_module_describes_its_box_type_without_a_character_a_message_escapes() {
    let differ: Vec<char> = (0..=0x0010_ffff_u32)
        .filter_map(char::from_u32)
        .filter(|&character| {
            let mut bytes = [0; 4];
            let text = character.encode_utf8(&mut bytes);
            let fault = text_fault(text, TextKind::DescriptionText);
            needs_escape(character) != (fault == Some(Fault::Character(character)))
        })
        .collect();
    assert_eq!(differ, Vec::<char>::new(), "characters treated otherwise");
}

#[test]
fn a_module_lists_at_most_the_ports_a_cable_can_name() {
    assert_eq!(
        audio_core::host::PORTS_MAX,
        u32::from(PortIndex::MAX) + 1,
        "port indices 0 to 65535"
    );
}

#[test]
fn refuses_more_nodes_than_a_patch_holds() {
    let nodes: Vec<String> = (0..=Patch::MAX_NODES)
        .map(|id| format!(r#"{{"id":{id},"box":"x"}}"#))
        .collect();
    let json = format!(
        r#"{{"format":1,"nodes":[{}],"connections":[]}}"#,
        nodes.join(",")
    );
    assert_eq!(
        parse_patch(&json),
        Err(PatchError::Patch(CoreError::TooManyNodes(
            Patch::MAX_NODES + 1
        ))),
        "one box more than the limit"
    );
}

#[test]
fn parses_numbers_with_correct_rounding() {
    // Each number is rounded once, from its exact decimal value to the nearest binary32
    // (spec/patch-format.md). Reading it as binary64 first, then rounding again, gives
    // another value for the first two below, one ulp off: they sit just above a binary32
    // midpoint, closer than binary64 can tell. These checks fail without serde_json's
    // `float_roundtrip` feature, which xtask's `features_gate` requires audio-patch's own
    // manifest to request, since another crate unifying it in would pass them.
    let values = [
        // 1 + 2^-24 + 10^-29: just above the midpoint between 1 and the next binary32.
        ("1.00000005960464477539062500001", 0x3F80_0001_u32),
        // 440 + 2^-16 + 2^-70, exactly: just above the midpoint after 440.
        (
            "440.0000152587890625000008470329472543003390683225006796419620513916015625",
            0x43DC_0001,
        ),
        // 1 + 2^-24, exactly the midpoint: ties to even, down to 1.
        ("1.000000059604644775390625", 0x3F80_0000),
        ("0.1", 0.1_f32.to_bits()),
        ("3.4028235e38", f32::MAX.to_bits()),
        ("-0.0", (-0.0_f32).to_bits()),
        ("-0", (-0.0_f32).to_bits()),
        // The smallest subnormal, and a value that rounds to it.
        ("1e-45", 0x0000_0001),
        ("1.401298464324817e-45", 0x0000_0001),
    ];
    for (text, bits) in values {
        let patch = parse_patch(&format!(
            r#"{{"format":1,"nodes":[{{"id":1,"box":"x","params":{{"a":{text}}}}}],"connections":[]}}"#
        ))
        .expect("valid patch");
        let params = &patch.nodes().next().expect("one box").params;
        assert_eq!(
            params["a"].to_bits(),
            f64::from(f32::from_bits(bits)).to_bits(),
            "{text} rounds to {bits:#010x}"
        );
    }
}

#[test]
fn rounds_an_integer_below_minus_two_to_the_63_through_binary64() {
    // -(2^63 + 2^39 + 1): the nearest binary32 is -(2^63 + 2^40), just past the midpoint.
    // Written as an integer below -2^63 and above -2^64, serde_json reads it as binary64
    // first, onto the midpoint, which then rounds to even: the one exception
    // spec/patch-format.md states. Written with a fraction, or positive, it is rounded once.
    // One past the range, -(2^64 + 2^40 + 1) is read straight to binary32: rounded once, to
    // -(2^64 + 2^41), where binary64 first would give -2^64 (0xdf80_0000).
    for (text, bits) in [
        ("-9223372586610589697", 0xdf00_0000_u32),
        ("-9223372586610589697.0", 0xdf00_0001),
        ("9223372586610589697", 0x5f00_0001),
        ("-18446745173221179393", 0xdf80_0001),
    ] {
        let patch = parse_patch(&format!(
            r#"{{"format":1,"nodes":[{{"id":1,"box":"x","params":{{"a":{text}}}}}],"connections":[]}}"#
        ))
        .expect("valid patch");
        let params = &patch.nodes().next().expect("one box").params;
        assert_eq!(
            params["a"].to_bits(),
            f64::from(f32::from_bits(bits)).to_bits(),
            "{text} reads as {bits:#010x}"
        );
    }
}

#[test]
fn rejects_other_format_versions() {
    for version in [0_u32, 3, 99] {
        let json = format!(r#"{{"format": {version}, "nodes": [], "connections": []}}"#);
        for read in [Read::Released, Read::Drafts] {
            assert_eq!(
                read_patch(&json, read),
                Err(PatchError::UnsupportedFormat(version)),
                "{version} {read:?}"
            );
        }
    }
    assert_eq!(FORMAT, 1, "version 1");
    assert_eq!((DRAFT_FORMAT, DRAFT), (2, 2), "version 2, draft 2");
}

#[test]
fn reads_the_format_version_before_the_rest_of_the_document() {
    // A document of another version, whose fields this version does not know or reads
    // otherwise, is refused for its version, never for a field: the version is what the
    // reader must be told first. The version is read wherever it stands, and a document
    // that is not JSON, or whose version is missing or mistyped, keeps its own error.
    for (json, version) in [
        (r#"{"format": 4, "boxes": [], "cables": []}"#, 4),
        (r#"{"nodes": [{"id": "a"}], "format": 3}"#, 3),
        (
            r#"{"format": 0, "nodes": [], "connections": [], "more": 1}"#,
            0,
        ),
    ] {
        assert_eq!(
            parse_patch(json),
            Err(PatchError::UnsupportedFormat(version)),
            "{json}"
        );
    }
    for (json, error) in [
        (
            r#"{"format": 1, "boxes": []}"#,
            "unknown field `boxes`, expected one of `format`, `nodes`, `connections` at line 1 column 21",
        ),
        (
            r#"{"nodes": [], "connections": [], "more": 1}"#,
            "unknown field `more`, expected one of `format`, `nodes`, `connections` at line 1 column 39",
        ),
        (
            r#"{"format": "2", "nodes": [], "connections": []}"#,
            "invalid type: string \"2\", expected u32 at line 1 column 14",
        ),
        (
            r#"{"format": 2, "#,
            "EOF while parsing a value at line 1 column 14",
        ),
    ] {
        assert_eq!(
            parse_patch(json),
            Err(PatchError::Invalid((*error).into())),
            "{json}"
        );
    }
}

/// The specification's example as draft 2 of version 2.
const DRAFT_EXAMPLE: &str = r#"{
  "format": 2,
  "draft": 2,
  "nodes": [
    { "id": 1, "box": "osc~", "params": { "frequency": 440 } },
    { "id": 2, "box": "dac~" }
  ],
  "connections": [
    { "from": [1, 0], "to": [2, 0] },
    { "from": [1, 0], "to": [2, 1] }
  ]
}"#;

#[test]
fn reads_a_draft_only_when_opened_for_drafts() {
    // What every command a user runs reads (`parse_patch`) refuses a draft, wherever its
    // format stands and whatever it holds; a read opened for drafts reads it as the same
    // patch as version 1's example.
    for json in [
        DRAFT_EXAMPLE,
        r#"{"draft": 1, "format": 2, "boxes": []}"#,
        r#"{"format": 2, "nodes": [], "connections": []}"#,
    ] {
        assert_eq!(parse_patch(json), Err(PatchError::Draft), "{json}");
        assert_eq!(
            read_patch(json, Read::Released),
            Err(PatchError::Draft),
            "{json}"
        );
    }
    assert_eq!(
        read_patch(DRAFT_EXAMPLE, Read::Drafts),
        parse_patch(EXAMPLE)
    );
    // The patch itself (finding C29 of the deep review of the event delivery): both readers
    // could otherwise agree on an error.
    assert_eq!(
        parse_patch(EXAMPLE),
        example_patch(),
        "the example is its patch"
    );
    // Opened for drafts, the released format reads as it does otherwise.
    assert_eq!(read_patch(EXAMPLE, Read::Drafts), parse_patch(EXAMPLE));
}

#[test]
fn refuses_a_draft_other_than_its_own_by_its_number() {
    // Another draft is refused for its number, whatever else it holds (a field this draft
    // does not know included), and a draft without its number is invalid; a released
    // document naming a draft is refused for the unknown field.
    for (json, draft) in [
        (
            r#"{"format": 2, "draft": 1, "nodes": [], "connections": []}"#,
            1,
        ),
        (
            r#"{"format": 2, "draft": 0, "nodes": [], "connections": []}"#,
            0,
        ),
        (r#"{"cables": [], "draft": 9, "format": 2}"#, 9),
    ] {
        assert_eq!(
            read_patch(json, Read::Drafts),
            Err(PatchError::OtherDraft(draft)),
            "{json}"
        );
    }
    for (json, error) in [
        (
            r#"{"format": 2, "nodes": [], "connections": []}"#,
            "missing field `draft` at line 1 column 45",
        ),
        (
            r#"{"format": 2, "draft": 2, "nodes": [], "connections": [], "more": 1}"#,
            "unknown field `more`, expected one of `format`, `draft`, `nodes`, `connections` at line 1 column 64",
        ),
        (
            r#"{"format": 2, "draft": "1", "nodes": [], "connections": []}"#,
            "invalid type: string \"1\", expected u32 at line 1 column 26",
        ),
    ] {
        assert_eq!(
            read_patch(json, Read::Drafts),
            Err(PatchError::Invalid(String::from(error))),
            "{json}"
        );
    }
    assert_eq!(
        invalid(r#"{"format": 1, "draft": 1, "nodes": [], "connections": []}"#),
        "unknown field `draft`, expected one of `format`, `nodes`, `connections` at line 1 column 21"
    );
}

/// A draft of two `osc~` boxes, box 1 feeding box 2 by one cable ending at `to`.
fn cable_ending_at(to: &str) -> String {
    format!(
        r#"{{"format":2,"draft":2,"nodes":[{{"id":1,"box":"osc~"}},{{"id":2,"box":"osc~"}}],"connections":[{{"from":[1,0],"to":[2,{to}]}}]}}"#
    )
}

#[test]
fn reads_a_draft_s_cable_ending_on_a_parameter_by_its_name() {
    // A cable of draft 2 ends on an inlet by its index or on a parameter by its name, any
    // string: the plan, which knows the box type, refuses a name it lacks.
    for (to, inlet) in [
        ("0", Inlet::Port(0)),
        ("65535", Inlet::Port(65_535)),
        (r#""frequency""#, Inlet::Param(Box::from("frequency"))),
        (r#""""#, Inlet::Param(Box::from(""))),
        (r#""fréquence""#, Inlet::Param(Box::from("fr\u{e9}quence"))),
    ] {
        assert_eq!(
            read_patch(&cable_ending_at(to), Read::Drafts).map(|patch| patch
                .connections()
                .map(|cable| cable.inlet.clone())
                .collect::<Vec<_>>()),
            Ok(vec![inlet]),
            "{to}"
        );
    }
    // Anything else is refused, naming what an end of a cable is, at the column where the
    // read stops: the end of a scalar, the opening bracket of a sequence.
    for (to, read, error) in [
        (
            "65536",
            5,
            "invalid value: integer `65536`, expected an inlet's index from 0 to 65535 or a parameter's name",
        ),
        (
            "-1",
            2,
            "invalid type: integer `-1`, expected an inlet's index from 0 to 65535 or a parameter's name",
        ),
        (
            "1.5",
            3,
            "invalid type: floating point `1.5`, expected an inlet's index from 0 to 65535 or a parameter's name",
        ),
        (
            "null",
            4,
            "invalid type: null, expected an inlet's index from 0 to 65535 or a parameter's name",
        ),
        (
            "[0]",
            1,
            "invalid type: sequence, expected an inlet's index from 0 to 65535 or a parameter's name",
        ),
    ] {
        let json = cable_ending_at(to);
        let column = json.find(to).expect("the end is written") + read;
        assert_eq!(
            read_patch(&json, Read::Drafts),
            Err(PatchError::Invalid(format!(
                "{error} at line 1 column {column}"
            ))),
            "{to}"
        );
    }
    // Version 1 knows no parameter's name at the end of a cable.
    let released = r#"{"format":1,"nodes":[{"id":1,"box":"osc~"},{"id":2,"box":"osc~"}],"connections":[{"from":[1,0],"to":[2,"frequency"]}]}"#;
    let column = released.find(r#""frequency""#).expect("the end is written") + 11;
    assert_eq!(
        invalid(released),
        format!("invalid type: string \"frequency\", expected u16 at line 1 column {column}")
    );
    // Two cables from one outlet to one parameter are one cable listed twice.
    let twice = r#"{"format":2,"draft":2,"nodes":[{"id":1,"box":"osc~"},{"id":2,"box":"osc~"}],"connections":[{"from":[1,0],"to":[2,"frequency"]},{"from":[1,0],"to":[2,"frequency"]}]}"#;
    assert_eq!(
        read_patch(twice, Read::Drafts),
        Err(PatchError::Patch(CoreError::DuplicateConnection(
            Connection {
                from: NodeId(1),
                outlet: 0,
                to: NodeId(2),
                inlet: Inlet::Param(Box::from("frequency")),
            }
        )))
    );
}

#[test]
fn reads_a_draft_s_values_once_to_binary64() {
    // The hard cases of rounding once to the nearest binary64, ties to even (spec/
    // patch-format.md), in a draft only: exact ties both ways, and texts just past a tie, which
    // tell a correctly rounded reader from a nearly correct one (finding C48 of the deep review
    // of the event delivery). Each expected value is given by its bits, derived here: 2^53 is
    // exponent 1023 + 53 = 0x434 with fraction 0, and each binary64 above it is 2 apart; 1.0 is
    // 0x3ff0_0000_0000_0000 and the next 2^-52 above it; the least subnormal is bits 1, 2^-1074.
    let missed: Vec<(&str, Result<u64, PatchError>)> = [
        // 2^53 + 1, the tie between 2^53 (even) and 2^53 + 2: 2^53.
        ("9007199254740993", 0x4340_0000_0000_0000_u64),
        // Just above that tie: 2^53 + 2.
        (
            "9007199254740993.00000000000000000001",
            0x4340_0000_0000_0001,
        ),
        // 2^53 + 3, the tie between 2^53 + 2 (odd) and 2^53 + 4 (even): up, 2^53 + 4.
        ("9007199254740995", 0x4340_0000_0000_0002),
        // 1 + 2^-53, written exactly, the tie between 1.0 (even) and the next: 1.0.
        (
            "1.00000000000000011102230246251565404236316680908203125",
            0x3ff0_0000_0000_0000,
        ),
        // One last digit above it: the next binary64 after 1.0.
        (
            "1.00000000000000011102230246251565404236316680908203126",
            0x3ff0_0000_0000_0001,
        ),
        // 1 + 3 * 2^-53, written exactly, the tie between 1 + 2^-52 (odd) and 1 + 2^-51
        // (even): up, so that a reader rounding a fraction's exact tie down is refused.
        (
            "1.00000000000000033306690738754696212708950042724609375",
            0x3ff0_0000_0000_0002,
        ),
        // Either side of 2^-1075, the tie between 0 and the least subnormal, whose exact
        // decimal begins 2.47032822920623272: below it, 0; above it, 2^-1074.
        ("2.4703282292062327e-324", 0),
        ("2.4703282292062328e-324", 1),
        // Either side of 3 · 2^-1075, the tie between bits 1 (odd) and bits 2, whose exact
        // decimal begins 7.41098468761869816: below it, bits 1; above it, bits 2.
        ("7.4109846876186981e-324", 1),
        ("7.4109846876186982e-324", 2),
    ]
    .into_iter()
    .filter_map(|(text, bits)| {
        let read = read_patch(
            &format!(
                r#"{{"format":2,"draft":2,"nodes":[{{"id":1,"box":"x","params":{{"a":{text}}}}}],"connections":[]}}"#
            ),
            Read::Drafts,
        )
        .map(|patch| patch.nodes().next().expect("one box").params["a"].to_bits());
        (read != Ok(bits)).then_some((text, read))
    })
    .collect();
    assert_eq!(
        missed,
        Vec::new(),
        "each hard case read to its bits in a draft"
    );
    // Each number of a draft is rounded once, from its decimal value to the nearest
    // binary64; version 1 reads the same text as binary32, then widens it.
    for (text, draft, released) in [
        // 0.1: no binary32 is its nearest binary64.
        ("0.1", 0.1_f64, f64::from(0.1_f32)),
        // Between 2^-126 - 2^-150 and 2^-126: 2^-126 in binary32, itself in binary64, which
        // a plan then flushes to zero (decisions 5 and 11 of spec/engine-design.md).
        (
            "1.1754943e-38",
            1.175_494_3e-38_f64,
            f64::from(f32::MIN_POSITIVE),
        ),
        // -(2^63 + 2^39 + 1), which version 1 rounds twice: once in binary64.
        (
            "-9223372586610589697",
            // -(2^63 + 2^39): exponent 63, fraction 2^39 / 2^63 of 2^52, that is 2^28.
            -f64::from_bits(((1023 + 63) << 52) | (1 << 28)),
            f64::from(f32::from_bits(0xdf00_0000)),
        ),
        ("-0", -0.0_f64, -0.0_f64),
        // A value both read alike.
        ("440.25", 440.25_f64, 440.25_f64),
    ] {
        let value = |format: &str, read: Read| {
            read_patch(
                &format!(
                    r#"{{{format},"nodes":[{{"id":1,"box":"x","params":{{"a":{text}}}}}],"connections":[]}}"#
                ),
                read,
            )
            .map(|patch| patch.nodes().next().expect("one box").params["a"].to_bits())
        };
        assert_eq!(
            value(r#""format":2,"draft":2"#, Read::Drafts),
            Ok(draft.to_bits()),
            "{text} in a draft"
        );
        assert_eq!(
            value(r#""format":1"#, Read::Released),
            Ok(released.to_bits()),
            "{text} in version 1"
        );
    }
    assert_ne!(
        1.175_494_3e-38_f64,
        f64::from(f32::MIN_POSITIVE),
        "the draft keeps what binary32 rounds up"
    );
}

#[test]
fn rejects_unknown_fields_everywhere() {
    for (json, field) in [
        (
            r#"{"format":1,"nodes":[],"connections":[],"extra":0}"#,
            "extra",
        ),
        (
            r#"{"format":1,"nodes":[{"id":1,"box":"x","name":"n"}],"connections":[]}"#,
            "name",
        ),
        (
            r#"{"format":1,"nodes":[],"connections":[{"from":[1,0],"to":[2,0],"gain":1}]}"#,
            "gain",
        ),
    ] {
        let reason = invalid(json);
        assert!(
            reason.contains(&format!("unknown field `{field}`")),
            "{reason}"
        );
    }
}

#[test]
fn rejects_missing_and_mistyped_fields() {
    // The exact reasons: each names what is wrong and where.
    for (json, reason) in [
        ("", "EOF while parsing a value at line 1 column 0"),
        ("not json", "expected ident at line 1 column 2"),
        (
            "[]",
            "invalid length 0, expected struct Document with 3 elements at line 1 column 2",
        ),
        (
            r#"{"nodes":[],"connections":[]}"#,
            "missing field `format` at line 1 column 29",
        ),
        (
            r#"{"format":1,"connections":[]}"#,
            "missing field `nodes` at line 1 column 29",
        ),
        (
            r#"{"format":1,"nodes":[]}"#,
            "missing field `connections` at line 1 column 23",
        ),
        (
            r#"{"format":1,"nodes":[{"box":"x"}],"connections":[]}"#,
            "missing field `id` at line 1 column 32",
        ),
        (
            r#"{"format":1,"nodes":[{"id":1}],"connections":[]}"#,
            "missing field `box` at line 1 column 29",
        ),
        (
            r#"{"format":1,"nodes":[{"id":-1,"box":"x"}],"connections":[]}"#,
            "invalid value: integer `-1`, expected u32 at line 1 column 29",
        ),
        (
            r#"{"format":1,"nodes":[{"id":4294967296,"box":"x"}],"connections":[]}"#,
            "invalid value: integer `4294967296`, expected u32 at line 1 column 37",
        ),
        (
            r#"{"format":1,"nodes":[{"id":1,"box":"x","params":{"a":"loud"}}],"connections":[]}"#,
            "invalid type: string \"loud\", expected f32 at line 1 column 59",
        ),
        (
            r#"{"format":1,"nodes":[],"connections":[{"from":[1],"to":[2,0]}]}"#,
            "invalid length 1, expected a tuple of size 2 at line 1 column 49",
        ),
        (
            r#"{"format":1,"nodes":[],"connections":[{"from":[1,0,0],"to":[2,0]}]}"#,
            "trailing characters at line 1 column 52",
        ),
        (
            r#"{"format":"1","nodes":[],"connections":[]}"#,
            "invalid type: string \"1\", expected u32 at line 1 column 13",
        ),
    ] {
        assert_eq!(invalid(json), reason, "{json:?}");
    }
}

#[test]
fn describes_each_error_and_its_cause() {
    assert_eq!(
        PatchError::Invalid(String::from("bad")).to_string(),
        "invalid patch: bad",
        "invalid"
    );
    assert_eq!(
        PatchError::UnsupportedFormat(2).to_string(),
        "unsupported patch format 2 (expected 1)",
        "version"
    );
    assert_eq!(
        PatchError::Draft.to_string(),
        "patch format 2 is a draft, which this reader does not read (expected 1)",
        "a draft"
    );
    assert_eq!(
        PatchError::OtherDraft(7).to_string(),
        "patch format 2 draft 7 is not the draft this reader reads (expected draft 2)",
        "another draft"
    );
    assert_eq!(
        PatchError::TooLarge(20_000_000).to_string(),
        "patch too large: 20000000 bytes (at most 16777216)",
        "size"
    );
    assert_eq!(
        PatchError::Patch(CoreError::DuplicateNode(NodeId(3))).to_string(),
        "invalid patch: box 3 is declared twice",
        "structure"
    );
    for error in [
        PatchError::TooLarge(1),
        PatchError::Invalid(String::new()),
        PatchError::UnsupportedFormat(2),
        PatchError::Draft,
        PatchError::OtherDraft(2),
    ] {
        let error: &dyn core::error::Error = &error;
        assert!(error.source().is_none(), "no underlying cause");
    }
    let error: &dyn core::error::Error = &PatchError::Patch(CoreError::DuplicateNode(NodeId(3)));
    assert_eq!(
        error.source().map(ToString::to_string),
        Some(String::from("box 3 is declared twice")),
        "the patch error is the cause"
    );
}

#[test]
fn makes_a_message_safe_to_show() {
    assert_eq!(
        safe_message("box 1: unknown box type \"x~\""),
        "box 1: unknown box type \"x~\"",
        "plain text is unchanged, quotes included"
    );
    let hostile = "a\nb\rc\td\u{7f}e\u{85}f\u{202e}g\u{2066}h\u{200f}i\u{200e}i\u{61c}j\u{2028}k\u{2029}l\u{202a}m\u{2069}n\u{1b}";
    assert_eq!(
        safe_message(hostile),
        "a\\u{a}b\\u{d}c\\u{9}d\\u{7f}e\\u{85}f\\u{202e}g\\u{2066}h\\u{200f}i\\u{200e}i\\u{61c}j\\u{2028}k\\u{2029}l\\u{202a}m\\u{2069}n\\u{1b}",
        "control, bidi and line-separator characters are escaped"
    );
    assert_eq!(
        safe_message("é ü 音 \u{202f}\u{206a}\u{2065}"),
        "é ü 音 \u{202f}\u{206a}\u{2065}",
        "other text is kept, the neighbors of the escaped ranges included"
    );
    assert_eq!(safe_message(""), "", "nothing to show");
}

#[test]
fn bounds_the_length_of_a_message() {
    let at_limit = "x".repeat(MAX_MESSAGE_CHARS);
    assert_eq!(safe_message(&at_limit), at_limit, "exactly at the limit");
    assert_eq!(
        safe_message(&format!("{at_limit}y")),
        format!("{}…", "x".repeat(MAX_MESSAGE_CHARS - 1)),
        "one character more: cut, and marked"
    );
    // An escape is never cut in the middle.
    assert_eq!(
        safe_message(&"\n".repeat(MAX_MESSAGE_CHARS)),
        format!("{}…", "\\u{a}".repeat((MAX_MESSAGE_CHARS - 1) / 5)),
        "whole escapes only"
    );
    assert_eq!(MAX_MESSAGE_CHARS, 1_000, "the documented limit");
}

/// The text a list of `[text, times]` pieces of the shared vector file stands for.
fn pieces(value: &serde_json::Value) -> String {
    value
        .as_array()
        .expect("a list of pieces")
        .iter()
        .map(|piece| {
            let text = piece[0].as_str().expect("the text of a piece");
            let times = piece[1].as_u64().expect("the count of a piece");
            text.repeat(usize::try_from(times).expect("a count"))
        })
        .collect()
}

#[test]
fn reproduces_the_shared_vectors_of_the_typescript_implementation() {
    // The same file is read by the tests of `oneLine` (`@poyetik/config`), which every
    // TypeScript command-line tool prints its untrusted text through.
    let json: serde_json::Value =
        serde_json::from_str(include_str!("../../../spec/safe-message-vectors.json"))
            .expect("valid JSON");
    assert_eq!(
        json["max_chars"].as_u64(),
        u64::try_from(MAX_MESSAGE_CHARS).ok(),
        "the same limit"
    );
    let vectors = json["vectors"].as_array().expect("a list of vectors");
    assert_eq!(vectors.len(), 9, "every vector is read");
    for vector in vectors {
        assert_eq!(
            safe_message(&pieces(&vector["input"])),
            pieces(&vector["output"]),
            "{}",
            vector["name"]
        );
    }
}
