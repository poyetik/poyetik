//! Tests of a box's state as one field list: the bytes [`crate::box_state!`] writes for each
//! kind, written here as literals, and every refusal of its reader and writer, at each field.

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;

use super::__box_state::{state_bytes, total};
use super::{
    BoxType, Exact, Field, Flushed, Held, RecordKey, StateError, StateFields, box_record_bytes,
    read_box_record, write_box_record,
};
use crate::{AlgorithmVersion, Binary32, Binary64, Precision, SampleRate};

crate::box_state! {
    /// A state holding one field of every kind, in an order that differs from their widths.
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Every: version 3, domain (every value) {
        /// A binary64 recursive value.
        phase: Binary64 as Flushed,
        /// A held binary32 input.
        held: Binary32 as Held,
        /// A flag.
        on: bool as Exact,
        /// A count.
        count: u32 as Exact,
        /// A held binary64 input.
        sample: Binary64 as Held,
        /// A binary32 recursive value.
        memory: Binary32 as Flushed,
        /// A position.
        position: u64 as Exact,
        /// A signed offset.
        offset: i64 as Exact,
        /// A short code.
        code: u16 as Exact,
        /// A byte.
        byte: u8 as Exact,
    }
}

crate::box_state! {
    /// A state with no field: a box that keeps nothing between blocks.
    #[derive(Debug, PartialEq)]
    struct Nothing: version 1, domain (every value) {}
}

/// The size of [`Every`], counted by hand: 8 + 4 + 1 + 4 + 8 + 4 + 8 + 8 + 2 + 1.
const EVERY_BYTES: usize = 48;

/// A value of [`Every`] whose every field differs from its default and from its neighbors.
fn every() -> Every {
    Every {
        phase: Binary64::from_bits(0x3FD0_0000_0000_0000),
        held: Binary32::from_bits(0x8000_0001),
        on: true,
        count: 0x0102_0304,
        sample: Binary64::from_bits(0xFFF0_0000_0000_0000),
        memory: Binary32::from_bits(0xBF80_0000),
        position: 0x1112_1314_1516_1718,
        offset: -2,
        code: 0xA1A2,
        byte: 0xB1,
    }
}

