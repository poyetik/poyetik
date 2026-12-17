//! Tests of the description of a box type and of its reader.

#![forbid(unsafe_code)]

use alloc::borrow::ToOwned as _;
use alloc::format;
use alloc::string::ToString;
use alloc::vec;
use alloc::vec::Vec;

use super::{
    DescribedParam, DescribedPort, Description, DescriptionError, Fault, Field, PORTS_MAX, Part,
    PortKind, RESERVED_PORT_KINDS, RESERVED_RESPONSES, Response, shown_text, shows_nothing,
    white_space,
};
use crate::tests::{list, port, text};
use crate::{
    Bound, BoxMode, Capability, MAX_RAMP_MICROSECONDS, ParamKind, ParamSpec, ParamSpecError,
    RangeRule,
};

/// A parameter: its name, its description, its three values' bits, then a continuous,
/// linear kind of a 20 ms ramp ([`linear`]).
fn param(name: &str, description: &str, values: [f64; 3]) -> Vec<u8> {
    param_of(name, description, values, &linear(20_000))
}

/// A parameter: its name, its description, its three values' bits, then the bytes of its
/// kind, `kind`.
fn param_of(name: &str, description: &str, values: [f64; 3], kind: &[u8]) -> Vec<u8> {
    let bits = values.map(|value| value.to_bits().to_le_bytes()).concat();
    [
        text(name.as_bytes()),
        text(description.as_bytes()),
        bits,
        kind.to_vec(),
    ]
    .concat()
}

/// The bytes of a continuous, linear kind of a ramp of `ramp` microseconds.
fn linear(ramp: u64) -> Vec<u8> {
    [vec![0, 0], ramp.to_le_bytes().to_vec()].concat()
}

/// The bytes of a continuous, exponential kind of a ramp of `ramp` microseconds and a floor
/// of bits `floor` (0 for none).
fn exponential(floor: u64, ramp: u64) -> Vec<u8> {
    [
        vec![0, 1],
        floor.to_le_bytes().to_vec(),
        ramp.to_le_bytes().to_vec(),
    ]
    .concat()
}

/// The fields of a description, each replaceable: what a test changes.
fn fields() -> [Vec<u8>; 9] {
    [
        vec![7, 0, 0, 0],
        vec![1],
        vec![2],
        text(b"fold~"),
        text("Folds, \u{e9}crit ici".as_bytes()),
        list(&[port("in", "A signal", 0), port("edge", "Jumps", 0)]),
        list(&[port("out", "The folded signal", 0)]),
        list(&[param("gain", "Before folding", [0.5, -1.0, 2.0])]),
        list(&[vec![0]]),
    ]
}

/// [`fields`], with field `index` replaced by `replaced`, as the bytes of a description.
fn with(index: usize, replaced: &[u8]) -> Vec<u8> {
    fields()
        .iter()
        .enumerate()
        .flat_map(|(at, field)| if at == index { replaced } else { field })
        .copied()
        .collect()
}

/// What reading [`with`] refuses.
fn refusal(index: usize, replaced: &[u8]) -> Option<DescriptionError> {
    Description::read(&with(index, replaced)).err()
}

/// The field of part `part` of inlet `index`.
const fn inlet(index: u32, part: Part) -> Field {
    Field::Inlet { index, part }
}

/// The field of part `part` of outlet `index`.
const fn outlet(index: u32, part: Part) -> Field {
    Field::Outlet { index, part }
}

/// The field of part `part` of parameter `index`.
const fn param_at(index: u32, part: Part) -> Field {
    Field::Param { index, part }
}

/// A refusal of `field` for `fault`.
const fn refused(field: Field, fault: Fault) -> DescriptionError {
    DescriptionError { field, fault }
}

#[test]
fn reads_every_field() {
    let bytes = fields().concat();
    let read = Description::read(&bytes).expect("a valid description");
    assert_eq!(read.algorithm_version().get(), 7, "algorithm version");
    assert_eq!(read.mode(), BoxMode::OfflineOnly, "mode");
    assert_eq!(read.response(), Response::NonLinear, "response");
    assert_eq!(read.name(), "fold~", "name");
    assert_eq!(read.description(), "Folds, \u{e9}crit ici", "description");
    let ports: Vec<_> = read
        .inlets()
        .iter()
        .chain(read.outlets())
        .map(|port| (port.name(), port.description(), port.kind()))
        .collect();
    assert_eq!(
        ports,
        [
            ("in", "A signal", PortKind::Signal),
            ("edge", "Jumps", PortKind::Signal),
            ("out", "The folded signal", PortKind::Signal),
        ],
        "ports"
    );
    assert_eq!((read.inlets().len(), read.outlets().len()), (2, 1), "ports");
    let params: Vec<_> = read
        .params()
        .iter()
        .map(|param| {
            (
                param.name(),
                param.description(),
                [
                    param.default_bits(),
                    param.minimum_bits(),
                    param.maximum_bits(),
                ],
                param.kind(),
            )
        })
        .collect();
    assert_eq!(
        params,
        [(
            "gain",
            "Before folding",
            [
                0x3fe0_0000_0000_0000,
                0xbff0_0000_0000_0000,
                0x4000_0000_0000_0000
            ],
            ParamKind::linear(20_000)
        )],
        "parameters"
    );
    assert_eq!(
        read.capabilities(),
        [Capability::AudioOutput],
        "capabilities"
    );
}

#[test]
fn reads_each_code_of_the_mode_and_the_response() {
    for (code, mode) in [(0, BoxMode::LiveCapable), (1, BoxMode::OfflineOnly)] {
        let mut changed = fields();
        changed[1] = vec![code];
        let bytes = changed.concat();
        assert_eq!(
            Description::read(&bytes).map(|read| read.mode()),
            Ok(mode),
            "mode {code}"
        );
    }
    for (code, response) in [
        (0, Response::None),
        (1, Response::Linear),
        (2, Response::NonLinear),
    ] {
        let mut changed = fields();
        changed[2] = vec![code];
        let bytes = changed.concat();
        let read = Description::read(&bytes).map(|read| read.response());
        assert_eq!(read, Ok(response), "response {code}");
    }
}

/// The bytes of [`fields`], each piece with the field a cut inside it names: a list's
/// count, then each part of each item.
fn pieces() -> Vec<(Vec<u8>, Field)> {
    let count = |items: u32| items.to_le_bytes().to_vec();
    vec![
        (vec![7, 0, 0, 0], Field::AlgorithmVersion),
        (vec![1], Field::Mode),
        (vec![2], Field::Response),
        (text(b"fold~"), Field::Name),
        (
            text("Folds, \u{e9}crit ici".as_bytes()),
            Field::DescriptionText,
        ),
        (count(2), Field::Inlets),
        (text(b"in"), inlet(0, Part::Name)),
        (text(b"A signal"), inlet(0, Part::DescriptionText)),
        (vec![0], inlet(0, Part::Kind)),
        (text(b"edge"), inlet(1, Part::Name)),
        (text(b"Jumps"), inlet(1, Part::DescriptionText)),
        (vec![0], inlet(1, Part::Kind)),
        (count(1), Field::Outlets),
        (text(b"out"), outlet(0, Part::Name)),
        (text(b"The folded signal"), outlet(0, Part::DescriptionText)),
        (vec![0], outlet(0, Part::Kind)),
        (count(1), Field::Params),
        (text(b"gain"), param_at(0, Part::Name)),
        (text(b"Before folding"), param_at(0, Part::DescriptionText)),
        (
            [0.5_f64, -1.0_f64, 2.0_f64]
                .map(|value| value.to_bits().to_le_bytes())
                .concat(),
            param_at(0, Part::Values),
        ),
        (vec![0], param_at(0, Part::Kind)),
        (vec![0], param_at(0, Part::Curve)),
        (20_000_u64.to_le_bytes().to_vec(), param_at(0, Part::Ramp)),
        (count(1), Field::Capabilities),
        (vec![0], Field::Capability { index: 0 }),
    ]
}

