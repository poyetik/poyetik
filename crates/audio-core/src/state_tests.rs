//! Tests of a box's state as one field list: the bytes [`crate::box_state!`] writes for each
//! kind, written here as literals, and every refusal of its reader and writer, at each field.

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;

use super::{Exact, Flushed, Raw, StateError, StateRecord, total};
use crate::{Binary32, Binary64};

crate::box_state! {
    /// A state holding one field of every kind, in an order that differs from their widths.
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Every: version 3 {
        /// A binary64 recursive value.
        phase: Binary64 as Flushed,
        /// A held binary32 input.
        held: Binary32 as Raw,
        /// A flag.
        on: bool as Exact,
        /// A count.
        count: u32 as Exact,
        /// A held binary64 input.
        sample: Binary64 as Raw,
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
    struct Nothing: version 1 {}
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
fn written<T: StateRecord>(state: &T, len: usize) -> (Result<(), StateError>, Vec<u8>) {
    let mut out = vec![0x5A; len];
    let result = state.write(&mut out);
    (result, out)
}

#[test]
fn writes_each_field_little_endian_in_declaration_order() {
    assert_eq!(Every::BYTES, 48);
    assert_eq!(Every::VERSION, 3);
    let (result, out) = written(&every(), EVERY_BYTES);
    assert_eq!(result, Ok(()));
    assert_eq!(out, every_bytes());
}

#[test]
fn reads_back_the_state_it_wrote_and_writes_back_the_bytes_it_read() {
    let read = Every::read(&every_bytes());
    assert_eq!(read, Ok(every()));
    let (result, out) = written(&every(), EVERY_BYTES);
    assert_eq!((result, out), (Ok(()), every_bytes()));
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
fn totals_the_sizes_of_its_fields_and_saturates_past_the_largest() {
    let cases: [(&[u32], u32); 5] = [
        (&[], 0),
        (&[8, 4, 1], 13),
        (&[u32::MAX], u32::MAX),
        (&[u32::MAX, 1], u32::MAX),
        (&[u32::MAX - 2, 1, 1, 1, 1], u32::MAX),
    ];
    for (sizes, bytes) in cases {
        assert_eq!(total(core::hint::black_box(sizes)), bytes, "{sizes:?}");
    }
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
            bits: 0x7FF8_0000_0000_0001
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
            bits: 0xFFC0_0000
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
                bits: 1,
            },
            StateError::Subnormal {
                field: "memory",
                bits: 1,
            },
        ),
        (
            0x800F_FFFF_FFFF_FFFF,
            0x807F_FFFF,
            StateError::Subnormal {
                field: "phase",
                bits: 0x800F_FFFF_FFFF_FFFF,
            },
            StateError::Subnormal {
                field: "memory",
                bits: 0x807F_FFFF,
            },
        ),
        (
            0xFFF0_0000_0000_0000,
            0x7F80_0000,
            StateError::NonFinite {
                field: "phase",
                bits: 0xFFF0_0000_0000_0000,
            },
            StateError::NonFinite {
                field: "memory",
                bits: 0x7F80_0000,
            },
        ),
        (
            0x7FF8_0000_0000_0000,
            0x7FC0_0000,
            StateError::NonFinite {
                field: "phase",
                bits: 0x7FF8_0000_0000_0000,
            },
            StateError::NonFinite {
                field: "memory",
                bits: 0x7FC0_0000,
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
    for extra in [1, 2, 8] {
        let mut bytes = every_bytes();
        bytes.extend(core::iter::repeat_n(0, extra));
        assert_eq!(
            Every::read(&bytes),
            Err(StateError::Trailing {
                extra: u32::try_from(extra).unwrap_or(0)
            })
        );
    }
    assert_eq!(Nothing::read(&[0]), Err(StateError::Trailing { extra: 1 }));
}

#[test]
fn writes_only_into_a_buffer_of_its_exact_size_and_leaves_any_other_untouched() {
    for len in [0, 1, EVERY_BYTES - 1, EVERY_BYTES + 1, 2 * EVERY_BYTES] {
        let (result, out) = written(&every(), len);
        assert_eq!(
            result,
            Err(StateError::OtherSize {
                given: u32::try_from(len).unwrap_or(0),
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
            bits: 1
        })
    );
    assert_eq!(out, vec![0x5A; EVERY_BYTES]);
}

#[test]
fn writes_and_reads_a_state_of_no_field_as_no_bytes() {
    assert_eq!(Nothing::BYTES, 0);
    assert_eq!(written(&Nothing {}, 0), (Ok(()), Vec::new()));
    assert_eq!(Nothing::read(&[]), Ok(Nothing {}));
}

#[test]
fn numbers_each_refusal_by_its_code_and_says_it_in_words() {
    let cases = [
        (
            StateError::Truncated { field: "phase" },
            2,
            "the state ends inside field `phase`",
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
            "the state is 48 bytes, not 7",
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
                bits: 0x7FF8_0000_0000_0001,
            },
            12,
            "field `sample` holds a NaN other than the canonical one (0x7FF8000000000001)",
        ),
        (
            StateError::Subnormal {
                field: "phase",
                bits: 1,
            },
            13,
            "field `phase` holds a subnormal number (0x0000000000000001)",
        ),
        (
            StateError::NonFinite {
                field: "memory",
                bits: 0x7F80_0000,
            },
            14,
            "field `memory` holds a value that is not finite (0x000000007F800000)",
        ),
    ];
    for (error, code, words) in cases {
        assert_eq!(error.code(), code);
        assert_eq!(alloc::format!("{error}"), words);
    }
}