/// [`every`]'s bytes, written by hand: each field little-endian, in declaration order.
fn every_bytes() -> Vec<u8> {
    let mut bytes = vec![0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xD0, 0x3F];
    bytes.extend([0x01, 0x00, 0x00, 0x80]);
    bytes.extend([0x01]);
    bytes.extend([0x04, 0x03, 0x02, 0x01]);
    bytes.extend([0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xF0, 0xFF]);
    bytes.extend([0x00, 0x00, 0x80, 0xBF]);
    bytes.extend([0x18, 0x17, 0x16, 0x15, 0x14, 0x13, 0x12, 0x11]);
    bytes.extend([0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
    bytes.extend([0xA2, 0xA1]);
    bytes.extend([0xB1]);
    bytes
}

/// The offset of each field of [`Every`] in its bytes, and its width, counted by hand.
const FIELDS: [(&str, usize, usize); 10] = [
    ("phase", 0, 8),
    ("held", 8, 4),
    ("on", 12, 1),
    ("count", 13, 4),
    ("sample", 17, 8),
    ("memory", 25, 4),
    ("position", 29, 8),
    ("offset", 37, 8),
    ("code", 45, 2),
    ("byte", 47, 1),
];

/// `state` written into a buffer of `len` bytes, each first set to 0x5A, and the buffer.
fn written<T: StateFields>(state: &T, len: usize) -> (Result<(), StateError>, Vec<u8>) {
    let mut out = vec![0x5A; len];
    let result = state.write(&mut out);
    (result, out)
}

#[test]
fn writes_each_field_little_endian_in_declaration_order() {
    assert_eq!(Every::BYTES, 48);
    assert_eq!(Every::VERSION.get(), 3);
    let (result, out) = written(&every(), EVERY_BYTES);
    assert_eq!(result, Ok(()));
    assert_eq!(out, every_bytes());
}

#[test]
fn reads_back_the_state_it_wrote_and_writes_back_the_bytes_it_read() {
    let read = Every::read(&every_bytes());
    assert_eq!(read, Ok(every()));
    // The state read is written back, compared by its bytes (finding C55 of the deep review
    // of block 8 part 1).
    let back = read.map(|state| written(&state, EVERY_BYTES));
    assert_eq!(back, Ok((Ok(()), every_bytes())));
}

#[test]
fn keeps_the_sign_of_zeros_and_every_bit_of_the_values_it_accepts() {
    let mut state = every();
    state.phase = Binary64::from_bits(0x8000_0000_0000_0000);
    state.memory = Binary32::from_bits(0x0080_0000);
    state.sample = Binary64::from_bits(0x0000_0000_0000_0001);
    state.held = Binary32::from_bits(0x7F80_0000);
    let (result, out) = written(&state, EVERY_BYTES);
    assert_eq!(result, Ok(()));
    assert_eq!(out.get(0..8), Some(&[0, 0, 0, 0, 0, 0, 0, 0x80][..]));
    assert_eq!(out.get(25..29), Some(&[0x00, 0x00, 0x80, 0x00][..]));
    assert_eq!(out.get(17..25), Some(&[1, 0, 0, 0, 0, 0, 0, 0][..]));
    assert_eq!(out.get(8..12), Some(&[0x00, 0x00, 0x80, 0x7F][..]));
    let read = Every::read(&out).map(|read| {
        (
            read.phase.to_bits(),
            read.memory.to_bits(),
            read.sample.to_bits(),
            read.held.to_bits(),
        )
    });
    assert_eq!(
        read,
        Ok((0x8000_0000_0000_0000, 0x0080_0000, 1, 0x7F80_0000))
    );
}

#[test]
fn keeps_a_zero_of_either_sign_in_each_flushed_field_both_ways() {
    for (phase, memory) in [(0, 0), (0x8000_0000_0000_0000, 0x8000_0000)] {
        let mut state = every();
        state.phase = Binary64::from_bits(phase);
        state.memory = Binary32::from_bits(memory);
        let (result, out) = written(&state, EVERY_BYTES);
        assert_eq!(result, Ok(()), "{phase:#x} {memory:#x}");
        let mut expected = every_bytes();
        if let Some(field) = expected.get_mut(0..8) {
            field.copy_from_slice(&phase.to_le_bytes());
        }
        if let Some(field) = expected.get_mut(25..29) {
            field.copy_from_slice(&memory.to_le_bytes());
        }
        assert_eq!(out, expected, "{phase:#x} {memory:#x}");
        let read = Every::read(&expected).map(|read| (read.phase.to_bits(), read.memory.to_bits()));
        assert_eq!(read, Ok((phase, memory)));
    }
}

#[test]
fn totals_the_sizes_of_its_fields_and_refuses_past_the_largest() {
    // Past `u32::MAX` there is no total, never a saturated one, which a real total of
    // `u32::MAX` would read as (finding C04 of the deep review of block 8 part 1).
    let cases: [(&[u32], Option<u32>); 6] = [
        (&[], Some(0)),
        (&[8, 4, 1], Some(13)),
        (&[u32::MAX], Some(u32::MAX)),
        (&[u32::MAX - 3, 1, 1, 1], Some(u32::MAX)),
        (&[u32::MAX, 1], None),
        (&[u32::MAX - 2, 1, 1, 1, 1], None),
    ];
    for (sizes, bytes) in cases {
        assert_eq!(total(core::hint::black_box(sizes)), bytes, "{sizes:?}");
    }
}

#[test]
fn sizes_a_state_as_its_total_up_to_the_largest() {
    // The size the macro writes is the total itself, up to `u32::MAX` (finding C04 of the deep
    // review of block 8 part 1); past it, the same constant fails to compile (`state_bytes`'s
    // doc test).
    let cases: [(&[u32], u32); 4] = [
        (&[], 0),
        (&[8, 4, 1], 13),
        (&[u32::MAX], u32::MAX),
        (&[u32::MAX - 3, 1, 1, 1], u32::MAX),
    ];
    for (sizes, bytes) in cases {
        assert_eq!(
            state_bytes(core::hint::black_box(sizes)),
            bytes,
            "{sizes:?}"
        );
    }
}

#[test]
#[should_panic(expected = "a state of 4 GiB or more")]
fn refuses_a_state_one_byte_past_the_largest() {
    // The panic the macro's constant turns into a compile error, at run time: never a
    // saturated size (finding C04).
    let _ = state_bytes(core::hint::black_box(&[u32::MAX, 1]));
}

#[test]
#[should_panic(expected = "a state of 4 GiB or more")]
fn refuses_a_state_whose_sizes_overflow_only_in_32_bits() {
    let _ = state_bytes(core::hint::black_box(&[u32::MAX - 2, 1, 1, 1, 1]));
}

#[test]
fn writes_every_nan_of_a_raw_field_as_the_canonical_nan_and_reads_that_one_back() {
    let mut state = every();
    state.sample = Binary64::from_bits(0xFFF8_0000_0000_0123);
    state.held = Binary32::from_bits(0xFF80_0001);
    let (result, out) = written(&state, EVERY_BYTES);
    assert_eq!(result, Ok(()));
    assert_eq!(out.get(17..25), Some(&[0, 0, 0, 0, 0, 0, 0xF8, 0x7F][..]));
    assert_eq!(out.get(8..12), Some(&[0x00, 0x00, 0xC0, 0x7F][..]));
    let read = Every::read(&out).map(|read| (read.sample.to_bits(), read.held.to_bits()));
    assert_eq!(read, Ok((0x7FF8_0000_0000_0000, 0x7FC0_0000)));
}

#[test]
fn refuses_a_nan_other_than_the_canonical_one_in_a_raw_field() {
    let mut bytes = every_bytes();
    if let Some(sample) = bytes.get_mut(17..25) {
        sample.copy_from_slice(&[0x01, 0, 0, 0, 0, 0, 0xF8, 0x7F]);
    }
    assert_eq!(
        Every::read(&bytes),
        Err(StateError::NonCanonicalNan {
            field: "sample",
            bits: super::FloatBits::Binary64(0x7FF8_0000_0000_0001)
        })
    );
    let mut other = every_bytes();
    if let Some(held) = other.get_mut(8..12) {
        held.copy_from_slice(&[0x00, 0x00, 0xC0, 0xFF]);
    }
    assert_eq!(
        Every::read(&other),
        Err(StateError::NonCanonicalNan {
            field: "held",
            bits: super::FloatBits::Binary32(0xFFC0_0000)
        })
    );
}

#[test]
fn refuses_a_subnormal_or_a_non_finite_value_in_a_flushed_field_both_ways() {
    let cases: [(u64, u32, StateError, StateError); 4] = [
        (
            0x0000_0000_0000_0001,
            0x0000_0001,
            StateError::Subnormal {
                field: "phase",
                bits: super::FloatBits::Binary64(1),
            },
            StateError::Subnormal {
                field: "memory",
                bits: super::FloatBits::Binary32(1),
            },
        ),
        (
            0x800F_FFFF_FFFF_FFFF,
            0x807F_FFFF,
            StateError::Subnormal {
                field: "phase",
                bits: super::FloatBits::Binary64(0x800F_FFFF_FFFF_FFFF),
            },
            StateError::Subnormal {
                field: "memory",
                bits: super::FloatBits::Binary32(0x807F_FFFF),
            },
        ),
        (
            0xFFF0_0000_0000_0000,
            0x7F80_0000,
            StateError::NonFinite {
                field: "phase",
                bits: super::FloatBits::Binary64(0xFFF0_0000_0000_0000),
            },
            StateError::NonFinite {
                field: "memory",
                bits: super::FloatBits::Binary32(0x7F80_0000),
            },
        ),
        (
            0x7FF8_0000_0000_0000,
            0x7FC0_0000,
            StateError::NonFinite {
                field: "phase",
                bits: super::FloatBits::Binary64(0x7FF8_0000_0000_0000),
            },
            StateError::NonFinite {
                field: "memory",
                bits: super::FloatBits::Binary32(0x7FC0_0000),
            },
        ),
    ];
    for (phase, memory, phase_error, memory_error) in cases {
        let mut state = every();
        state.phase = Binary64::from_bits(phase);
        assert_eq!(written(&state, EVERY_BYTES).0, Err(phase_error));
        let mut bytes = every_bytes();
        if let Some(field) = bytes.get_mut(0..8) {
            field.copy_from_slice(&phase.to_le_bytes());
        }
        assert_eq!(Every::read(&bytes), Err(phase_error));

        let mut narrow = every();
        narrow.memory = Binary32::from_bits(memory);
        assert_eq!(written(&narrow, EVERY_BYTES).0, Err(memory_error));
        let mut narrow_bytes = every_bytes();
        if let Some(field) = narrow_bytes.get_mut(25..29) {
            field.copy_from_slice(&memory.to_le_bytes());
        }
        assert_eq!(Every::read(&narrow_bytes), Err(memory_error));
    }
}

#[test]
fn writes_a_flag_as_one_byte_0_or_1() {
    for (on, byte) in [(false, 0_u8), (true, 1_u8)] {
        let mut state = every();
        state.on = on;
        let (result, out) = written(&state, EVERY_BYTES);
        assert_eq!(result, Ok(()));
        assert_eq!(out.get(12), Some(&byte), "{on}");
    }
}

#[test]
fn refuses_a_flag_other_than_0_or_1() {
    for (byte, expected) in [
        (0, Ok(false)),
        (1, Ok(true)),
        (
            2,
            Err(StateError::OutOfRange {
                field: "on",
                value: 2,
            }),
        ),
        (
            0xFF,
            Err(StateError::OutOfRange {
                field: "on",
                value: 0xFF,
            }),
        ),
    ] {
        let mut bytes = every_bytes();
        if let Some(on) = bytes.get_mut(12) {
            *on = byte;
        }
        assert_eq!(Every::read(&bytes).map(|read| read.on), expected);
    }
}

#[test]
fn refuses_bytes_that_end_inside_each_field_naming_it() {
    let bytes = every_bytes();
    for (field, offset, width) in FIELDS {
        for len in offset..offset + width {
            assert_eq!(
                Every::read(bytes.get(..len).unwrap_or_default()),
                Err(StateError::Truncated { field }),
                "{len} bytes"
            );
        }
    }
}

#[test]
fn refuses_bytes_past_the_last_field() {
    for (extra, count) in [(1, 1_u64), (2, 2), (8, 8)] {
        let mut bytes = every_bytes();
        bytes.extend(core::iter::repeat_n(0, extra));
        assert_eq!(
            Every::read(&bytes),
            Err(StateError::Trailing { extra: count })
        );
    }
    assert_eq!(Nothing::read(&[0]), Err(StateError::Trailing { extra: 1 }));
    // A refused field before the bytes past the last one: the field, met first (finding L1
    // of the light review of the fixes of block 8 part 1).
    let mut bytes = every_bytes();
    if let Some(on) = bytes.get_mut(12) {
        *on = 2;
    }
    bytes.push(0);
    assert_eq!(
        Every::read(&bytes),
        Err(StateError::OutOfRange {
            field: "on",
            value: 2
        })
    );
}

#[test]
fn writes_only_into_a_buffer_of_its_exact_size_and_leaves_any_other_untouched() {
    for len in [0, 1, EVERY_BYTES - 1, EVERY_BYTES + 1, 2 * EVERY_BYTES] {
        let (result, out) = written(&every(), len);
        assert_eq!(
            result,
            Err(StateError::OtherSize {
                given: u64::try_from(len).unwrap_or(0),
                exact: 48
            })
        );
        assert_eq!(out, vec![0x5A; len]);
    }
}

#[test]
fn leaves_the_buffer_untouched_when_a_later_field_is_refused() {
    let mut state = every();
    state.memory = Binary32::from_bits(1);
    let (result, out) = written(&state, EVERY_BYTES);
    assert_eq!(
        result,
        Err(StateError::Subnormal {
            field: "memory",
            bits: super::FloatBits::Binary32(1)
        })
    );
    assert_eq!(out, vec![0x5A; EVERY_BYTES]);
}

/// [`every`] with one flushed field holding a value its kind refuses, and that refusal: a
/// subnormal and a non-finite value in each width.
fn refused_values() -> [(Every, StateError); 4] {
    let mut phase_subnormal = every();
    phase_subnormal.phase = Binary64::from_bits(1);
    let mut phase_infinite = every();
    phase_infinite.phase = Binary64::from_bits(0x7FF0_0000_0000_0000);
    let mut memory_subnormal = every();
    memory_subnormal.memory = Binary32::from_bits(0x8000_0001);
    let mut memory_infinite = every();
    memory_infinite.memory = Binary32::from_bits(0xFF80_0000);
    [
        (
            phase_subnormal,
            StateError::Subnormal {
                field: "phase",
                bits: super::FloatBits::Binary64(1),
            },
        ),
        (
            phase_infinite,
            StateError::NonFinite {
                field: "phase",
                bits: super::FloatBits::Binary64(0x7FF0_0000_0000_0000),
            },
        ),
        (
            memory_subnormal,
            StateError::Subnormal {
                field: "memory",
                bits: super::FloatBits::Binary32(0x8000_0001),
            },
        ),
        (
            memory_infinite,
            StateError::NonFinite {
                field: "memory",
                bits: super::FloatBits::Binary32(0xFF80_0000),
            },
        ),
    ]
}

#[test]
fn writes_and_reads_a_state_of_no_field_as_no_bytes() {
    assert_eq!(Nothing::BYTES, 0);
    assert_eq!(written(&Nothing {}, 0), (Ok(()), Vec::new()));
    assert_eq!(Nothing::read(&[]), Ok(Nothing {}));
}

/// Each refusal of a state, with the code it is numbered by and the words it says.
const REFUSALS: [(StateError, u8, &str); 20] = [
    (
        StateError::Truncated { field: "phase" },
        2,
        "the bytes end inside field `phase`",
    ),
    (
        StateError::Trailing { extra: 3 },
        3,
        "the state has 3 bytes past its last field",
    ),
    (
        StateError::OtherSize {
            given: 7,
            exact: 48,
        },
        10,
        "7 bytes where exactly 48 are written",
    ),
    (
        StateError::OutOfRange {
            field: "on",
            value: 2,
        },
        11,
        "field `on` holds 2, out of its range",
    ),
    (
        StateError::NonCanonicalNan {
            field: "sample",
            bits: super::FloatBits::Binary64(0x7FF8_0000_0000_0001),
        },
        12,
        "field `sample` holds a NaN other than the canonical one (0x7FF8000000000001)",
    ),
    (
        StateError::Subnormal {
            field: "phase",
            bits: super::FloatBits::Binary64(1),
        },
        13,
        "field `phase` holds a subnormal number (0x0000000000000001)",
    ),
    (
        StateError::NonFinite {
            field: "memory",
            bits: super::FloatBits::Binary32(0x7F80_0000),
        },
        14,
        "field `memory` holds a value that is not finite (0x7F800000)",
    ),
    (
        StateError::TooLarge,
        15,
        "the record's size passes 4,294,967,295 bytes",
    ),
    (
        StateError::OtherMode {
            given: 1,
            expected: 0,
        },
        16,
        "the record is of arithmetic mode 0x0000000000000001, not 0x0000000000000000",
    ),
    (
        StateError::DeclaredSize {
            given: 47,
            exact: 48,
        },
        17,
        "the record declares a state of 47 bytes, not 48",
    ),
    (
        StateError::OutOfDomain { field: "count" },
        18,
        "field `count` holds a value outside its state's domain",
    ),
    (
        StateError::RecordFormat { format: 2 },
        4,
        "the record is of format 2, which this engine does not read",
    ),
    (
        StateError::OtherBoxType {
            cause: crate::state::BoxTypeMismatch::Kind {
                given: 1,
                expected: 0,
            },
        },
        5,
        "the record is of another box type: of kind 1, not 0 (0 a built-in box type, 1 a module)",
    ),
    (
        StateError::OtherBoxType {
            cause: crate::state::BoxTypeMismatch::NameLength {
                given: 5,
                expected: 6,
            },
        },
        5,
        "the record is of another box type: named in 5 bytes, not 6",
    ),
    (
        StateError::OtherBoxType {
            cause: crate::state::BoxTypeMismatch::Name,
        },
        5,
        "the record is of another box type: of another name",
    ),
    (
        StateError::OtherBoxType {
            cause: crate::state::BoxTypeMismatch::Hash,
        },
        5,
        "the record is of another box type: of another module's hash",
    ),
    (
        StateError::OtherAlgorithm {
            given: 8,
            expected: 7,
        },
        6,
        "the record is of algorithm version 8, not 7",
    ),
    (
        StateError::StateVersion {
            given: 4,
            supported: 3,
        },
        7,
        "the record holds state version 4, not 3",
    ),
    (
        StateError::OtherPrecision {
            given: 64,
            expected: 32,
        },
        8,
        "the record's samples are of 64 bits, not 32",
    ),
    (
        StateError::OtherRate {
            given: 48_000,
            expected: 44_100,
        },
        9,
        "the record is at 48000 Hz, not 44100 Hz",
    ),
];

#[test]
fn numbers_each_refusal_by_its_code_and_says_it_in_words() {
    for (error, code, words) in REFUSALS {
        assert_eq!(error.code(), code);
        assert_eq!(alloc::format!("{error}"), words);
    }
}

/// The algorithm version the records below are keyed on, 7: no default.
const ALGORITHM: AlgorithmVersion = AlgorithmVersion::FIRST
    .next()
    .next()
    .next()
    .next()
    .next()
    .next();

/// The module hash the records below are keyed on: the bytes 0xC0 to 0xDF.
const HASH: [u8; 32] = [
    0xC0, 0xC1, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xCB, 0xCC, 0xCD, 0xCE, 0xCF,
    0xD0, 0xD1, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xDB, 0xDC, 0xDD, 0xDE, 0xDF,
];

/// The key of a built-in box type `every~`, algorithm 7, in binary32 at 44.1 kHz: no field
/// at its default.
fn built_in() -> RecordKey<'static> {
    RecordKey {
        box_type: BoxType::BuiltIn("every~"),
        algorithm: ALGORITHM,
        precision: Precision::Binary32,
        // 44.1 kHz, which no fallback is: the header bytes would show 48 kHz.
        rate: SampleRate::new(44_100).unwrap_or(SampleRate::HZ_48000),
    }
}

/// The key of a module box type of hash [`HASH`], otherwise [`built_in`]'s.
fn module() -> RecordKey<'static> {
    RecordKey {
        box_type: BoxType::Module(&HASH),
        ..built_in()
    }
}