#[test]
fn refuses_every_truncation_naming_the_field_it_cuts() {
    let bytes = fields().concat();
    let pieces = pieces();
    let joined: Vec<u8> = pieces.iter().flat_map(|(piece, _)| piece.clone()).collect();
    assert_eq!(joined, bytes, "the pieces are the fields");
    // The field each byte belongs to: a cut before a byte leaves that byte's field short.
    let owners: Vec<_> = pieces
        .iter()
        .flat_map(|(piece, field)| vec![*field; piece.len()])
        .collect();
    for (length, &field) in owners.iter().enumerate() {
        assert_eq!(
            Description::read(bytes.get(..length).expect("shorter")),
            Err(refused(field, Fault::Truncated)),
            "the first {length} bytes"
        );
    }
}

#[test]
fn refuses_any_byte_after_the_last() {
    let longer = [fields().concat(), vec![0]].concat();
    assert_eq!(
        Description::read(&longer),
        Err(refused(Field::End, Fault::Trailing { bytes: 1 })),
        "one byte more"
    );
    let much_longer = [fields().concat(), vec![0; 300]].concat();
    assert_eq!(
        Description::read(&much_longer),
        Err(refused(Field::End, Fault::Trailing { bytes: 300 })),
        "300 bytes more"
    );
}

/// The port kinds reserved, as the box contract names them (section 4), each refused on an
/// inlet and on an outlet as reserved, not as unknown (decided 2026-11-25: code 1 waits for
/// #12 step 19, code 2 for #12 step 42; decided 2026-11-28: code 3, exact integers, waits for
/// #12 step 19; decided 2026-11-30: code 4, physical ports, waits for #12 step 26; decided
/// 2026-12-13: code 5, events, which a box type built into the engine may have, waits for its
/// payloads, #12 step 16).
#[test]
fn refuses_the_port_kinds_a_later_version_defines_as_reserved() {
    assert_eq!(
        RESERVED_PORT_KINDS,
        [1, 2, 3, 4, 5],
        "discontinuities, spectral frames, exact integers, physical ports, then events"
    );
    for code in [1, 2, 3, 4, 5] {
        let ports = list(&[port("in", "x", 0), port("later", "x", code)]);
        assert_eq!(
            refusal(5, &ports),
            Some(refused(inlet(1, Part::Kind), Fault::Reserved(code))),
            "inlet"
        );
        assert_eq!(
            refusal(6, &ports),
            Some(refused(outlet(1, Part::Kind), Fault::Reserved(code))),
            "outlet"
        );
    }
}

/// The instantaneous responses reserved, as the box contract names them (section 4), each
/// refused as reserved, not as unknown (decided 2026-12-09: code 3, a response affine in
/// several inputs, and code 4, a non-linear one with its Jacobian, wait for #12 step 26).
#[test]
fn refuses_the_responses_a_later_version_defines_as_reserved() {
    assert_eq!(
        RESERVED_RESPONSES,
        [3, 4],
        "affine in several inputs, then non-linear with its Jacobian"
    );
    for code in [3, 4] {
        assert_eq!(
            refusal(2, &[code]),
            Some(refused(Field::Response, Fault::Reserved(code))),
            "response {code}"
        );
    }
}

#[test]
fn refuses_each_code_it_does_not_know() {
    for code in [2, 255] {
        assert_eq!(
            refusal(1, &[code]),
            Some(refused(Field::Mode, Fault::Code(code))),
            "mode"
        );
    }
    // 6, the first code past the reserved ones, and the last.
    for code in [6, 255] {
        let ports = list(&[port("in", "x", code)]);
        assert_eq!(
            refusal(5, &ports),
            Some(refused(inlet(0, Part::Kind), Fault::Code(code))),
            "inlet"
        );
        assert_eq!(
            refusal(6, &ports),
            Some(refused(outlet(0, Part::Kind), Fault::Code(code))),
            "outlet"
        );
    }
    // 5, the first response code past the reserved ones, and the last.
    for code in [5, 255] {
        assert_eq!(
            refusal(2, &[code]),
            Some(refused(Field::Response, Fault::Code(code))),
            "response"
        );
    }
    // 3, the first parameter kind past this version's, and the last: no code is reserved for
    // a later kind (decided 2026-12-12: the reservation of code 3, for a parameter fixed when
    // the plan is built, is withdrawn until #12 step 49 decides that kind).
    for code in [3, 255] {
        let params = list(&[param_of("p", "x", [0.0_f64, 0.0_f64, 1.0_f64], &[code])]);
        assert_eq!(
            refusal(7, &params),
            Some(refused(param_at(0, Part::Kind), Fault::Code(code))),
            "parameter kind"
        );
    }
    for code in [2, 255] {
        let params = list(&[param_of("p", "x", [0.0_f64, 0.0_f64, 1.0_f64], &[0, code])]);
        assert_eq!(
            refusal(7, &params),
            Some(refused(param_at(0, Part::Curve), Fault::Code(code))),
            "curve"
        );
    }
    for code in [1, 255] {
        let asked = list(&[vec![code]]);
        assert_eq!(
            refusal(8, &asked),
            Some(refused(Field::Capability { index: 0 }, Fault::Code(code))),
            "capability"
        );
    }
}

#[test]
fn refuses_algorithm_version_0() {
    assert_eq!(
        refusal(0, &[0; 4]),
        Some(refused(Field::AlgorithmVersion, Fault::Zero)),
        "versions count from 1"
    );
    assert_eq!(refusal(0, &[0xff; 4]), None, "the largest version");
}

/// The bytes of a description whose description text has `length` bytes.
fn described(length: usize) -> Vec<u8> {
    with(4, &text("d".repeat(length).as_bytes()))
}

#[test]
fn bounds_the_whole_description_and_nothing_inside_it() {
    let rest = described(0).len();
    let longest = 16_777_216_usize.checked_sub(rest).expect("a short rest");
    let bytes = described(longest);
    assert_eq!(bytes.len(), 16_777_216, "the limit, as a literal");
    let read = Description::read(&bytes).expect("a text as long as the limit allows");
    assert_eq!(read.description().len(), longest, "read whole");
    assert_eq!(
        Description::read(&described(longest.saturating_add(1))).err(),
        Some(refused(Field::Whole, Fault::TooLong { bytes: 16_777_217 })),
        "one byte more"
    );
}