/// [`built_in`]'s record of [`every`], written by hand: its header, then its state.
fn built_in_bytes() -> Vec<u8> {
    let mut bytes = vec![0x01, 0x00, 0x00];
    bytes.extend([0x06, 0x00, 0x00, 0x00]);
    bytes.extend(*b"every~");
    bytes.extend(header_tail());
    bytes.extend(every_bytes());
    bytes
}

/// [`module`]'s record of [`every`], written by hand.
fn module_bytes() -> Vec<u8> {
    let mut bytes = vec![0x01, 0x00, 0x01];
    bytes.extend(HASH);
    bytes.extend(header_tail());
    bytes.extend(every_bytes());
    bytes
}

/// The header's fields after its box type, written by hand: algorithm 7, state version 3,
/// 32 bits, this build's arithmetic mode ([`mode_bytes`]), 44,100 Hz (0xAC44), a state of
/// 48 bytes.
fn header_tail() -> Vec<u8> {
    let mut tail = vec![0x07, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x20];
    tail.extend(mode_bytes());
    tail.extend([0x44, 0xAC, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00]);
    tail
}

/// The bytes of this build's arithmetic mode in a record, written as literals apart from the
/// code: the strict mode's flags, none, in a strict build, and the fused multiply-add flag,
/// 1, in xtask's fused test build, so that the vectors follow the build that runs them.
fn mode_bytes() -> [u8; 8] {
    if cfg!(poyetik_math = "fused") {
        [1, 0, 0, 0, 0, 0, 0, 0]
    } else {
        [0; 8]
    }
}

/// Each header field of [`built_in_bytes`] with its offset and width, counted by hand: the
/// name's length and bytes are one field.
const BUILT_IN_HEADER: [(&str, usize, usize); 9] = [
    ("record format", 0, 2),
    ("box type", 2, 1),
    ("box type name", 3, 10),
    ("algorithm version", 13, 4),
    ("state version", 17, 4),
    ("sample precision", 21, 1),
    ("arithmetic mode", 22, 8),
    ("sample rate", 30, 4),
    ("state size", 34, 4),
];

/// Each header field of [`module_bytes`] with its offset and width, counted by hand.
const MODULE_HEADER: [(&str, usize, usize); 9] = [
    ("record format", 0, 2),
    ("box type", 2, 1),
    ("box type hash", 3, 32),
    ("algorithm version", 35, 4),
    ("state version", 39, 4),
    ("sample precision", 43, 1),
    ("arithmetic mode", 44, 8),
    ("sample rate", 52, 4),
    ("state size", 56, 4),
];

/// The width of the field `field` of `table`, none if the table has no such field.
fn width_of(table: &[(&str, usize, usize)], field: &str) -> Option<core::ops::Range<usize>> {
    table
        .iter()
        .find(|(name, _, _)| *name == field)
        .map(|&(_, at, width)| at..at.saturating_add(width))
}

/// A header field's row of a table: its name, its offset and its width, in bytes.
type Row = (&'static str, usize, usize);

/// Whether `table`'s fields tile `len` bytes: each of some width, each starting where the one
/// before it ends, the first at 0 and the last ending at `len`.
fn tiles(table: &[Row], len: usize) -> bool {
    let mut end = 0_usize;
    for &(_, at, width) in table {
        if at != end || width == 0 {
            return false;
        }
        end = at.saturating_add(width);
    }
    end == len
}

#[test]
fn counts_each_header_field_so_that_the_fields_tile_the_header() {
    // Each table runs from the record's first byte to its state's, every field starting
    // where the one before it ends, so that no byte of a header is left out of the tests
    // that sweep its fields (finding C39 of the deep review of block 8 part 1). The header's
    // length is the hand-written record's less its state's.
    for (table, bytes) in [
        (BUILT_IN_HEADER, built_in_bytes()),
        (MODULE_HEADER, module_bytes()),
    ] {
        assert!(tiles(
            &table,
            bytes.len().saturating_sub(every_bytes().len())
        ));
    }
    // The tables the check refuses: a field of no width, a gap, an overlap, a table short of
    // the header and one past it (finding L6 of the light review of the fixes of block 8
    // part 1).
    let refused: [(&[Row], usize); 5] = [
        (&[("a", 0, 2), ("b", 2, 0), ("c", 2, 2)], 4),
        (&[("a", 0, 2), ("b", 3, 1)], 4),
        (&[("a", 0, 3), ("b", 2, 2)], 4),
        (&[("a", 0, 2), ("b", 2, 1)], 4),
        (&[("a", 0, 2), ("b", 2, 3)], 4),
    ];
    for (table, len) in refused {
        assert!(!tiles(table, len), "{table:?}");
    }
    assert!(tiles(&[("a", 0, 2), ("b", 2, 2)], 4));
}

#[test]
fn sizes_a_record_by_its_header_at_every_name_length() {
    // The header is 32 bytes and the name for a built-in box type, 60 for a module, from
    // the fields' widths of the tables above (2, 1, 4 for the name's length, 4, 4, 1, 8, 4,
    // 4; the hash's 32 in place of the name's length and bytes): every length from none to
    // past the vectors' (finding C33).
    for len in 0_usize..=40 {
        let name: alloc::string::String = core::iter::repeat_n('x', len).collect();
        let key = RecordKey {
            box_type: BoxType::BuiltIn(&name),
            ..built_in()
        };
        let expected = u32::try_from(32 + len + every_bytes().len()).unwrap_or(0);
        assert_eq!(box_record_bytes::<Every>(&key), Some(expected), "{len}");
        let mut out = vec![0x5A; size_usize(expected)];
        assert_eq!(write_box_record(&every(), &key, &mut out), Ok(()), "{len}");
        // The bytes as written by hand, as `built_in_bytes` is, for this name (finding L6 of
        // the light review of the fixes of block 8 part 1).
        let mut by_hand = vec![0x01, 0x00, 0x00];
        by_hand.extend(u32::try_from(len).unwrap_or(u32::MAX).to_le_bytes());
        by_hand.extend(name.bytes());
        by_hand.extend(header_tail());
        by_hand.extend(every_bytes());
        assert_eq!(out, by_hand, "{len}");
        assert_eq!(read_box_record::<Every>(&out, &key), Ok(every()), "{len}");
    }
    let expected = u32::try_from(60 + every_bytes().len()).unwrap_or(0);
    assert_eq!(box_record_bytes::<Every>(&module()), Some(expected));
}

#[test]
fn keys_a_record_on_the_box_type_algorithm_precision_and_rate_it_is_given() {
    let rate = built_in().rate;
    assert_eq!(
        RecordKey::of(
            BoxType::BuiltIn("every~"),
            ALGORITHM,
            Precision::Binary32,
            rate
        ),
        built_in()
    );
    assert_eq!(
        RecordKey::of(BoxType::Module(&HASH), ALGORITHM, Precision::Binary32, rate),
        module()
    );
}

/// A box type with no inlet, outlet or parameter: what [`RecordKey::of_spec`] reads of a
/// spec is only its name and algorithm version.
#[derive(Debug)]
struct Kept;
impl<S: crate::Sample, const N: usize> crate::Object<S, N> for Kept {
    fn process(&mut self, _inputs: &[crate::Block<S, N>], _outputs: &mut [crate::Block<S, N>]) {}
}
impl crate::Create<0> for Kept {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [crate::ParamSpec; 0] = &[];

    fn create<S: crate::Sample, const N: usize>(
        _rate: SampleRate,
        _: crate::Values<0>,
    ) -> impl crate::Driven<S, N, 0> + 'static {
        Self
    }
}