#[test]
fn reads_names_and_lists_past_16_bits() {
    let name = "n".repeat(65_536);
    assert_eq!(refusal(3, &text(name.as_bytes())), None, "name");
    let ports = list(&[port(&name, &name, 0)]);
    assert_eq!(refusal(5, &ports), None, "port");
    let params = list(&[param(&name, &name, [0.0_f64; 3])]);
    assert_eq!(refusal(7, &params), None, "parameter");
    let many: Vec<_> = (0..65_537_u32)
        .map(|index| param(&index.to_string(), "x", [0.0_f64; 3]))
        .collect();
    let bytes = with(7, &list(&many));
    let read = Description::read(&bytes).expect("65,537 parameters");
    assert_eq!(read.params().len(), 65_537, "parameters");
    let last = read.params().last().map(DescribedParam::name);
    assert_eq!(last, Some("65536"), "in order");
}

#[test]
fn reads_as_many_ports_as_a_patch_can_name_and_refuses_one_more() {
    assert_eq!(PORTS_MAX, 65_536, "16-bit port indices");
    let ports = |count: u32| {
        let items: Vec<_> = (0..count)
            .map(|index| port(&index.to_string(), "x", 0))
            .collect();
        list(&items)
    };
    let most = ports(65_536);
    for (index, which) in [(5, "inlets"), (6, "outlets")] {
        let bytes = with(index, &most);
        let read = Description::read(&bytes).expect("65,536 ports");
        let listed = if index == 5 {
            read.inlets()
        } else {
            read.outlets()
        };
        assert_eq!(
            (listed.len(), listed.last().map(DescribedPort::name)),
            (65_536, Some("65535")),
            "{which}, in order"
        );
    }
    let one_more = ports(65_537);
    assert_eq!(
        refusal(5, &one_more),
        Some(refused(Field::Inlets, Fault::TooMany { count: 65_537 })),
        "inlets"
    );
    assert_eq!(
        refusal(6, &one_more),
        Some(refused(Field::Outlets, Fault::TooMany { count: 65_537 })),
        "outlets"
    );
}

#[test]
fn refuses_a_length_or_a_count_beyond_the_bytes_left() {
    for announced in [8, 65_536, 2_147_483_648, u32::MAX] {
        let short = [&u32::to_le_bytes(announced)[..], b"few"].concat();
        for (index, list_field, field) in [
            (3, Field::Name, Field::Name),
            (4, Field::DescriptionText, Field::DescriptionText),
            (5, Field::Inlets, inlet(0, Part::Name)),
            (6, Field::Outlets, outlet(0, Part::Name)),
            (7, Field::Params, param_at(0, Part::Name)),
        ] {
            let mut bytes = fields()
                .into_iter()
                .take(index)
                .collect::<Vec<_>>()
                .concat();
            bytes.extend(&short);
            let ports = matches!(list_field, Field::Inlets | Field::Outlets);
            let expected = if ports && announced > 65_536 {
                refused(list_field, Fault::TooMany { count: announced })
            } else {
                refused(field, Fault::Truncated)
            };
            assert_eq!(
                Description::read(&bytes).err(),
                Some(expected),
                "{announced} announced in {list_field}"
            );
        }
        let mut bytes = fields().into_iter().take(8).collect::<Vec<_>>().concat();
        bytes.extend(u32::to_le_bytes(announced));
        bytes.push(0);
        assert_eq!(
            Description::read(&bytes).err(),
            Some(refused(Field::Capability { index: 1 }, Fault::Truncated)),
            "{announced} capabilities announced, one given"
        );
    }
}

#[test]
fn refuses_blank_texts_and_whitespace_in_the_name() {
    // Whitespace other than U+0020 and the braille pattern without a dot are named in a name,
    // where they show nothing.
    for (blank, named) in [
        ("", Fault::Blank),
        (" ", Fault::Blank),
        ("  ", Fault::Blank),
        ("\u{2003}", Fault::Character('\u{2003}')),
        (" \u{a0} ", Fault::Character('\u{a0}')),
        ("\u{2800}", Fault::Character('\u{2800}')),
    ] {
        for (refused_as, field, name) in texts_in(blank) {
            let fault = if name { named } else { Fault::Blank };
            assert_eq!(
                refused_as,
                Some(refused(field, fault)),
                "{blank:?} in {field}"
            );
        }
    }
    for spaced in ["a b", " a", "a "] {
        assert_eq!(
            refusal(3, &text(spaced.as_bytes())),
            Some(refused(Field::Name, Fault::SpaceInTypeName)),
            "{spaced:?}"
        );
    }
}

/// In the names of ports and parameters, one U+0020 between two words alone; every whitespace of
/// Unicode (`White_Space`) and U+2800 in a description text.
#[test]
fn refuses_in_names_the_whitespace_that_reads_as_another() {
    for spaced in ["a b", "a b c"] {
        for (refused_as, field, name) in texts_in(spaced) {
            if field == Field::Name {
                assert_eq!(
                    refused_as,
                    Some(refused(field, Fault::SpaceInTypeName)),
                    "{spaced:?} in the name of the box type"
                );
            } else {
                assert_eq!(refused_as, None, "{spaced:?} in {field}, a name: {name}");
            }
        }
    }
    assert_eq!(
        refused(inlet(1, Part::Name), Fault::StraySpace).to_string(),
        "inlet 1, its name: starts or ends with a space, or holds two in a row",
        "said"
    );
    for edge in [" a", "a ", " a b ", "  a", "a  b", "a b  c"] {
        for (refused_as, field, name) in texts_in(edge) {
            let fault = if field == Field::Name {
                Some(Fault::SpaceInTypeName)
            } else {
                name.then_some(Fault::StraySpace)
            };
            assert_eq!(
                refused_as,
                fault.map(|fault| refused(field, fault)),
                "{edge:?} in {field}"
            );
        }
    }
    for character in [
        '\u{a0}', '\u{1680}', '\u{2000}', '\u{200a}', '\u{202f}', '\u{205f}', '\u{3000}',
        '\u{2800}',
    ] {
        for (refused_as, field, name) in texts_in(&format!("a{character}b")) {
            assert_eq!(
                refused_as,
                name.then(|| refused(field, Fault::Character(character))),
                "{character:?} in {field}"
            );
        }
    }
}

/// The contract's whitespace, Unicode 14.0's `White_Space`, is the set the pinned toolchain's
/// Unicode gives too, over every code point: a toolchain whose Unicode changes it fails here,
/// the contract keeping its own set (`spec/box-contract.md`, section 4).
#[test]
fn holds_the_whitespace_of_unicode_14_as_the_toolchain_gives_it() {
    let differ: Vec<char> = (0..=0x0010_ffff_u32)
        .filter_map(char::from_u32)
        .filter(|&character| white_space(character) != character.is_whitespace())
        .collect();
    assert_eq!(
        differ,
        Vec::<char>::new(),
        "characters classified otherwise"
    );
}

/// Every text of a description, each with the field that refuses it and whether it is a
/// name: the box type's name and description text, then a port's and a parameter's.
fn texts_in(value: &str) -> [(Option<DescriptionError>, Field, bool); 6] {
    [
        (refusal(3, &text(value.as_bytes())), Field::Name, true),
        (
            refusal(4, &text(value.as_bytes())),
            Field::DescriptionText,
            false,
        ),
        (
            refusal(5, &list(&[port(value, "x", 0)])),
            inlet(0, Part::Name),
            true,
        ),
        (
            refusal(6, &list(&[port("p", value, 0)])),
            outlet(0, Part::DescriptionText),
            false,
        ),
        (
            refusal(7, &list(&[param(value, "x", [0.0_f64; 3])])),
            param_at(0, Part::Name),
            true,
        ),
        (
            refusal(7, &list(&[param("p", value, [0.0_f64; 3])])),
            param_at(0, Part::DescriptionText),
            false,
        ),
    ]
}

/// Each end of every range a message escapes (`spec/safe-message-vectors.json`, its
/// `unsafe` vector, which takes DEL and C1 as one range), a newline, a tab and an escape among
/// them, and U+0080, where C1 begins, refused in every text, named by its code point, before
/// the text is found blank.
#[test]
fn refuses_in_every_text_the_characters_a_message_escapes() {
    for character in [
        '\u{0}', '\t', '\n', '\r', '\u{1b}', '\u{1f}', '\u{7f}', '\u{80}', '\u{9f}', '\u{61c}',
        '\u{200e}', '\u{200f}', '\u{202a}', '\u{202e}', '\u{2066}', '\u{2069}', '\u{2028}',
        '\u{2029}',
    ] {
        for (refused_as, field, _) in texts_in(&format!("a{character}b")) {
            assert_eq!(
                refused_as,
                Some(refused(field, Fault::Character(character))),
                "{character:?} in {field}"
            );
        }
        for (refused_as, field, _) in texts_in(&character.to_string()) {
            assert_eq!(
                refused_as,
                Some(refused(field, Fault::Character(character))),
                "{character:?} alone in {field}"
            );
        }
    }
}

/// Each end of every range of Unicode's `Default_Ignorable_Code_Point`
/// (`DerivedCoreProperties.txt`), and of the format characters outside it that show nothing
/// (U+FFF9 to U+FFFB, U+13430 to U+13438), refused in a name, which it would hide, and kept in
/// a description text (a joiner shapes emoji and scripts); a description text of those and
/// whitespace alone shows nothing, and is blank.
#[test]
fn refuses_in_names_the_code_points_that_show_nothing() {
    for character in [
        '\u{ad}',
        '\u{34f}',
        '\u{115f}',
        '\u{1160}',
        '\u{17b4}',
        '\u{17b5}',
        '\u{180b}',
        '\u{180f}',
        '\u{200b}',
        '\u{200d}',
        '\u{2060}',
        '\u{206f}',
        '\u{3164}',
        '\u{fe00}',
        '\u{fe0f}',
        '\u{feff}',
        '\u{ffa0}',
        '\u{fff0}',
        '\u{fff8}',
        '\u{fff9}',
        '\u{fffb}',
        '\u{13430}',
        '\u{13438}',
        '\u{1bca0}',
        '\u{1bca3}',
        '\u{1d173}',
        '\u{1d17a}',
        '\u{e0000}',
        '\u{e0fff}',
    ] {
        for (refused_as, field, name) in texts_in(&format!("gain{character}")) {
            let expected = name.then_some(refused(field, Fault::Character(character)));
            assert_eq!(refused_as, expected, "{character:?} in {field}");
        }
        assert_eq!(
            refusal(4, &text(format!(" {character}\u{a0}").as_bytes())),
            Some(refused(Field::DescriptionText, Fault::Blank)),
            "{character:?} with whitespace alone"
        );
    }
}

/// The neighbors of every range either rule refuses, kept in every text but the box type's
/// name, which refuses whitespace (`refuses_blank_texts_and_whitespace_in_the_name`), the
/// whitespace among them refused in the names of ports and parameters
/// (`refuses_in_names_the_whitespace_that_reads_as_another`).
#[test]
fn keeps_the_neighbors_of_every_refused_range() {
    for character in [
        '\u{20}',
        '\u{7e}',
        '\u{a0}',
        '\u{ac}',
        '\u{ae}',
        '\u{34e}',
        '\u{350}',
        '\u{61b}',
        '\u{61d}',
        '\u{115e}',
        '\u{1161}',
        '\u{17b3}',
        '\u{17b6}',
        '\u{180a}',
        '\u{1810}',
        '\u{200a}',
        '\u{2010}',
        '\u{2027}',
        '\u{202f}',
        '\u{205f}',
        '\u{2070}',
        '\u{27ff}',
        '\u{2801}',
        '\u{3163}',
        '\u{3165}',
        '\u{fdff}',
        '\u{fe10}',
        '\u{fefe}',
        '\u{ff00}',
        '\u{ff9f}',
        '\u{ffa1}',
        '\u{ffef}',
        '\u{fffc}',
        // The low neighbor of the Egyptian hieroglyph format controls alone: U+13439, their
        // high one, is unassigned in Unicode 14.0, the contract's version, but a format
        // control that shows nothing from Unicode 15.0 on, so that no fixture keeps it.
        '\u{1342f}',
        '\u{1bc9f}',
        '\u{1bca4}',
        '\u{1d172}',
        '\u{1d17b}',
        '\u{dffff}',
        '\u{e1000}',
        '\u{e9}',
        '\u{97f3}',
        '\u{1d11e}',
    ] {
        let shown = format!("gain{character}s");
        let space = matches!(character, '\u{a0}' | '\u{200a}' | '\u{202f}' | '\u{205f}');
        for (refused_as, field, name) in texts_in(&shown).into_iter().skip(1) {
            let expected = (name && space).then(|| refused(field, Fault::Character(character)));
            assert_eq!(refused_as, expected, "{character:?} in {field}");
        }
    }
}

#[test]
fn refuses_text_that_is_not_utf_8() {
    for bytes in [&[0xff][..], &[0xc3], &[0xed, 0xa0, 0x80], &[0xc0, 0xaf]] {
        assert_eq!(
            refusal(4, &text(bytes)),
            Some(refused(Field::DescriptionText, Fault::NotUtf8)),
            "{bytes:?}"
        );
    }
}