/// The spec of `every~` at [`ALGORITHM`]: the box type [`built_in`] keys.
const EVERY: crate::ObjectSpec =
    crate::ObjectSpec::new::<Kept, 0>("every~", "kept", &[], &[], &[], ALGORITHM);

/// [`EVERY`] named `other~`, a name of the same length.
const OTHER_NAME: crate::ObjectSpec =
    crate::ObjectSpec::new::<Kept, 0>("other~", "kept", &[], &[], &[], ALGORITHM);

/// [`EVERY`] at algorithm 8.
const OTHER_ALGORITHM: crate::ObjectSpec =
    crate::ObjectSpec::new::<Kept, 0>("every~", "kept", &[], &[], &[], ALGORITHM.next());

#[test]
fn keys_a_built_in_record_by_its_spec_at_both_precisions() {
    // The key of a built-in box type comes from its spec and the sample type: its name, its
    // algorithm and its precision (finding C15 of the deep review of block 8 part 1), held
    // here by audio-core's own tests, against the literal record of `every~`.
    let rate = built_in().rate;
    assert_eq!(RecordKey::of_spec::<Binary32>(&EVERY, rate), built_in());
    assert_eq!(
        RecordKey::of_spec::<Binary64>(&EVERY, rate),
        RecordKey {
            precision: Precision::Binary64,
            ..built_in()
        }
    );
    let mut out = vec![0x5A; built_in_bytes().len()];
    assert_eq!(
        write_box_record(
            &every(),
            &RecordKey::of_spec::<Binary32>(&EVERY, rate),
            &mut out
        ),
        Ok(())
    );
    assert_eq!(out, built_in_bytes());
    assert_eq!(
        read_box_record::<Every>(
            &built_in_bytes(),
            &RecordKey::of_spec::<Binary32>(&OTHER_NAME, rate)
        ),
        Err(StateError::OtherBoxType {
            cause: crate::state::BoxTypeMismatch::Name
        })
    );
    assert_eq!(
        read_box_record::<Every>(
            &built_in_bytes(),
            &RecordKey::of_spec::<Binary32>(&OTHER_ALGORITHM, rate)
        ),
        Err(StateError::OtherAlgorithm {
            given: 7,
            expected: 8
        })
    );
}

#[test]
fn writes_a_record_as_its_header_then_its_state() {
    for (key, bytes, size) in [
        (built_in(), built_in_bytes(), 86),
        (module(), module_bytes(), 108),
    ] {
        assert_eq!(box_record_bytes::<Every>(&key), Some(size));
        assert_eq!(bytes.len(), size_usize(size));
        let mut out = vec![0x5A; bytes.len()];
        assert_eq!(write_box_record(&every(), &key, &mut out), Ok(()));
        assert_eq!(out, bytes);
    }
}

/// `size` as a `usize`, for a length compared with a buffer's.
fn size_usize(size: u32) -> usize {
    usize::try_from(size).unwrap_or(usize::MAX)
}

#[test]
fn reads_back_the_record_it_wrote_under_its_own_key() {
    for (key, bytes) in [(built_in(), built_in_bytes()), (module(), module_bytes())] {
        assert_eq!(read_box_record::<Every>(&bytes, &key), Ok(every()));
    }
    let mut record = vec![
        0x01, 0x00, 0x01, 0xC0, 0xC1, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xCB,
        0xCC, 0xCD, 0xCE, 0xCF, 0xD0, 0xD1, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA,
        0xDB, 0xDC, 0xDD, 0xDE, 0xDF, 0x07, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x20,
    ];
    record.extend(mode_bytes());
    record.extend([0x44, 0xAC, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    let nothing = read_box_record::<Nothing>(&record, &module());
    assert_eq!(nothing, Ok(Nothing {}));
}

/// Each header field of the built-in vector patched to differ from its key, in the reader's
/// order, with the refusal it gives: the one table of the header's faults, alone and crossed.
fn header_faults() -> Vec<(usize, Vec<u8>, StateError)> {
    let faults: [(usize, &[u8], StateError); 10] = [
        (0, &[0x02, 0x00], StateError::RecordFormat { format: 2 }),
        (0, &[0x00, 0x01], StateError::RecordFormat { format: 256 }),
        (
            2,
            &[0x01],
            StateError::OtherBoxType {
                cause: crate::state::BoxTypeMismatch::Kind {
                    given: 1,
                    expected: 0,
                },
            },
        ),
        (
            2,
            &[0x02],
            StateError::OutOfRange {
                field: "box type",
                value: 2,
            },
        ),
        (
            3,
            &[0x05],
            StateError::OtherBoxType {
                cause: crate::state::BoxTypeMismatch::NameLength {
                    given: 5,
                    expected: 6,
                },
            },
        ),
        (
            12,
            b"!",
            StateError::OtherBoxType {
                cause: crate::state::BoxTypeMismatch::Name,
            },
        ),
        (
            13,
            &[0x08],
            StateError::OtherAlgorithm {
                given: 8,
                expected: 7,
            },
        ),
        (
            17,
            &[0x04],
            StateError::StateVersion {
                given: 4,
                supported: 3,
            },
        ),
        (
            30,
            &[0x80, 0xBB],
            StateError::OtherRate {
                given: 48_000,
                expected: 44_100,
            },
        ),
        (
            34,
            &[0x2F],
            StateError::DeclaredSize {
                given: 47,
                exact: 48,
            },
        ),
    ];
    let mode = u64::from_le_bytes(mode_bytes());
    let mut all: Vec<_> = faults
        .into_iter()
        .map(|(at, patch, error)| (at, patch.to_vec(), error))
        .collect();
    all.insert(
        8,
        (
            21,
            vec![0x40],
            StateError::OtherPrecision {
                given: 64,
                expected: 32,
            },
        ),
    );
    all.insert(
        9,
        (
            22,
            (mode ^ 1).to_le_bytes().to_vec(),
            StateError::OtherMode {
                given: mode ^ 1,
                expected: mode,
            },
        ),
    );
    all
}

#[test]
fn refuses_each_header_field_that_differs_from_its_key_with_its_error() {
    let cases = header_faults();
    for (at, patch, error) in cases {
        let mut bytes = built_in_bytes();
        if let Some(field) = bytes.get_mut(at..at.saturating_add(patch.len())) {
            field.copy_from_slice(&patch);
        }
        assert_eq!(
            read_box_record::<Every>(&bytes, &built_in()),
            Err(error),
            "{at}"
        );
    }
    for precision in [0x00, 0x40, 0xFF] {
        let mut bytes = built_in_bytes();
        if let Some(field) = bytes.get_mut(21) {
            *field = precision;
        }
        assert_eq!(
            read_box_record::<Every>(&bytes, &built_in()),
            Err(StateError::OtherPrecision {
                given: precision,
                expected: 32
            })
        );
    }
    // A record of another arithmetic mode, each of its eight bytes in turn (finding C14 of
    // the deep review of block 8 part 1).
    for at in 22..30 {
        let mut bytes = built_in_bytes();
        if let Some(byte) = bytes.get_mut(at) {
            *byte ^= 0x01;
        }
        let given = u64::from_le_bytes(
            bytes
                .get(22..30)
                .and_then(|mode| <[u8; 8]>::try_from(mode).ok())
                .unwrap_or_default(),
        );
        assert_eq!(
            read_box_record::<Every>(&bytes, &built_in()),
            Err(StateError::OtherMode {
                given,
                expected: u64::from_le_bytes(mode_bytes()),
            }),
            "{at}"
        );
    }
    let wider = RecordKey {
        precision: Precision::Binary64,
        ..built_in()
    };
    assert_eq!(
        read_box_record::<Every>(&built_in_bytes(), &wider),
        Err(StateError::OtherPrecision {
            given: 32,
            expected: 64
        })
    );
}

#[test]
fn tells_a_module_from_a_built_in_box_type_and_one_hash_from_another() {
    assert_eq!(
        read_box_record::<Every>(&module_bytes(), &built_in()),
        Err(StateError::OtherBoxType {
            cause: crate::state::BoxTypeMismatch::Kind {
                given: 1,
                expected: 0
            }
        })
    );
    assert_eq!(
        read_box_record::<Every>(&built_in_bytes(), &module()),
        Err(StateError::OtherBoxType {
            cause: crate::state::BoxTypeMismatch::Kind {
                given: 0,
                expected: 1
            }
        })
    );
    for at in width_of(&MODULE_HEADER, "box type hash").unwrap_or_default() {
        let mut bytes = module_bytes();
        if let Some(byte) = bytes.get_mut(at) {
            *byte ^= 0x01;
        }
        assert_eq!(
            read_box_record::<Every>(&bytes, &module()),
            Err(StateError::OtherBoxType {
                cause: crate::state::BoxTypeMismatch::Hash
            }),
            "{at}"
        );
    }
    let shorter = RecordKey {
        box_type: BoxType::BuiltIn("every"),
        ..built_in()
    };
    assert_eq!(
        read_box_record::<Every>(&built_in_bytes(), &shorter),
        Err(StateError::OtherBoxType {
            cause: crate::state::BoxTypeMismatch::NameLength {
                given: 6,
                expected: 5
            }
        })
    );
}

/// Whether `name` could be a field of a state: a Rust identifier, which
/// [`crate::box_state!`]'s fields are, made of ASCII letters, digits and underscores, not
/// starting with a digit.
fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|rest| rest.is_ascii_alphanumeric() || rest == '_')
}