#[test]
fn refuses_what_repeats() {
    let twice = list(&[port("a", "x", 0), port("b", "x", 0), port("a", "y", 0)]);
    assert_eq!(
        refusal(5, &twice),
        Some(refused(inlet(2, Part::Name), Fault::Repeated { first: 0 })),
        "inlets"
    );
    assert_eq!(
        refusal(6, &twice),
        Some(refused(outlet(2, Part::Name), Fault::Repeated { first: 0 })),
        "outlets"
    );
    let params = list(&[param("a", "x", [0.0_f64; 3]), param("a", "y", [1.0_f64; 3])]);
    assert_eq!(
        refusal(7, &params),
        Some(refused(
            param_at(1, Part::Name),
            Fault::Repeated { first: 0 }
        )),
        "parameters"
    );
    let asked = list(&[vec![0], vec![0]]);
    assert_eq!(
        refusal(8, &asked),
        Some(refused(
            Field::Capability { index: 1 },
            Fault::Repeated { first: 0 }
        )),
        "capabilities"
    );
    let later = list(&[
        port("a", "x", 0),
        port("b", "x", 0),
        port("c", "x", 0),
        port("b", "y", 0),
    ]);
    assert_eq!(
        refusal(5, &later),
        Some(refused(inlet(3, Part::Name), Fault::Repeated { first: 1 })),
        "the earlier item named"
    );
    // Refused as soon as it is read, before the rest of its item.
    let wrong = [0.0_f64, f64::NAN, 1.0_f64];
    for (index, items, field) in [
        (
            5,
            [port("a", "x", 0), port("a", " ", 0)],
            inlet(1, Part::Name),
        ),
        (
            6,
            [port("a", "x", 0), port("a", "x", 9)],
            outlet(1, Part::Name),
        ),
        (
            7,
            [param("a", "x", [0.0_f64; 3]), param("a", "x", wrong)],
            param_at(1, Part::Name),
        ),
    ] {
        assert_eq!(
            refusal(index, &list(&items)),
            Some(refused(field, Fault::Repeated { first: 0 })),
            "{field}, before a later part of its item"
        );
    }
    assert_eq!(
        refusal(6, &list(&[port("in", "x", 0)])),
        None,
        "an outlet may have an inlet's name"
    );
}

/// The refusal of a parameter's `[default, minimum, maximum]` for breaking `rule`, with the
/// bits of its values.
const fn range(rule: RangeRule, [value, minimum, maximum]: [f64; 3]) -> Fault {
    Fault::Range {
        rule,
        value: value.to_bits(),
        minimum: minimum.to_bits(),
        maximum: maximum.to_bits(),
    }
}

#[test]
fn refuses_a_parameter_whose_range_or_default_no_value_meets() {
    let max = f64::MAX;
    for (values, rule) in [
        ([0.0_f64, 1.0_f64, 0.0_f64], RangeRule::Reversed),
        (
            [0.0_f64, f64::NEG_INFINITY, 1.0_f64],
            RangeRule::NotFinite(Bound::Minimum),
        ),
        (
            [0.0_f64, 0.0_f64, f64::INFINITY],
            RangeRule::NotFinite(Bound::Maximum),
        ),
        (
            [0.0_f64, f64::NAN, 1.0_f64],
            RangeRule::NotFinite(Bound::Minimum),
        ),
        (
            [0.0_f64, 0.0_f64, f64::NAN],
            RangeRule::NotFinite(Bound::Maximum),
        ),
        (
            [0.5_f64, 1e-40_f64, 1.0_f64],
            RangeRule::Unreachable(Bound::Minimum),
        ),
        (
            [0.0_f64, -1.0_f64, 1e-310_f64],
            RangeRule::Unreachable(Bound::Maximum),
        ),
        // The minimum is told before the maximum, and the bounds no value reaches before the
        // order.
        (
            [0.0_f64, f64::NEG_INFINITY, f64::NAN],
            RangeRule::NotFinite(Bound::Minimum),
        ),
        (
            [0.0_f64, f64::INFINITY, 1e-310_f64],
            RangeRule::NotFinite(Bound::Minimum),
        ),
        (
            [0.0_f64, -1e-310_f64, 1e-310_f64],
            RangeRule::Unreachable(Bound::Minimum),
        ),
        (
            [0.0_f64, 1e-310_f64, -1.0_f64],
            RangeRule::Unreachable(Bound::Minimum),
        ),
        // Finite bounds, but no finite width: from the largest number, the width overflows from
        // half its last place, 2^970, on (a tie, to the even infinity).
        ([0.0_f64, -max, max], RangeRule::Width),
        ([0.0_f64, -max, HALF_LAST_PLACE], RangeRule::Width),
        ([0.0_f64, -HALF_LAST_PLACE, max], RangeRule::Width),
        // The order is told before the width: this range is reversed too.
        ([0.0_f64, max, -max], RangeRule::Reversed),
        ([1.5_f64, 0.0_f64, 1.0_f64], RangeRule::Default),
        ([-0.5_f64, 0.0_f64, 1.0_f64], RangeRule::Default),
        ([f64::NAN, 0.0_f64, 1.0_f64], RangeRule::Default),
        ([1e-40_f64, SMALLEST_NORMAL, 1.0_f64], RangeRule::Default),
    ] {
        assert_eq!(
            refusal(7, &list(&[param("p", "x", values)])),
            Some(refused(param_at(0, Part::Values), range(rule, values))),
            "{values:?}"
        );
    }
    let second = list(&[
        param("p", "x", [0.0_f64; 3]),
        param("q", "x", [2.0_f64, 0.0_f64, 1.0_f64]),
    ]);
    assert_eq!(
        refusal(7, &second),
        Some(refused(
            param_at(1, Part::Values),
            range(RangeRule::Default, [2.0_f64, 0.0_f64, 1.0_f64])
        )),
        "the second parameter named"
    );
}

/// 2^970, half the last place of the largest binary64 number.
const HALF_LAST_PLACE: f64 = f64::from_bits(0x7c90_0000_0000_0000);

/// The binary64 number before [`HALF_LAST_PLACE`].
const BEFORE_HALF_LAST_PLACE: f64 = f64::from_bits(0x7c8f_ffff_ffff_ffff);

/// 2^-126, the smallest normal binary32 value, below which a parameter is zero (decision 5).
const SMALLEST_NORMAL: f64 = 1.175_494_350_822_287_5e-38;

#[test]
fn reads_parameters_over_the_whole_of_binary64_bit_for_bit() {
    for values in [
        [1.0_f64, 0.0_f64, 1.0_f64],
        [0.0_f64, -0.0_f64, 0.0_f64],
        // Zeros of two signs compare equal, as IEEE 754 compares them: a range from +0 to
        // -0, and a default of -0 in one from +0 (finding D16-1 of the third deep review of
        // #12 block 3), which a reader ordering zeros by their sign would refuse.
        [0.0_f64, 0.0_f64, -0.0_f64],
        [-0.0_f64, 0.0_f64, 1.0_f64],
        [0.1_f64, 0.1_f64, 0.1_f64],
        [1e300_f64, -1.0_f64, f64::MAX],
        [0.0_f64, -f64::MAX / 2.0_f64, f64::MAX / 2.0_f64],
        [0.0_f64, -f64::MAX, BEFORE_HALF_LAST_PLACE],
        [0.0_f64, -BEFORE_HALF_LAST_PLACE, f64::MAX],
        [SMALLEST_NORMAL, SMALLEST_NORMAL, 1.0_f64],
        [-1.0_f64, -1.0_f64, -SMALLEST_NORMAL],
        [1e-310_f64, -1.0_f64, 1.0_f64],
    ] {
        let bytes = with(7, &list(&[param("p", "x", values)]));
        let read = Description::read(&bytes).expect("a range its default is in");
        let bits: Vec<_> = read
            .params()
            .iter()
            .map(|param| {
                [
                    param.default_bits(),
                    param.minimum_bits(),
                    param.maximum_bits(),
                ]
            })
            .collect();
        assert_eq!(bits, [values.map(f64::to_bits)], "{values:?}");
    }
}

#[test]
fn accepts_exactly_what_a_built_in_box_type_may_declare() {
    let edges = [
        0.0_f64,
        -0.0_f64,
        1e-300_f64,
        -1e-300_f64,
        f64::from(f32::from_bits(1)),
        f64::from(f32::MIN_POSITIVE).next_down(),
        f64::from(f32::MIN_POSITIVE),
        -f64::from(f32::MIN_POSITIVE),
        0.1_f64,
        1.0_f64,
        -1.0_f64,
        f64::MAX,
        f64::MIN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ];
    let mut verdicts = [0_u32; 6];
    for default in edges {
        for minimum in edges {
            for maximum in edges {
                let expected = ParamSpec::new("p", "x", default, minimum, maximum)
                    .err()
                    .map(ParamSpecError::rule);
                assert_eq!(
                    refusal(7, &list(&[param("p", "x", [default, minimum, maximum])])),
                    expected.map(|rule| refused(
                        param_at(0, Part::Values),
                        range(rule, [default, minimum, maximum])
                    )),
                    "default {default:?}, [{minimum:?}, {maximum:?}]"
                );
                let kind = match expected {
                    None => 0,
                    Some(RangeRule::NotFinite(_)) => 1,
                    Some(RangeRule::Width) => 2,
                    Some(RangeRule::Default) => 3,
                    Some(RangeRule::Reversed) => 4,
                    Some(RangeRule::Unreachable(_)) => 5,
                    Some(rule @ (RangeRule::Ramp | RangeRule::Floor | RangeRule::Ratio)) => {
                        panic!("{rule:?}: a rule of a kind, which a range alone never breaks")
                    }
                };
                let counted = &mut verdicts[kind];
                *counted = counted.saturating_add(1);
            }
        }
    }
    // The control: how many of the 16^3 combinations each verdict takes, as an independent
    // model of the rule counted them (decided from the bits, in binary64), written apart in
    // another language, which the tree does not keep: fixed by review.
    assert_eq!(
        verdicts,
        [283, 1_392, 16, 437, 560, 1_408],
        "accepted, not finite, width, default, reversed, unreachable"
    );
}

#[test]
fn says_the_field_and_the_fault() {
    for (field, fault, said) in [
        (
            Field::AlgorithmVersion,
            Fault::Zero,
            "algorithm version: is 0, versions count from 1",
        ),
        (
            Field::Mode,
            Fault::Code(9),
            "execution mode: 9 is none of its codes in this version of the box contract",
        ),
        (
            Field::Response,
            Fault::Truncated,
            "instantaneous response: the bytes end inside it",
        ),
        (Field::Name, Fault::SpaceInTypeName, "name: holds a space"),
        (
            Field::Name,
            Fault::Character('\u{200b}'),
            "name: holds U+200B",
        ),
        (
            param_at(4, Part::DescriptionText),
            Fault::Character('\u{1b}'),
            "parameter 4, its description text: holds U+001B",
        ),
        (
            inlet(0, Part::Name),
            Fault::Character('\u{e0fff}'),
            "inlet 0, its name: holds U+E0FFF",
        ),
        (
            Field::DescriptionText,
            Fault::Blank,
            "description text: is blank",
        ),
        (
            Field::Whole,
            Fault::TooLong { bytes: 16_777_217 },
            "description: holds 16777217 bytes, more than 16777216",
        ),
        (
            inlet(2, Part::Name),
            Fault::Blank,
            "inlet 2, its name: is blank",
        ),
        (
            outlet(3, Part::Name),
            Fault::Repeated { first: 1 },
            "outlet 3, its name: repeats item 1 of its list",
        ),
        (
            Field::Inlets,
            Fault::TooMany {
                count: 4_294_967_295,
            },
            "inlets: holds 4294967295 ports, more than 65536",
        ),
        (
            outlet(0, Part::Kind),
            Fault::Reserved(1),
            "outlet 0, its kind: 1 is reserved for a later version of the box contract",
        ),
        (
            Field::Capability { index: 2 },
            Fault::Truncated,
            "capability 2: the bytes end inside it",
        ),
        (
            Field::Capabilities,
            Fault::Truncated,
            "capabilities: the bytes end inside it",
        ),
        (
            Field::Outlets,
            Fault::Truncated,
            "outlets: the bytes end inside it",
        ),
        (
            outlet(0, Part::DescriptionText),
            Fault::NotUtf8,
            "outlet 0, its description text: is not UTF-8",
        ),
        (
            Field::End,
            Fault::Trailing { bytes: 3 },
            "end: 3 byte(s) follow the last field",
        ),
    ] {
        assert_eq!(
            DescriptionError { field, fault }.to_string(),
            said,
            "{field:?}"
        );
    }
}

#[test]
fn says_the_values_of_a_parameter_it_refuses() {
    for (field, fault, said) in [
        (
            Field::Params,
            Fault::Truncated,
            "parameters: the bytes end inside it",
        ),
        (
            param_at(0, Part::Values),
            range(
                RangeRule::NotFinite(Bound::Minimum),
                [0.0_f64, f64::NEG_INFINITY, 1.0_f64],
            ),
            "parameter 0, its values: the minimum -inf is not finite",
        ),
        (
            param_at(0, Part::Values),
            range(
                RangeRule::NotFinite(Bound::Maximum),
                [0.0_f64, 0.0_f64, f64::NAN],
            ),
            "parameter 0, its values: the maximum NaN (0x7FF8000000000000) is not finite",
        ),
        (
            param_at(1, Part::Values),
            range(RangeRule::Reversed, [0.0_f64, 1.0_f64, -0.5_f64]),
            "parameter 1, its values: the minimum 1.0 is above the maximum -0.5",
        ),
        (
            param_at(0, Part::Values),
            range(
                RangeRule::Unreachable(Bound::Maximum),
                [0.0_f64, -1.0_f64, 1e-310_f64],
            ),
            "parameter 0, its values: the maximum 1e-310 is below 2^-126 in magnitude but not \
             zero: no value reaches it",
        ),
        (
            param_at(0, Part::Values),
            range(
                RangeRule::Unreachable(Bound::Minimum),
                [0.0_f64, -1e-310_f64, 1.0_f64],
            ),
            "parameter 0, its values: the minimum -1e-310 is below 2^-126 in magnitude but not \
             zero: no value reaches it",
        ),
        (
            param_at(0, Part::Values),
            range(RangeRule::Width, [0.0_f64, -f64::MAX, f64::MAX]),
            "parameter 0, its values: the width, 1.7976931348623157e308 less \
             -1.7976931348623157e308, is not finite in binary64",
        ),
        (
            param_at(0, Part::Values),
            range(RangeRule::Default, [f64::NAN, 0.0_f64, 1.0_f64]),
            "parameter 0, its values: the default NaN (0x7FF8000000000000), flushed, is not \
             within [0.0, 1.0]",
        ),
        (
            // Every NaN said by its bits, the sign and a payload of a signaling one included
            // (finding D2-3 of the third deep review of #12 block 3).
            param_at(0, Part::Values),
            range(
                RangeRule::NotFinite(Bound::Minimum),
                [0.0_f64, f64::from_bits(0xFFF0_0000_0000_0001), 1.0_f64],
            ),
            "parameter 0, its values: the minimum NaN (0xFFF0000000000001) is not finite",
        ),
    ] {
        assert_eq!(
            DescriptionError { field, fault }.to_string(),
            said,
            "{fault:?}"
        );
    }
}