#[test]
fn names_each_header_field_apart_from_every_field_a_state_can_have() {
    // A truncated record names the field it ends in: a header field's name is never an
    // identifier, so that it cannot read as a state's field (finding C06's class).
    assert!(
        is_identifier("phase"),
        "the control: a state's field is an identifier"
    );
    assert!(
        is_identifier("_1"),
        "the control: an underscore opens an identifier"
    );
    assert!(
        !is_identifier("1st"),
        "the control: a digit does not open one"
    );
    for table in [BUILT_IN_HEADER, MODULE_HEADER] {
        let shared: Vec<&str> = table
            .iter()
            .map(|(field, _, _)| *field)
            .filter(|field| is_identifier(field))
            .collect();
        assert_eq!(shared, Vec::<&str>::new());
        for (at, (field, _, _)) in table.iter().enumerate() {
            let again: Vec<usize> = table
                .iter()
                .enumerate()
                .filter(|(other, (name, _, _))| *other != at && name == field)
                .map(|(other, _)| other)
                .collect();
            assert_eq!(again, Vec::<usize>::new(), "{field}");
        }
    }
}

#[test]
fn refuses_a_record_that_ends_inside_each_header_field_naming_it() {
    let bytes = built_in_bytes();
    for (field, at, width) in BUILT_IN_HEADER {
        for end in at..at.saturating_add(width) {
            let short = bytes.get(..end).unwrap_or_default();
            assert_eq!(
                read_box_record::<Every>(short, &built_in()),
                Err(StateError::Truncated { field }),
                "{field} {end}"
            );
        }
    }
    let hashed = module_bytes();
    for (field, at, width) in MODULE_HEADER {
        for end in at..at.saturating_add(width) {
            let short = hashed.get(..end).unwrap_or_default();
            assert_eq!(
                read_box_record::<Every>(short, &module()),
                Err(StateError::Truncated { field }),
                "{field} {end}"
            );
        }
    }
    let short = built_in_bytes();
    assert_eq!(
        read_box_record::<Every>(short.get(..39).unwrap_or_default(), &built_in()),
        Err(StateError::Truncated { field: "phase" })
    );
}

#[test]
fn refuses_bytes_past_its_state() {
    let mut bytes = built_in_bytes();
    bytes.extend([0x00, 0x00]);
    assert_eq!(
        read_box_record::<Every>(&bytes, &built_in()),
        Err(StateError::Trailing { extra: 2 })
    );
}

#[test]
fn writes_a_record_only_into_its_exact_size_and_leaves_the_buffer_as_it_was_else() {
    for len in [0, 85, 87, 48] {
        let mut out = vec![0x5A; len];
        assert_eq!(
            write_box_record(&every(), &built_in(), &mut out),
            Err(StateError::OtherSize {
                given: u64::try_from(len).unwrap_or(0),
                exact: 86
            })
        );
        assert_eq!(out, vec![0x5A; len]);
    }
    let mut refused = every();
    refused.memory = Binary32::from_bits(1);
    let mut out = vec![0x5A; 86];
    assert_eq!(
        write_box_record(&refused, &built_in(), &mut out),
        Err(StateError::Subnormal {
            field: "memory",
            bits: super::FloatBits::Binary32(1)
        })
    );
    assert_eq!(out, vec![0x5A; 86]);
}

#[test]
fn reads_what_it_writes_at_every_rate_and_precision_of_the_matrix() {
    for rate in crate::tests::rates() {
        for precision in Precision::ALL {
            let key = RecordKey {
                precision,
                rate,
                ..built_in()
            };
            let mut out = vec![0x5A; 86];
            assert_eq!(write_box_record(&every(), &key, &mut out), Ok(()));
            assert_eq!(
                (
                    out.get(21..22).map(<[u8]>::to_vec),
                    out.get(30..34).map(<[u8]>::to_vec)
                ),
                (
                    Some(vec![precision.bits()]),
                    Some(rate.hz().to_le_bytes().to_vec())
                ),
                "{} {precision:?}",
                rate.hz()
            );
            assert_eq!(read_box_record::<Every>(&out, &key), Ok(every()));
        }
    }
}

/// The size of the bytes kind `K` writes for a `T`, against the size it declares, and the
/// size of `T` itself, each in bytes.
fn sizes<K: Field<T>, T>() -> (usize, u32, usize) {
    (size_of::<K::Bytes>(), K::BYTES, size_of::<T>())
}

#[test]
fn declares_the_size_of_the_bytes_each_kind_writes() {
    // Every kind and type the module encodes, sealed (`Field`): each declares the length of
    // its bytes, the width of its type, but a flag, one byte (finding C02 of the deep
    // review of block 8 part 1).
    let all = [
        ("u8", sizes::<Exact, u8>(), 1),
        ("u16", sizes::<Exact, u16>(), 2),
        ("u32", sizes::<Exact, u32>(), 4),
        ("u64", sizes::<Exact, u64>(), 8),
        ("i64", sizes::<Exact, i64>(), 8),
        ("bool", sizes::<Exact, bool>(), 1),
        ("flushed binary64", sizes::<Flushed, Binary64>(), 8),
        ("flushed binary32", sizes::<Flushed, Binary32>(), 4),
        ("held binary64", sizes::<Held, Binary64>(), 8),
        ("held binary32", sizes::<Held, Binary32>(), 4),
    ];
    for (name, (bytes, declared, width), expected) in all {
        assert_eq!(
            (bytes, declared, width),
            (expected, u32::try_from(expected).unwrap_or(0), expected),
            "{name}"
        );
    }
}

#[test]
fn counts_bytes_past_the_last_field_in_64_bits() {
    // A count of trailing bytes is never cut to 32 bits, as a buffer's length is not
    // (finding L3 of the light review of the fixes of block 8 part 1).
    let largest = usize::try_from(u32::MAX).unwrap_or(0);
    for (extra, expected) in [
        (1, 1_u64),
        (largest, u64::from(u32::MAX)),
        (largest + 1, 1_u64 << 32_u32),
        (1_usize << 33_u32, 1_u64 << 33_u32),
    ] {
        assert_eq!(
            super::trailing(extra),
            StateError::Trailing { extra: expected },
            "{extra}"
        );
    }
}

#[test]
fn compares_a_buffer_s_length_with_a_size_in_64_bits() {
    // A buffer's length is never cut to the size's 32 bits: one of `u32::MAX` bytes is of
    // a size of `u32::MAX`, one byte more is not, and no size (past 32 bits) is refused as
    // such whatever the buffer (finding C04).
    let largest = usize::try_from(u32::MAX).unwrap_or(0);
    let cases = [
        (largest, Some(u32::MAX), Ok(())),
        (
            largest + 1,
            Some(u32::MAX),
            Err(StateError::OtherSize {
                given: 1_u64 << 32_u32,
                exact: u32::MAX,
            }),
        ),
        (
            1_usize << 33_u32,
            Some(0),
            Err(StateError::OtherSize {
                given: 1_u64 << 33_u32,
                exact: 0,
            }),
        ),
        (largest, None, Err(StateError::TooLarge)),
        (0, None, Err(StateError::TooLarge)),
        (0, Some(0), Ok(())),
    ];
    for (given, exact, expected) in cases {
        assert_eq!(
            super::exact_size(given, exact),
            expected,
            "{given} {exact:?}"
        );
    }
}

#[test]
fn writes_a_state_s_fields_only_into_their_own_length() {
    // The length is the fields' own: shorter or longer buffers are refused and left as they
    // were, their every byte unlike the fields' (finding C10 of the deep review of block 8
    // part 1).
    for len in [0, 1, 2, 4] {
        let mut out = vec![0x5A; len];
        assert_eq!(
            super::__box_state::write_record(&mut out, &[&[1, 2], &[3]]),
            Err(StateError::OtherSize {
                given: u64::try_from(len).unwrap_or(0),
                exact: 3,
            }),
            "{len}"
        );
        assert_eq!(out, vec![0x5A; len]);
    }
    let mut out = vec![0x5A; 3];
    assert_eq!(
        super::__box_state::write_record(&mut out, &[&[1, 2], &[3]]),
        Ok(())
    );
    assert_eq!(out, [1, 2, 3]);
}

#[test]
fn writes_a_built_in_name_s_length_up_to_32_bits_and_none_past() {
    let cases: [(u64, Option<[u8; 4]>); 5] = [
        (0, Some([0, 0, 0, 0])),
        (10, Some([10, 0, 0, 0])),
        (0xFFFF_FFFE, Some([0xFE, 0xFF, 0xFF, 0xFF])),
        (0xFFFF_FFFF, Some([0xFF, 0xFF, 0xFF, 0xFF])),
        (0x1_0000_0000, None),
    ];
    for (bytes, written) in cases {
        assert_eq!(super::name_length(bytes), written, "{bytes:#x}");
    }
    assert_eq!(super::name_length(u64::MAX), None);
}

#[test]
fn sizes_no_record_past_32_bits() {
    // A header and a state whose sum passes `u32::MAX` have no size, one that reaches it
    // exactly has: the header's own bytes, from the built-in vector (finding C04).
    let header = super::Header::of::<Every>(&built_in()).map(|header| {
        let len = u32::try_from(built_in_bytes().len() - every_bytes().len()).unwrap_or(0);
        (
            header.record_bytes(u32::MAX - len),
            header.record_bytes(u32::MAX - len + 1),
        )
    });
    assert_eq!(header, Some((Some(u32::MAX), None)));
}

crate::box_state! {
    /// A state at the largest version, which its record's 32 bits hold.
    struct Latest: version 4_294_967_295, domain (every value) {}
}

#[test]
fn writes_and_reads_a_record_at_the_largest_state_version() {
    // The version's edge: `u32::MAX`, written as its four bytes and read back under it, a
    // record of the version below refused (finding C11 of the deep review of block 8 part 1).
    assert_eq!(Latest::VERSION.get(), u32::MAX);
    let size = box_record_bytes::<Latest>(&built_in()).unwrap_or(0);
    let mut out = vec![0x5A; usize::try_from(size).unwrap_or(0)];
    assert_eq!(write_box_record(&Latest {}, &built_in(), &mut out), Ok(()));
    assert_eq!(out.get(17..21), Some(&[0xFF, 0xFF, 0xFF, 0xFF][..]));
    assert_eq!(
        read_box_record::<Latest>(&out, &built_in()).map(|_| ()),
        Ok(())
    );
    if let Some(byte) = out.get_mut(17) {
        *byte = 0xFE;
    }
    assert_eq!(
        read_box_record::<Latest>(&out, &built_in()).map(|_| ()),
        Err(StateError::StateVersion {
            given: u32::MAX - 1,
            supported: u32::MAX,
        })
    );
}

#[test]
fn refuses_with_a_standard_error_of_no_underlying_cause() {
    // As the crate's other error types that implement it (finding C32 of the deep review of
    // block 8 part 1); `Breach` and `BoxTypeMismatch` do not.
    let error: &dyn core::error::Error = &StateError::TooLarge;
    assert!(error.source().is_none(), "{error}");
    assert_eq!(
        alloc::string::ToString::to_string(error),
        "the record's size passes 4,294,967,295 bytes"
    );
}

#[test]
fn prints_each_float_s_bits_at_its_own_width() {
    use crate::state::FloatBits;
    // A binary32's eight hex digits, a binary64's sixteen (finding C48 of the deep review of
    // block 8 part 1).
    let cases = [
        (FloatBits::Binary32(0x7F80_0000), "0x7F800000"),
        (FloatBits::Binary32(1), "0x00000001"),
        (
            FloatBits::Binary64(0x7FF0_0000_0000_0000),
            "0x7FF0000000000000",
        ),
        (FloatBits::Binary64(1), "0x0000000000000001"),
    ];
    for (bits, words) in cases {
        assert_eq!(alloc::format!("{bits}"), words);
    }
}

/// What a held field's value is read back as, written apart from the code: its own bits, but
/// a NaN, of any sign and payload, which comes back as the canonical NaN of its width
/// (`spec/box-contract.md`, section 3; decision 14's one exception to a state restored bit for
/// bit).
fn held_as(bits: u64, exponent: u64, fraction: u64, canonical: u64) -> u64 {
    if bits & exponent == exponent && bits & fraction != 0 {
        canonical
    } else {
        bits
    }
}

/// The special values of one width crossed with both signs, generated from its layout: the
/// zeros, the smallest and largest subnormals, the smallest normal, one, the largest finite
/// value, the infinity, the quiet and signaling NaNs at their smallest and largest payloads.
fn held_specials(exponent: u64, fraction: u64) -> Vec<u64> {
    let quiet = (fraction >> 1).saturating_add(1);
    let magnitudes = [
        0,
        1,
        fraction,
        fraction.saturating_add(1),
        (exponent >> 1_u32) & exponent,
        exponent.saturating_sub(1),
        exponent,
        exponent | quiet,
        exponent | fraction,
        exponent | 1,
        exponent | quiet.saturating_sub(1),
    ];
    let sign = (exponent | fraction).saturating_add(1);
    magnitudes
        .iter()
        .flat_map(|&magnitude| [magnitude, magnitude | sign])
        .collect()
}

/// Whether `round_trip`, a held value written and read back, keeps every special value of
/// both widths as [`held_as`] says, and reaches the NaN regime: the law, which its cheat must
/// fail.
fn keeps_the_held_exception(round_trip: impl Fn(Every) -> Option<Every>) -> bool {
    let mut nans = 0_u32;
    let mut kept = true;
    for (narrow, wide) in held_specials(0x7F80_0000, 0x007F_FFFF)
        .into_iter()
        .zip(held_specials(0x7FF0_0000_0000_0000, 0x000F_FFFF_FFFF_FFFF))
    {
        let narrow = u32::try_from(narrow).unwrap_or(u32::MAX);
        let mut state = every();
        state.held = Binary32::from_bits(narrow);
        state.sample = Binary64::from_bits(wide);
        let Some(back) = round_trip(state) else {
            return false;
        };
        let expected_narrow = held_as(u64::from(narrow), 0x7F80_0000, 0x007F_FFFF, 0x7FC0_0000);
        let expected_wide = held_as(
            wide,
            0x7FF0_0000_0000_0000,
            0x000F_FFFF_FFFF_FFFF,
            0x7FF8_0000_0000_0000,
        );
        let exponent = 0x7FF0_0000_0000_0000_u64;
        if wide & exponent == exponent && wide & 0x000F_FFFF_FFFF_FFFF != 0 {
            nans = nans.saturating_add(1);
        }
        kept &= u64::from(back.held.to_bits()) == expected_narrow
            && back.sample.to_bits() == expected_wide;
    }
    kept && nans == 8
}

#[test]
fn restores_every_held_special_value_by_its_bits_but_a_nan_canonical() {
    // Decision 14's one exception to a state restored bit for bit, held over the special
    // values of both widths, its control counting the NaNs it crossed (finding C16 of the
    // deep review of block 8 part 1).
    assert!(keeps_the_held_exception(|state| {
        let (result, bytes) = written(&state, EVERY_BYTES);
        result.ok()?;
        Every::read(&bytes).ok()
    }));
    // The cheat: a held kind that kept a NaN's payload, as decision 14 would need without the
    // exception, fails the law.
    assert!(!keeps_the_held_exception(Some));
}

/// One float width's layout, written apart from the code: its exponent and fraction masks,
/// its canonical NaN and its size in bytes.
#[derive(Clone, Copy)]
struct Width {
    /// The exponent's bits.
    exponent: u64,
    /// The fraction's bits.
    fraction: u64,
    /// The canonical NaN, positive and quiet with no payload.
    canonical: u64,
    /// Its bytes.
    bytes: usize,
}

/// The binary32 layout.
const NARROW: Width = Width {
    exponent: 0x7F80_0000,
    fraction: 0x007F_FFFF,
    canonical: 0x7FC0_0000,
    bytes: 4,
};

/// The binary64 layout.
const WIDE: Width = Width {
    exponent: 0x7FF0_0000_0000_0000,
    fraction: 0x000F_FFFF_FFFF_FFFF,
    canonical: 0x7FF8_0000_0000_0000,
    bytes: 8,
};

/// What reading the bits `bits` of the field `field` of `width` gives, by an independent
/// classifier:
/// a flushed field accepts zero and the normal numbers, refusing a subnormal and a non-finite
/// value; a held field accepts every value but a NaN other than the canonical one.
fn read_as(width: Width, flushed: bool, bits: u64, field: &'static str) -> Result<u64, StateError> {
    let exponent = bits & width.exponent;
    let fraction = bits & width.fraction;
    let given = |raw: u64| {
        if width.bytes == 4 {
            super::FloatBits::Binary32(u32::try_from(raw).unwrap_or(u32::MAX))
        } else {
            super::FloatBits::Binary64(raw)
        }
    };
    if flushed && exponent == width.exponent {
        Err(StateError::NonFinite {
            field,
            bits: given(bits),
        })
    } else if flushed && exponent == 0 && fraction != 0 {
        Err(StateError::Subnormal {
            field,
            bits: given(bits),
        })
    } else if !flushed && exponent == width.exponent && fraction != 0 && bits != width.canonical {
        Err(StateError::NonCanonicalNan {
            field,
            bits: given(bits),
        })
    } else {
        Ok(bits)
    }
}

/// What writing a value of bits `bits` gives, by the same classifier: a flushed field writes
/// what it reads, refusing what it refuses; a held field writes every value, a NaN as the
/// canonical NaN.
fn written_as(width: Width, flushed: bool, bits: u64) -> Result<u64, StateError> {
    if flushed {
        read_as(width, true, bits, "field")
    } else {
        Ok(held_as(
            bits,
            width.exponent,
            width.fraction,
            width.canonical,
        ))
    }
}

/// The patterns a kind's law draws for `width`: the special values of both signs, the
/// edges of every seventeenth exponent of both signs, and seeded draws of every bit.
fn patterns(width: Width) -> Vec<u64> {
    let sign = (width.exponent | width.fraction).saturating_add(1);
    let mask = sign | width.exponent | width.fraction;
    let mut all = held_specials(width.exponent, width.fraction);
    let step = width.fraction.saturating_add(1).saturating_mul(17);
    let mut exponent = 0_u64;
    while exponent <= width.exponent {
        for edge in [exponent, exponent | width.fraction, exponent | 1] {
            all.extend([edge, edge | sign]);
        }
        exponent = exponent.saturating_add(step);
    }
    let mut draws = crate::tests::splitmix::Draws::new();
    all.extend((0_u32..4096).map(|_| draws.next() & mask));
    // Draws of the two exponents the kinds refuse at, every sign and fraction: zero (the
    // subnormals) and all ones (the infinities and the NaNs), so that each kind's refusals
    // are many, not a handful among random draws.
    for edge in [0, width.exponent] {
        all.extend((0_u32..256).map(|_| (draws.next() & (sign | width.fraction)) | edge));
    }
    all
}

/// Whether the kind `K` reads and writes every pattern of `width` as the classifier says, and
/// re-encodes what it reads to the same bytes, with the count of what it accepted and
/// refused: the law, which a lax kind fails.
fn keeps_its_kind<K: Field<T>, T: Copy>(
    width: Width,
    flushed: bool,
    value_of: fn(u64) -> T,
    bits_of: fn(T) -> u64,
) -> (bool, u32, u32) {
    let (mut kept, mut accepted, mut refused) = (true, 0_u32, 0_u32);
    for bits in patterns(width) {
        let bytes = bits.to_le_bytes();
        let own = bytes.get(..width.bytes).unwrap_or_default();
        let mut reader = super::Reader { rest: own };
        let read = K::read("field", &mut reader);
        let expected = read_as(width, flushed, bits, "field");
        kept &= read
            .as_ref()
            .map(|value| bits_of(*value))
            .map_err(|error| *error)
            == expected;
        if let Ok(value) = &read {
            accepted = accepted.saturating_add(1);
            kept &= K::encode(value, "field").map(|encoded| encoded.as_ref().to_vec())
                == Ok(own.to_vec());
        } else {
            refused = refused.saturating_add(1);
        }
        let written = K::encode(&value_of(bits), "field").map(|encoded| encoded.as_ref().to_vec());
        kept &= written
            == written_as(width, flushed, bits).map(|bits| {
                bits.to_le_bytes()
                    .get(..width.bytes)
                    .unwrap_or_default()
                    .to_vec()
            });
    }
    (kept, accepted, refused)
}