/// The text a shown form was made from: each `\\u{…}` read back as its character, every other
/// character as it is; `None` for a backslash that opens no escape, which a shown form never
/// holds. Written apart from [`shown_text`], as a reader of the form would read it.
fn unshown(shown: &str) -> Option<alloc::string::String> {
    let mut text = alloc::string::String::new();
    let mut rest = shown;
    while let Some((before, after)) = rest.split_once('\\') {
        text.push_str(before);
        let (hex, next) = after.strip_prefix("u{")?.split_once('}')?;
        text.push(char::from_u32(u32::from_str_radix(hex, 16).ok()?)?);
        rest = next;
    }
    text.push_str(rest);
    Some(text)
}

/// Whether `show` gives a shown form by the law of [`shown_text`], over every Unicode scalar
/// value between two letters: no character that shows nothing but whitespace is left in it,
/// and the text is read back from it whole, so that nothing is hidden and nothing is lost.
fn shown_law(show: impl Fn(&str) -> alloc::string::String) -> Result<(), alloc::string::String> {
    for character in (0..=0x10_ffff_u32).filter_map(char::from_u32) {
        let text = format!("a{character}b");
        let shown = show(&text);
        if let Some(hidden) = shown.chars().find(|&shown_character| {
            shows_nothing(shown_character) && !white_space(shown_character)
        }) {
            return Err(format!(
                "{}: {} left hidden",
                character.escape_unicode(),
                hidden.escape_unicode()
            ));
        }
        if unshown(&shown).as_deref() != Some(text.as_str()) {
            return Err(format!(
                "{}: its shown form does not read back",
                character.escape_unicode()
            ));
        }
    }
    Ok(())
}

/// Every character that shows nothing but whitespace is written as its escape, the backslash
/// too, and the text reads back whole from its shown form, over every Unicode scalar value;
/// with the two cheats the law refuses: a form that removes the hidden characters (the
/// module's text is lost, an emoji's joiner with it), and one that escapes the
/// default-ignorable code points only (U+2800 stays hidden).
#[test]
fn shows_every_hidden_character_and_loses_none() {
    assert_eq!(shown_law(|text| shown_text(text).into_owned()), Ok(()));
    let removed = shown_law(|text| {
        text.chars()
            .filter(|&kept| !shows_nothing(kept) || white_space(kept))
            .map(|kept| {
                if kept == '\\' {
                    kept.escape_unicode().to_string()
                } else {
                    kept.to_string()
                }
            })
            .collect()
    });
    assert_eq!(
        removed,
        Err("\\u{ad}: its shown form does not read back".into())
    );
    let ignorable_only = shown_law(|text| {
        text.chars()
            .map(|each| {
                if each == '\\' || super::default_ignorable(each) {
                    each.escape_unicode().to_string()
                } else {
                    each.to_string()
                }
            })
            .collect()
    });
    assert_eq!(
        ignorable_only,
        Err("\\u{2800}: \\u{2800} left hidden".into())
    );
}

/// The shown form of texts a module may give: a hidden run as many escapes as characters, an
/// emoji's zero-width joiner shown too (the refinement that keeps Unicode's emoji sequences
/// is not made), whitespace and every other character kept, and a text with nothing to
/// escape borrowed, not copied.
#[test]
fn writes_each_hidden_character_as_its_escape() {
    assert_eq!(shown_text("gain\u{200b}\u{200b}"), "gain\\u{200b}\\u{200b}");
    assert_eq!(shown_text("a\u{e0041}\u{e007f}b"), "a\\u{e0041}\\u{e007f}b");
    assert_eq!(
        shown_text("\u{1f469}\u{200d}\u{1f52c}"),
        "\u{1f469}\\u{200d}\u{1f52c}"
    );
    assert_eq!(shown_text("1\\2"), "1\\u{5c}2");
    assert_eq!(shown_text("a\u{a0}b \u{2003}c"), "a\u{a0}b \u{2003}c");
    assert!(matches!(
        shown_text("low-pass, 12 dB"),
        alloc::borrow::Cow::Borrowed("low-pass, 12 dB")
    ));
}

/// Every code of a parameter's kind, of its curve and of the instantaneous response, swept
/// over its whole byte: each known code read (its fields after it), each reserved one
/// refused as reserved, every other as unknown, naming it, against the codes the box
/// contract lists (section 4), written here apart from the reader.
#[test]
fn sorts_every_code_of_a_kind_a_curve_and_a_response() {
    let ramp = 1000_u64.to_le_bytes();
    let floor = 0.0_f64.to_bits().to_le_bytes();
    let param = |kind: &[u8]| list(&[param_of("p", "x", [0.5_f64, -1.0_f64, 2.0_f64], kind)]);
    for code in 0..=u8::MAX {
        let response = match code {
            0..=2 => None,
            3 | 4 => Some(refused(Field::Response, Fault::Reserved(code))),
            _ => Some(refused(Field::Response, Fault::Code(code))),
        };
        assert_eq!(refusal(2, &[code]), response, "response {code}");
        // A kind's code, then the fields a continuous one defines: a linear curve, a ramp.
        let kind = match code {
            0 => [&[0, 0][..], &ramp].concat(),
            _ => vec![code],
        };
        let kind_refused = match code {
            0..=2 => None,
            _ => Some(refused(param_at(0, Part::Kind), Fault::Code(code))),
        };
        assert_eq!(
            refusal(7, &param(&kind)),
            kind_refused,
            "parameter kind {code}"
        );
        // A continuous kind's curve, then the fields it defines: an exponential's floor, a ramp.
        let curve = match code {
            0 => [&[0, 0][..], &ramp].concat(),
            1 => [&[0, 1][..], &floor, &ramp].concat(),
            _ => vec![0, code],
        };
        let curve_refused = match code {
            0 | 1 => None,
            _ => Some(refused(param_at(0, Part::Curve), Fault::Code(code))),
        };
        assert_eq!(refusal(7, &param(&curve)), curve_refused, "curve {code}");
    }
}

#[test]
fn reads_each_kind_of_parameter_and_its_fields() {
    let floor = 0.25_f64.to_bits();
    for (bytes, kind) in [
        (vec![1], ParamKind::Stepped),
        (vec![2], ParamKind::Trigger),
        (linear(0), ParamKind::linear(0)),
        (
            linear(u64::from(u32::MAX) + 7),
            ParamKind::linear(u64::from(u32::MAX) + 7),
        ),
        (exponential(0, 3), ParamKind::exponential(3, None)),
        (
            exponential(floor, 5),
            ParamKind::exponential(5, Some(0.25_f64)),
        ),
    ] {
        let described = with(
            7,
            &list(&[param_of("p", "x", [0.5_f64, -1.0_f64, 2.0_f64], &bytes)]),
        );
        let read = Description::read(&described).expect("a valid kind");
        let kinds: Vec<_> = read.params().iter().map(DescribedParam::kind).collect();
        assert_eq!(kinds, [kind], "{bytes:?}");
    }
}