/// A wide value of bits `bits`.
fn wide(bits: u64) -> Binary64 {
    Binary64::from_bits(bits)
}

/// A narrow value of the low bits `bits`.
fn narrow(bits: u64) -> Binary32 {
    Binary32::from_bits(u32::try_from(bits & 0xFFFF_FFFF).unwrap_or(u32::MAX))
}

/// The bits of a wide value.
fn wide_bits(value: Binary64) -> u64 {
    value.to_bits()
}

/// The bits of a narrow value.
fn narrow_bits(value: Binary32) -> u64 {
    u64::from(value.to_bits())
}

#[test]
fn reads_and_writes_each_float_kind_as_an_independent_classifier_says() {
    // Every special value, every exponent's edges and seeded draws, per kind and width,
    // against a classifier written from the layouts alone; each regime reached (findings C26
    // and C27 of the deep review of block 8 part 1).
    let laws = [
        (
            "flushed binary64",
            keeps_its_kind::<Flushed, Binary64>(WIDE, true, wide, wide_bits),
        ),
        (
            "flushed binary32",
            keeps_its_kind::<Flushed, Binary32>(NARROW, true, narrow, narrow_bits),
        ),
        (
            "held binary64",
            keeps_its_kind::<Held, Binary64>(WIDE, false, wide, wide_bits),
        ),
        (
            "held binary32",
            keeps_its_kind::<Held, Binary32>(NARROW, false, narrow, narrow_bits),
        ),
    ];
    for (kind, (kept, accepted, refused)) in laws {
        assert!(kept, "{kind}");
        assert!(
            accepted >= 64 && refused >= 64,
            "{kind}: {accepted} accepted, {refused} refused"
        );
    }
}

/// A held kind that reads a NaN of any payload: the cheat the kinds' law must refuse.
enum LaxHeld {}

impl super::sealed::Sealed<Binary64> for LaxHeld {}

impl Field<Binary64> for LaxHeld {
    const BYTES: u32 = 8;
    type Bytes = [u8; 8];

    fn encode(value: &Binary64, field: &'static str) -> Result<[u8; 8], StateError> {
        <Held as Field<Binary64>>::encode(value, field)
    }

    fn read(field: &'static str, bytes: &mut super::Reader<'_>) -> Result<Binary64, StateError> {
        Ok(Binary64::from_bits(u64::from_le_bytes(bytes.take(field)?)))
    }
}

#[test]
fn refuses_a_held_kind_that_reads_any_nan() {
    assert!(!keeps_its_kind::<LaxHeld, Binary64>(WIDE, false, wide, wide_bits).0);
}

/// One field of [`Every`] as the mixture law draws it: its name, its width in bytes, and its
/// bytes and expected refusal for a draw, `bad` asking for a value its kind refuses.
type Draw = fn(u64, bool) -> (Vec<u8>, Option<StateError>);

/// A float field's draw for `width`: a value its kind refuses when `bad` (a subnormal or a
/// non-finite value when flushed, a NaN other than the canonical one when held), one it
/// accepts otherwise (a normal number, and when held an infinity or the canonical NaN too),
/// the refusal from the classifier ([`read_as`]), never from the code.
fn float_draw(
    width: Width,
    flushed: bool,
    field: &'static str,
    bits: u64,
    bad: bool,
) -> (Vec<u8>, Option<StateError>) {
    let sign = (width.exponent | width.fraction).saturating_add(1);
    let one = (width.exponent >> 1_u32) & width.exponent;
    let (signed, fraction) = (bits & sign, bits & width.fraction);
    let value = match (flushed, bad, bits >> 62_u32) {
        (true, true, 0 | 1) => signed | fraction | 1,
        (true, true, _) => signed | width.exponent | fraction,
        (false, true, _) => signed | width.exponent | fraction | 1,
        (false, false, 0) => width.canonical,
        (false, false, 1) => signed | width.exponent,
        (_, false, _) => signed | one | fraction,
    };
    let refusal = read_as(width, flushed, value, field).err();
    (
        value
            .to_le_bytes()
            .get(..width.bytes)
            .unwrap_or_default()
            .to_vec(),
        refusal,
    )
}

/// [`Every`]'s fields in order, each with its draw.
const EVERY_DRAWS: [(&str, Draw); 10] = [
    ("phase", |bits, bad| {
        float_draw(WIDE, true, "phase", bits, bad)
    }),
    ("held", |bits, bad| {
        float_draw(NARROW, false, "held", bits, bad)
    }),
    ("on", |bits, bad| {
        let value = if bad { 2 | (bits & 0xFF) } else { bits & 1 };
        let byte = u8::try_from(value & 0xFF).unwrap_or(u8::MAX);
        let refusal = (byte > 1).then_some(StateError::OutOfRange {
            field: "on",
            value: u64::from(byte),
        });
        (vec![byte], refusal)
    }),
    ("count", |bits, _| {
        (
            bits.to_le_bytes().get(..4).unwrap_or_default().to_vec(),
            None,
        )
    }),
    ("sample", |bits, bad| {
        float_draw(WIDE, false, "sample", bits, bad)
    }),
    ("memory", |bits, bad| {
        float_draw(NARROW, true, "memory", bits, bad)
    }),
    ("position", |bits, _| (bits.to_le_bytes().to_vec(), None)),
    ("offset", |bits, _| (bits.to_le_bytes().to_vec(), None)),
    ("code", |bits, _| {
        (
            bits.to_le_bytes().get(..2).unwrap_or_default().to_vec(),
            None,
        )
    }),
    ("byte", |bits, _| {
        (
            bits.to_le_bytes().get(..1).unwrap_or_default().to_vec(),
            None,
        )
    }),
];

/// Whether [`Every`] reads `draws` seeded records as their fields' draws say (the first
/// refused field's error, or the state, written back to the same bytes), a record cut short
/// as truncated in the field it ends in and one with a byte more as trailing, a refused one
/// by its refusal however it is lengthened or cut past its refused field; with the count
/// of each field's refusals, `flags` letting the flag's draw refuse.
fn reads_every_mixture(draws: u32, flags: bool) -> (bool, [u32; 10], u32) {
    let mut generator = crate::tests::splitmix::Draws::new();
    let mut refusals = [0_u32; 10];
    let mut cut_past = 0_u32;
    let mut kept = true;
    for _ in 0..draws {
        let mut bytes = Vec::new();
        let mut first: Option<(usize, StateError)> = None;
        let mut ends = Vec::new();
        for (index, (name, draw)) in EVERY_DRAWS.iter().enumerate() {
            let bits = generator.next();
            let bad = generator.next().is_multiple_of(8) && (flags || *name != "on");
            let (field, refusal) = draw(bits, bad);
            bytes.extend(field);
            ends.push((bytes.len(), *name));
            if let (None, Some(error)) = (&first, refusal) {
                first = Some((index, error));
            }
        }
        let read = Every::read(&bytes);
        match first {
            Some((index, error)) => {
                if let Some(count) = refusals.get_mut(index) {
                    *count = count.saturating_add(1);
                }
                kept &= read == Err(error);
            }
            None => {
                kept &= read.is_ok_and(|state| written(&state, EVERY_BYTES).1 == bytes);
            }
        }
        let cut = usize::try_from(generator.next() % 48).unwrap_or(0);
        if let Some((index, error)) = first {
            let mut longer = bytes.clone();
            longer.push(0xA5);
            kept &= Every::read(&longer) == Err(error);
            if ends.get(index).is_some_and(|&(end, _)| cut >= end) {
                cut_past = cut_past.saturating_add(1);
                kept &= Every::read(bytes.get(..cut).unwrap_or_default()) == Err(error);
            }
        }
        if first.is_none() {
            let field = ends
                .iter()
                .find(|(end, _)| *end > cut)
                .map_or("byte", |&(_, name)| name);
            kept &= Every::read(bytes.get(..cut).unwrap_or_default())
                == Err(StateError::Truncated { field });
            let mut longer = bytes.clone();
            longer.push(0xA5);
            kept &= Every::read(&longer) == Err(StateError::Trailing { extra: 1 });
        }
    }
    (kept, refusals, cut_past)
}

#[test]
fn reads_seeded_records_of_every_kind_as_their_fields_say() {
    // A seeded mixture of accepted and refused fields of every kind, the first refusal in
    // field order, cut short and lengthened, each refusing field's regime reached (finding C26
    // of the deep review of block 8 part 1).
    let (kept, refusals, cut_past) = reads_every_mixture(4096, true);
    assert!(kept);
    // A refused record cut past its refusing field is still refused by it: the control
    // counts the cases that reach that branch (finding N3 of the second light review of the
    // fixes, 2026-12-28 block 15).
    assert!(
        cut_past >= 64,
        "records cut past their refusing field: {cut_past}"
    );
    for (index, (name, _)) in EVERY_DRAWS.iter().enumerate() {
        let count = refusals.get(index).copied().unwrap_or(0);
        let refuses = ["phase", "held", "on", "sample", "memory"].contains(name);
        assert_eq!(refuses, count >= 64, "{name}: {count}");
    }
    // The control's cheat: a mixture that never draws a flag out of its range reaches no
    // refusal of the flag, which the count above refuses.
    assert_eq!(reads_every_mixture(4096, false).1.get(2), Some(&0));
}