#[test]
fn refuses_every_truncation_of_an_exponential_kind_naming_its_part() {
    let kind = exponential(0.25_f64.to_bits(), 9);
    for (cut, part) in [
        (0, Part::Kind),
        (1, Part::Curve),
        (2, Part::Curve),
        (9, Part::Curve),
        (10, Part::Ramp),
        (17, Part::Ramp),
    ] {
        let params = [
            1_u32.to_le_bytes().to_vec(),
            param_of("p", "x", [0.5_f64, -1.0_f64, 2.0_f64], &kind[..cut]),
        ]
        .concat();
        let bytes = [fields()[..7].concat(), params].concat();
        assert_eq!(
            Description::read(&bytes).err(),
            Some(refused(param_at(0, part), Fault::Truncated)),
            "cut at {cut}"
        );
    }
}

/// The fault of a kind of floor `floor` (0 for none) and ramp `ramp` breaking `rule` with
/// the range `[minimum, maximum]`.
const fn kind_fault(rule: RangeRule, floor: u64, ramp: u64, [minimum, maximum]: [f64; 2]) -> Fault {
    Fault::Kind {
        rule,
        floor,
        ramp,
        minimum: minimum.to_bits(),
        maximum: maximum.to_bits(),
    }
}

#[test]
fn accepts_exactly_the_kinds_a_built_in_box_type_may_declare() {
    let smallest = f64::from(f32::MIN_POSITIVE);
    // The binary64 after 2^895: the least magnitude whose ratio to 2^-126 is above 2^1021.
    let over = f64::from_bits(0x77e0_0000_0000_0001);
    let bounds = [
        0.0_f64,
        -0.0_f64,
        smallest,
        -smallest,
        1.0_f64,
        -1.0_f64,
        over.next_down(),
        over,
        f64::MAX,
        f64::MIN,
    ];
    let floors = [
        None,
        Some(f64::NAN),
        Some(f64::INFINITY),
        // +0 is no floor in the bytes ("none"), so it is not given here; -0 is, below.
        Some(-smallest),
        Some(smallest.next_down()),
        Some(smallest),
        Some(1.0_f64),
        Some(over),
        Some(f64::MAX),
    ];
    let mut verdicts = [0_u32; 3];
    for minimum in bounds {
        for maximum in bounds {
            // Only ranges the range rule accepts: the kind rule is tried on them alone.
            let Ok(_) = ParamSpec::new("p", "x", minimum, minimum, maximum) else {
                continue;
            };
            for floor in floors {
                let kind = ParamKind::exponential(MAX_RAMP_MICROSECONDS, floor);
                let expected = ParamSpec::of_kind("p", "x", minimum, minimum, maximum, kind)
                    .err()
                    .map(ParamSpecError::rule);
                let floor_bits = floor.map_or(0, f64::to_bits);
                let bytes = param_of(
                    "p",
                    "x",
                    [minimum, minimum, maximum],
                    &exponential(floor_bits, MAX_RAMP_MICROSECONDS),
                );
                assert_eq!(
                    refusal(7, &list(&[bytes])),
                    expected.map(|rule| refused(
                        param_at(0, Part::Curve),
                        kind_fault(rule, floor_bits, MAX_RAMP_MICROSECONDS, [minimum, maximum])
                    )),
                    "[{minimum:?}, {maximum:?}], floor {floor:?}"
                );
                let verdict = match expected {
                    None => 0,
                    Some(RangeRule::Floor) => 1,
                    Some(_) => 2,
                };
                let counted = &mut verdicts[verdict];
                *counted = counted.saturating_add(1);
            }
        }
    }
    // The control: how many of the 55 accepted ranges by 9 floors each verdict takes, as
    // an independent model of the rule (in binary64, written apart in another language,
    // which the tree does not keep) counted them: fixed by review.
    assert_eq!(verdicts, [93, 301, 101], "accepted, floor, ratio");
    // A ramp one microsecond too long, named by its part.
    let one_more = MAX_RAMP_MICROSECONDS + 1;
    assert_eq!(
        refusal(
            7,
            &list(&[param_of(
                "p",
                "x",
                [0.0_f64, 0.0_f64, 1.0_f64],
                &linear(one_more)
            )])
        ),
        Some(refused(
            param_at(0, Part::Ramp),
            kind_fault(RangeRule::Ramp, 0, one_more, [0.0_f64, 1.0_f64])
        ))
    );
    // A floor of -0 is a floor, below 2^-126, not "none".
    assert_eq!(
        refusal(
            7,
            &list(&[param_of(
                "p",
                "x",
                [0.0_f64, 0.0_f64, 1.0_f64],
                &exponential((-0.0_f64).to_bits(), 0)
            )])
        ),
        Some(refused(
            param_at(0, Part::Curve),
            kind_fault(
                RangeRule::Floor,
                (-0.0_f64).to_bits(),
                0,
                [0.0_f64, 1.0_f64]
            )
        ))
    );
}

#[test]
fn says_the_kind_of_a_parameter_it_refuses() {
    let max = MAX_RAMP_MICROSECONDS;
    for (fault, said) in [
        (
            kind_fault(RangeRule::Ramp, 0, max + 1, [0.0_f64, 1.0_f64]),
            format!(
                "the ramp of {} microseconds is longer than the longest, {max}",
                max + 1
            ),
        ),
        (
            kind_fault(RangeRule::Floor, 2.0_f64.to_bits(), 0, [0.0_f64, 1.0_f64]),
            "the floor 2.0 is not finite, is below 2^-126 or is above the largest magnitude \
             of [0.0, 1.0]"
                .to_owned(),
        ),
        (
            kind_fault(RangeRule::Ratio, 0, 0, [0.0_f64, f64::MAX]),
            format!(
                "the ratio of the largest magnitude of [0.0, {:?}] to its least non-zero one \
                 is above 2^1021",
                f64::MAX
            ),
        ),
        (
            kind_fault(RangeRule::Ratio, 1.0_f64.to_bits(), 0, [0.0_f64, f64::MAX]),
            format!(
                "the ratio of the largest magnitude of [0.0, {:?}] to its least non-zero one, \
                 or to the floor 1.0, is above 2^1021",
                f64::MAX
            ),
        ),
        // A rule of the range in a kind's fault, and one of the kind in a range's, say
        // their rule's reason: no reader writes them, every variant shows.
        (
            kind_fault(RangeRule::Reversed, 0, 0, [1.0_f64, 0.0_f64]),
            "its minimum is above its maximum".to_owned(),
        ),
        (
            range(RangeRule::Ratio, [0.0_f64, 0.0_f64, 1.0_f64]),
            "the ratio of its largest magnitude to its least, or to its floor, is above 2^1021"
                .to_owned(),
        ),
    ] {
        assert_eq!(
            refused(param_at(0, Part::Curve), fault).to_string(),
            format!("parameter 0, its curve: {said}"),
            "{fault:?}"
        );
    }
    assert_eq!(
        param_at(2, Part::Ramp).to_string(),
        "parameter 2, its ramp",
        "the ramp's part"
    );
}

#[test]
fn names_each_port_kind_in_one_word() {
    assert_eq!(
        [PortKind::Signal, PortKind::Event].map(|kind| kind.to_string()),
        ["signal", "event"]
    );
}