#[test]
fn refuses_a_record_with_two_faults_by_the_first_its_reader_meets() {
    // Each pair of header faults of the table, and each header fault with a refused state
    // after it: the reader names the field it meets first, whatever follows (finding C24 of
    // the deep review of block 8 part 1).
    let faults = header_faults();
    let mut crossed = 0_u32;
    for (index, (at, patch, error)) in faults.iter().enumerate() {
        for (later, later_patch, _) in faults.iter().skip(index.saturating_add(1)) {
            if later <= at {
                continue;
            }
            let mut bytes = built_in_bytes();
            for (offset, bytes_of) in [(*later, later_patch), (*at, patch)] {
                if let Some(field) = bytes.get_mut(offset..offset.saturating_add(bytes_of.len())) {
                    field.copy_from_slice(bytes_of);
                }
            }
            assert_eq!(
                read_box_record::<Every>(&bytes, &built_in()),
                Err(*error),
                "{at} before {later}"
            );
            crossed = crossed.saturating_add(1);
        }
        let mut bytes = built_in_bytes();
        let state_at = bytes.len().saturating_sub(EVERY_BYTES);
        if let Some(phase) = bytes.get_mut(state_at..state_at.saturating_add(8)) {
            phase.copy_from_slice(&1_u64.to_le_bytes());
        }
        if let Some(field) = bytes.get_mut(*at..at.saturating_add(patch.len())) {
            field.copy_from_slice(patch);
        }
        assert_eq!(
            read_box_record::<Every>(&bytes, &built_in()),
            Err(*error),
            "{at} before the state"
        );
    }
    // Every pair of distinct offsets, counted apart from the table: 12 faults, two at offset
    // 0 and two at offset 2, so 66 pairs less the 2 that share an offset.
    assert_eq!(crossed, 64);
}

#[test]
fn refuses_a_wrong_name_length_before_the_name_it_would_read() {
    // A record cut right after a name length that differs from the key's: the length is
    // compared before the name is read (finding C24 of the deep review of block 8 part 1).
    let mut bytes = built_in_bytes();
    if let Some(len) = bytes.get_mut(3..7) {
        len.copy_from_slice(&5_u32.to_le_bytes());
    }
    assert_eq!(
        read_box_record::<Every>(bytes.get(..7).unwrap_or_default(), &built_in()),
        Err(StateError::OtherBoxType {
            cause: crate::state::BoxTypeMismatch::NameLength {
                given: 5,
                expected: 6
            }
        })
    );
    assert_eq!(
        read_box_record::<Every>(built_in_bytes().get(..9).unwrap_or_default(), &built_in()),
        Err(StateError::Truncated {
            field: "box type name"
        })
    );
}

#[test]
fn writes_a_state_by_its_fields_first_and_a_record_by_its_size_first() {
    // A refused field into a buffer of the wrong size: a state names the field, since its
    // writer sums the encoded fields' lengths, and a record names the size, which its header
    // and its state's declared size give before any field is encoded; both leave the buffer
    // as it was (finding C24 of the deep review of block 8 part 1), for a subnormal and a
    // non-finite value in each width (finding L1 of the light review of its fixes).
    for (refused, error) in refused_values() {
        for len in [
            0,
            EVERY_BYTES.saturating_sub(1),
            EVERY_BYTES,
            EVERY_BYTES.saturating_add(1),
        ] {
            let (result, out) = written(&refused, len);
            assert_eq!(result, Err(error), "{len}");
            assert_eq!(out, vec![0x5A; len]);
        }
    }
    for (refused, _) in refused_values() {
        for len in [0_usize, 85, 87] {
            let mut out = vec![0x5A; len];
            assert_eq!(
                write_box_record(&refused, &built_in(), &mut out),
                Err(StateError::OtherSize {
                    given: u64::try_from(len).unwrap_or(u64::MAX),
                    exact: 86
                }),
                "{len}"
            );
            assert_eq!(out, vec![0x5A; len]);
        }
    }
}

#[test]
fn refuses_through_a_record_every_refusal_of_its_state() {
    // Each refusing field of the mixture law's draws, refused through the record as by the
    // state alone, read and written (finding C25 of the deep review of block 8 part 1).
    let mut draws = crate::tests::splitmix::Draws::new();
    let header = built_in_bytes();
    let header = header
        .get(..header.len().saturating_sub(EVERY_BYTES))
        .unwrap_or_default()
        .to_vec();
    let mut refusals = 0_u32;
    for (index, (name, draw)) in EVERY_DRAWS.iter().enumerate() {
        for _ in 0_u32..64 {
            let mut state = every_bytes();
            let at: usize = EVERY_DRAWS
                .iter()
                .take(index)
                .map(|(_, earlier)| earlier(0, false).0.len())
                .sum();
            let (field, refusal) = draw(draws.next(), true);
            let Some(refusal) = refusal else {
                continue;
            };
            if let Some(slot) = state.get_mut(at..at.saturating_add(field.len())) {
                slot.copy_from_slice(&field);
            }
            let mut record = header.clone();
            record.extend(&state);
            assert_eq!(Every::read(&state), Err(refusal), "{name}");
            assert_eq!(
                read_box_record::<Every>(&record, &built_in()),
                Err(refusal),
                "{name}"
            );
            record.push(0xA5);
            assert_eq!(
                read_box_record::<Every>(&record, &built_in()),
                Err(refusal),
                "{name}, a byte longer"
            );
            refusals = refusals.saturating_add(1);
        }
    }
    // The five refusing fields, 64 draws each.
    assert_eq!(refusals, 320);
    let mut refused = every();
    refused.phase = Binary64::from_bits(0x7FF0_0000_0000_0000);
    let mut out = vec![0x5A; 86];
    assert_eq!(
        write_box_record(&refused, &built_in(), &mut out),
        Err(StateError::NonFinite {
            field: "phase",
            bits: super::FloatBits::Binary64(0x7FF0_0000_0000_0000)
        })
    );
    assert_eq!(out, vec![0x5A; 86]);
}

crate::box_state! {
    /// A state whose domain is narrower than its kinds: a count below 10 and a level.
    #[derive(Debug, PartialEq)]
    struct Bounded: version 1, domain (below_ten) {
        /// A count, below 10 in its domain.
        count: u32 as Exact,
        /// A level, any normal value.
        level: Binary64 as Flushed,
    }
}

/// [`Bounded`]'s domain: its count below 10.
fn below_ten(state: &Bounded) -> Result<(), &'static str> {
    if state.count < 10 {
        Ok(())
    } else {
        Err("count")
    }
}

#[test]
fn refuses_a_state_outside_its_domain_after_its_kinds_both_ways() {
    // The domain clause, checked by `write` and `read`, after every refusal of the fields'
    // kinds, and on reading after trailing bytes; a refused write leaves its buffer as it was
    // (finding C03 of the deep review of block 8 part 1).
    let outside = Bounded {
        count: 10,
        level: Binary64::new(0.5),
    };
    for len in [0, 11, 12, 13, 24] {
        let (result, out) = written(&outside, len);
        assert_eq!(
            result,
            Err(StateError::OutOfDomain { field: "count" }),
            "{len} bytes"
        );
        assert_eq!(out, vec![0x5A; len], "{len} bytes");
    }
    let mut out = [0x5A_u8; 12];
    let both = Bounded {
        count: 10,
        level: Binary64::from_bits(1),
    };
    assert_eq!(
        both.write(&mut out),
        Err(StateError::Subnormal {
            field: "level",
            bits: super::FloatBits::Binary64(1)
        })
    );
    let mut bytes = [0_u8; 12];
    bytes[..4].copy_from_slice(&10_u32.to_le_bytes());
    bytes[4..].copy_from_slice(&0.5_f64.to_le_bytes());
    assert_eq!(
        Bounded::read(&bytes),
        Err(StateError::OutOfDomain { field: "count" })
    );
    let mut longer = bytes.to_vec();
    longer.push(0);
    assert_eq!(
        Bounded::read(&longer),
        Err(StateError::Trailing { extra: 1 })
    );
    let mut subnormal = bytes;
    subnormal[4..].copy_from_slice(&1_u64.to_le_bytes());
    assert_eq!(
        Bounded::read(&subnormal),
        Err(StateError::Subnormal {
            field: "level",
            bits: super::FloatBits::Binary64(1)
        })
    );
    // Inside, at the edge: 9.
    let inside = Bounded {
        count: 9,
        level: Binary64::new(0.5),
    };
    let mut written = [0_u8; 12];
    assert_eq!(inside.write(&mut written), Ok(()));
    assert_eq!(Bounded::read(&written), Ok(inside));
}

/// [`built_in`]'s record of a [`Bounded`] holding `count` and a level of 0.5, written by hand:
/// [`built_in_bytes`]'s header with [`Bounded`]'s state version, 1, and size, 12.
fn bounded_record(count: u32) -> Vec<u8> {
    let mut bytes = vec![0x01, 0x00, 0x00];
    bytes.extend([0x06, 0x00, 0x00, 0x00]);
    bytes.extend(*b"every~");
    bytes.extend([0x07, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x20]);
    bytes.extend(mode_bytes());
    bytes.extend([0x44, 0xAC, 0x00, 0x00, 0x0C, 0x00, 0x00, 0x00]);
    bytes.extend(count.to_le_bytes());
    bytes.extend([0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xE0, 0x3F]);
    bytes
}

#[test]
fn refuses_a_state_outside_its_domain_through_a_record_both_ways() {
    // The domain's refusal through each wrapper, as by the state alone, a refused write
    // leaving its buffer as it was, and the edge inside written and read as its bytes
    // (finding L2 of the light review of the fixes of block 8 part 1).
    assert_eq!(
        read_box_record::<Bounded>(&bounded_record(10), &built_in()),
        Err(StateError::OutOfDomain { field: "count" })
    );
    let outside = Bounded {
        count: 10,
        level: Binary64::new(0.5),
    };
    let mut out = vec![0x5A; 50];
    assert_eq!(
        write_box_record(&outside, &built_in(), &mut out),
        Err(StateError::OutOfDomain { field: "count" })
    );
    assert_eq!(out, vec![0x5A; 50]);
    let inside = Bounded {
        count: 9,
        level: Binary64::new(0.5),
    };
    assert_eq!(write_box_record(&inside, &built_in(), &mut out), Ok(()));
    assert_eq!(out, bounded_record(9));
    assert_eq!(
        read_box_record::<Bounded>(&bounded_record(9), &built_in()),
        Ok(inside)
    );
}
