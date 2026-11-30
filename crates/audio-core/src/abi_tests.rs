//! Tests of the box contract's ABI: versions, buffer runs, headers, and the window they are
//! read through.

#![forbid(unsafe_code)]

use alloc::format;
use alloc::string::ToString;

use alloc::vec;
use alloc::vec::Vec;

use super::{
    BufferRun, CONTRACT_VERSION, ContractVersion, CopyError, Header, HeaderError, Inputs, Outputs,
    RunError, RunOffset, Runs, RunsError, SUPPORTED_VERSIONS, VersionError, Window, WindowMut,
    placed,
};
use crate::host::Raw as _;
use crate::host::{Description, Fault, Field};
use crate::tests::{list, port, text};
use crate::{Binary32, Binary64};

/// Every native-order conversion of a number type, which `clippy.toml` bans as one family
/// (the byte order of a target differs from another's; the readers of the contract read
/// little-endian bytes): each expectation proves its ban fires, a ban dropped leaving it
/// unfulfilled, which Clippy refuses.
macro_rules! native_order_is_banned {
    ($($number:ident),+ $(,)?) => {
        $(
            #[expect(clippy::disallowed_methods, reason = "proves the ban of to_ne_bytes fires")]
            const _: [u8; size_of::<$number>()] = $number::MAX.to_ne_bytes();
            #[expect(clippy::disallowed_methods, reason = "proves the ban of from_ne_bytes fires")]
            const _: $number = $number::from_ne_bytes([0; size_of::<$number>()]);
        )+
    };
}

native_order_is_banned!(
    u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize, f32, f64
);

/// The majors an engine declares in these tests, each with its last minor, out of order and
/// with a gap, so that a rule reading only the first, the last or the range fails.
const DECLARED: [ContractVersion; 3] = [
    ContractVersion::new(7, 0),
    ContractVersion::new(2, 5),
    ContractVersion::new(4, 65_535),
];

#[test]
fn a_version_crosses_as_one_integer() {
    for (major, minor, packed) in [
        (0, 0, 0),
        (0, 1, 1),
        (1, 0, 65_536),
        (2, 5, 131_077),
        (0, 65_535, 65_535),
        (65_535, 0, 4_294_901_760),
        (65_535, 65_535, 4_294_967_295),
    ] {
        let version = ContractVersion::new(major, minor);
        assert_eq!(version.packed(), packed, "{major}.{minor}");
        assert_eq!(ContractVersion::from_packed(packed), version, "{packed}");
        assert_eq!(version.major(), major, "major of {packed}");
        assert_eq!(version.minor(), minor, "minor of {packed}");
    }
    assert_eq!(ContractVersion::new(12, 345).to_string(), "12.345", "shown");
}

#[test]
fn implements_the_version_its_specification_states_and_declares_it_alone() {
    const SPEC: &str = include_str!("../../../spec/box-contract.md");
    assert_eq!(
        (CONTRACT_VERSION.major(), CONTRACT_VERSION.minor()),
        (0, 1),
        "0.1"
    );
    assert!(
        SPEC.contains(
            "**This version of the contract is 0.1**, the one version the engine declares"
        ),
        "the specification states the version implemented"
    );
    assert_eq!(
        SUPPORTED_VERSIONS,
        &[ContractVersion::new(0, 1)],
        "it alone"
    );
    assert_eq!(
        CONTRACT_VERSION.check(SUPPORTED_VERSIONS),
        Ok(()),
        "accepted"
    );
}

#[test]
fn accepts_a_declared_major_up_to_its_last_minor() {
    for (major, minor) in [(7, 0), (2, 0), (2, 4), (2, 5), (4, 0), (4, 65_535)] {
        assert_eq!(
            ContractVersion::new(major, minor).check(&DECLARED),
            Ok(()),
            "{major}.{minor}"
        );
    }
}

#[test]
fn refuses_a_later_minor_naming_the_last_known() {
    for (minor, major, last) in [(1, 7, 0), (6, 2, 5), (65_535, 2, 5)] {
        let version = ContractVersion::new(major, minor);
        assert_eq!(
            version.check(&DECLARED),
            Err(VersionError::LaterMinor { version, last }),
            "{major}.{minor}"
        );
    }
}

#[test]
fn refuses_a_major_not_declared() {
    for major in [0, 1, 3, 5, 6, 8, 65_535] {
        let version = ContractVersion::new(major, 0);
        let refused = Err(VersionError::UnsupportedMajor { version });
        assert_eq!(version.check(&DECLARED), refused, "{major}.0");
        assert_eq!(version.check(&[]), refused, "{major}.0, none declared");
    }
}

#[test]
fn accepts_major_0_only_at_the_minor_declared() {
    let declared = [ContractVersion::new(0, 3), ContractVersion::new(1, 2)];
    for (minor, accepted) in [
        (0, false),
        (2, false),
        (3, true),
        (4, false),
        (65_535, false),
    ] {
        let version = ContractVersion::new(0, minor);
        let expected = if accepted {
            Ok(())
        } else {
            Err(VersionError::Unfrozen { version, known: 3 })
        };
        assert_eq!(version.check(&declared), expected, "0.{minor}");
    }
    assert_eq!(ContractVersion::new(1, 0).check(&declared), Ok(()), "1.0");
    // Two minors of one major, in either order: the last of them is the one known.
    for several in [
        [(0, 1), (0, 3), (2, 2), (2, 5)],
        [(2, 5), (0, 3), (2, 2), (0, 1)],
    ]
    .map(|given| given.map(|(major, minor)| ContractVersion::new(major, minor)))
    {
        for (version, expected) in [
            (ContractVersion::new(0, 3), Ok(())),
            (
                ContractVersion::new(0, 1),
                Err(VersionError::Unfrozen {
                    version: ContractVersion::new(0, 1),
                    known: 3,
                }),
            ),
            (ContractVersion::new(2, 4), Ok(())),
            (ContractVersion::new(2, 5), Ok(())),
            (
                ContractVersion::new(2, 6),
                Err(VersionError::LaterMinor {
                    version: ContractVersion::new(2, 6),
                    last: 5,
                }),
            ),
        ] {
            assert_eq!(
                version.check(&several),
                expected,
                "{version} of {several:?}"
            );
        }
    }
}

#[test]
fn says_why_a_version_is_refused() {
    assert_eq!(
        VersionError::Unfrozen {
            version: ContractVersion::new(0, 2),
            known: 3
        }
        .to_string(),
        "contract version 0.2: before 1.0 this engine accepts 0.3 alone",
        "not frozen"
    );
    let version = ContractVersion::new(2, 6);
    assert_eq!(
        VersionError::LaterMinor { version, last: 5 }.to_string(),
        "contract version 2.6 is later than 2.5, the last minor version this engine knows",
        "later minor"
    );
    assert_eq!(
        VersionError::UnsupportedMajor { version }.to_string(),
        "contract version 2.6: this engine does not support major version 2",
        "unsupported major"
    );
}

/// The stride of a span of `frames` samples of `bytes` bytes, counted 64 bytes at a time:
/// the first multiple of 64 that holds them.
fn counted_stride(frames: u32, bytes: u64) -> u64 {
    let span = u64::from(frames).saturating_mul(bytes);
    (0_u64..)
        .step_by(64)
        .take(131_074)
        .find(|&stride| stride >= span)
        .expect("a span of 2^20 samples of 8 bytes is 131,072 times 64 bytes")
}

#[test]
fn pads_each_buffer_to_a_multiple_of_64_bytes() {
    for frames in [
        1, 7, 8, 9, 15, 16, 17, 63, 64, 65, 441, 1_048_575, 1_048_576,
    ] {
        let wide =
            BufferRun::<Binary64>::new(Inputs::new(0), frames, 3, u64::MAX).expect("binary64 run");
        let narrow =
            BufferRun::<Binary32>::new(Inputs::new(0), frames, 3, u64::MAX).expect("binary32 run");
        assert_eq!(
            wide.stride(),
            counted_stride(frames, 8),
            "{frames}, binary64"
        );
        assert_eq!(
            narrow.stride(),
            counted_stride(frames, 4),
            "{frames}, binary32"
        );
        assert_eq!(wide.frames(), frames, "frames");
        assert_eq!(wide.buffers(), 3, "buffers");
    }
    for (frames, stride) in [(1, 64), (8, 64), (9, 128), (64, 512)] {
        let run = BufferRun::<Binary64>::new(Inputs::new(0), frames, 1, 512).expect("a run");
        assert_eq!(run.stride(), stride, "{frames} frames, as a literal");
    }
}

#[test]
fn starts_each_buffer_one_stride_after_the_last() {
    let run = BufferRun::<Binary64>::new(Inputs::new(192), 9, 3, 576)
        .expect("a run ending with its memory");
    for (index, start) in [(0, Some(192)), (1, Some(320)), (2, Some(448)), (3, None)] {
        assert_eq!(run.start(index), start, "buffer {index}");
    }
    assert_eq!(run.start(u32::MAX), None, "no such buffer");
    assert_eq!(run.end(), 576, "end");
}

#[test]
fn accepts_a_run_that_ends_with_its_memory_and_refuses_one_byte_less() {
    let new =
        |memory| BufferRun::<Binary32>::new(Inputs::new(64), 17, 2, memory).map(BufferRun::end);
    assert_eq!(new(320), Ok(320), "64 + 2 × 128");
    assert_eq!(
        new(319),
        Err(RunError::OutsideMemory {
            end: 320,
            memory: 319
        }),
        "one byte short"
    );
}

#[test]
fn counts_the_end_of_the_largest_run_without_wrapping() {
    let offset = u32::MAX - 63;
    let end = 36_028_801_305_542_592;
    assert_eq!(
        BufferRun::<Binary64>::new(Inputs::new(offset), 1_048_576, u32::MAX, 4_294_967_296)
            .map(BufferRun::end),
        Err(RunError::OutsideMemory {
            end,
            memory: 4_294_967_296
        }),
        "2^20 frames of 8 bytes in every buffer"
    );
    assert_eq!(
        BufferRun::<Binary64>::new(Inputs::new(offset), 1, 1, 4_294_967_296).map(BufferRun::end),
        Ok(4_294_967_296),
        "the last 64 bytes of the largest memory"
    );
}

#[test]
fn a_run_of_no_buffer_takes_no_byte() {
    let run =
        BufferRun::<Binary64>::new(Inputs::new(128), 64, 0, 128).expect("at the end of its memory");
    assert_eq!(run.end(), 128, "no byte");
    assert_eq!(run.start(0), None, "no buffer");
    assert_eq!(
        BufferRun::<Binary64>::new(Inputs::new(192), 64, 0, 128).map(BufferRun::end),
        Err(RunError::OutsideMemory {
            end: 192,
            memory: 128
        }),
        "beyond its memory"
    );
}

#[test]
fn refuses_an_offset_off_the_alignment() {
    for offset in [1, 8, 32, 63, 65, 96, u32::MAX] {
        assert_eq!(
            BufferRun::<Binary64>::new(Inputs::new(offset), 64, 1, u64::MAX).map(BufferRun::end),
            Err(RunError::Misaligned { offset }),
            "{offset}"
        );
    }
}

#[test]
fn refuses_a_span_no_engine_block_has() {
    for frames in [0, 1_048_577, u32::MAX] {
        assert_eq!(
            BufferRun::<Binary32>::new(Inputs::new(0), frames, 1, u64::MAX).map(BufferRun::end),
            Err(RunError::Span { frames }),
            "{frames}"
        );
    }
}

/// Each fault of a run stacked on the later ones: the first that holds is told.
#[test]
fn tells_the_first_fault_of_a_run_that_holds() {
    for (offset, frames, refusal) in [
        (8, 0, RunError::Misaligned { offset: 8 }),
        (8, 2, RunError::Misaligned { offset: 8 }),
        (0, 0, RunError::Span { frames: 0 }),
        (64, 1_048_577, RunError::Span { frames: 1_048_577 }),
    ] {
        assert_eq!(
            BufferRun::<Binary64>::new(Inputs::new(offset), frames, 4, 64).map(BufferRun::end),
            Err(refusal),
            "at {offset}, {frames} frames, beyond a memory of 64 bytes"
        );
    }
}

#[test]
fn says_why_a_run_is_refused() {
    assert_eq!(
        RunError::Misaligned { offset: 8 }.to_string(),
        "a run of buffers starts at byte 8, not a multiple of 64",
        "misaligned"
    );
    assert_eq!(
        RunError::Span { frames: 0 }.to_string(),
        "a run of buffers has a span of 0 frames, outside 1 to 1048576",
        "span"
    );
    assert_eq!(
        RunError::OutsideMemory {
            end: 65,
            memory: 64
        }
        .to_string(),
        "a run of buffers ends before byte 65, beyond a memory of 64 byte(s)",
        "outside memory"
    );
}

/// The byte a memory holds before a copy: no padding nor sample below is made of it.
const UNTOUCHED: u8 = 0xa5;

#[test]
fn writes_a_binary32_span_little_endian_then_zero_padding_and_nothing_else() {
    let run = BufferRun::<Binary32>::new(Inputs::new(64), 2, 2, 192).expect("a run");
    let mut memory = vec![UNTOUCHED; 192];
    let samples = [0x0403_0201, 0x8000_0000].map(|bits| Binary32::from_raw(f32::from_bits(bits)));
    assert_eq!(
        run.write(1, &samples, WindowMut::whole(&mut memory)),
        Ok(()),
        "written"
    );
    let mut expected = vec![UNTOUCHED; 128];
    expected.extend([1, 2, 3, 4, 0, 0, 0, 0x80]);
    expected.extend([0; 56]);
    assert_eq!(memory, expected, "bytes");
}

#[test]
fn writes_a_binary64_span_little_endian_then_zero_padding_and_nothing_else() {
    let run = BufferRun::<Binary64>::new(Inputs::new(0), 9, 1, 192).expect("a run");
    let mut memory = vec![UNTOUCHED; 192];
    let samples = [Binary64::from_raw(f64::from_bits(0x0807_0605_0403_0201)); 9];
    assert_eq!(
        run.write(0, &samples, WindowMut::whole(&mut memory)),
        Ok(()),
        "written"
    );
    let mut expected = [1, 2, 3, 4, 5, 6, 7, 8].repeat(9);
    expected.extend([0; 56]);
    expected.extend([UNTOUCHED; 64]);
    assert_eq!(memory, expected, "bytes");
}

#[test]
fn writes_a_nan_with_its_bits() {
    let run = BufferRun::<Binary64>::new(Inputs::new(0), 1, 1, 64).expect("a run");
    let mut memory = vec![UNTOUCHED; 64];
    let nan = Binary64::from_raw(f64::from_bits(0xfff8_0000_dead_beef));
    assert_eq!(
        run.write(0, &[nan], WindowMut::whole(&mut memory)),
        Ok(()),
        "written"
    );
    assert_eq!(
        memory.first_chunk::<8>(),
        Some(&0xfff8_0000_dead_beef_u64.to_le_bytes()),
        "the engine's own sample is not changed"
    );
}

#[test]
fn reads_a_binary64_span_with_its_nans_canonical_its_subnormals_flushed_never_the_padding() {
    let run = BufferRun::<Binary64>::new(Inputs::new(64), 10, 1, 192).expect("a run");
    let mut memory = vec![UNTOUCHED; 64];
    for bits in [
        0xfff0_0000_0000_0001_u64,
        0x7ff8_0000_0000_1234,
        0x8000_0000_0000_0000,
        1,
        0x8000_0000_0000_0001,
        0x000f_ffff_ffff_ffff,
        0x800f_ffff_ffff_ffff,
        0x0010_0000_0000_0000,
        0xfff0_0000_0000_0000,
        0x7ff0_0000_0000_0000,
    ] {
        memory.extend(bits.to_le_bytes());
    }
    memory.extend([0xff; 48]);
    let mut out = [Binary64::new(0.25); 10];
    assert_eq!(
        run.read(0, Window::whole(&memory), &mut out),
        Ok(()),
        "read"
    );
    assert_eq!(
        out.map(Binary64::bits),
        [
            0x7ff8_0000_0000_0000,
            0x7ff8_0000_0000_0000,
            0x8000_0000_0000_0000,
            0,
            0x8000_0000_0000_0000,
            0,
            0x8000_0000_0000_0000,
            0x0010_0000_0000_0000,
            0xfff0_0000_0000_0000,
            0x7ff0_0000_0000_0000,
        ],
        "each NaN canonical, a subnormal a zero of its sign, the smallest normal, -0 and the \
         infinities kept"
    );
}

#[test]
fn reads_a_binary32_span_with_its_nans_canonical_its_subnormals_flushed_never_the_padding() {
    let run = BufferRun::<Binary32>::new(Inputs::new(0), 10, 1, 64).expect("a run");
    let mut memory = Vec::new();
    for bits in [
        0xff80_0001_u32,
        0x7fc0_1234,
        0x8000_0000,
        1,
        0x8000_0001,
        0x007f_ffff,
        0x807f_ffff,
        0x0080_0000,
        0xff80_0000,
        0x7f80_0000,
    ] {
        memory.extend(bits.to_le_bytes());
    }
    memory.extend([0xff; 24]);
    let mut out = [Binary32::from_raw(0.25); 10];
    assert_eq!(
        run.read(0, Window::whole(&memory), &mut out),
        Ok(()),
        "read"
    );
    assert_eq!(
        out.map(Binary32::bits),
        [
            0x7fc0_0000,
            0x7fc0_0000,
            0x8000_0000,
            0,
            0x8000_0000,
            0,
            0x8000_0000,
            0x0080_0000,
            0xff80_0000,
            0x7f80_0000
        ],
        "each NaN canonical, a subnormal a zero of its sign, the smallest normal, -0 and the \
         infinities kept"
    );
}

/// A call processes 1 frame to a span (`spec/box-contract.md`, section 5, step 4): the
/// engine writes the first frames of an input, then zeros to the end of its stride, and reads
/// the first frames of an output alone.
#[test]
fn copies_the_first_frames_of_a_span_zeros_after_them() {
    let run = BufferRun::<Binary64>::new(Inputs::new(64), 7, 2, 256).expect("a run");
    for given in 1..=7_u8 {
        let mut memory = vec![UNTOUCHED; 256];
        let samples: Vec<_> = (1..=given)
            .map(|value| Binary64::new(f64::from(value)))
            .collect();
        assert_eq!(
            run.write(1, &samples, WindowMut::whole(&mut memory)),
            Ok(()),
            "{given} written"
        );
        let mut expected = vec![UNTOUCHED; 128];
        for value in 1..=given {
            expected.extend(f64::from(value).to_bits().to_le_bytes());
        }
        expected.resize(192, 0);
        expected.extend([UNTOUCHED; 64]);
        assert_eq!(
            memory, expected,
            "{given} samples, then zeros to the stride's end"
        );
        let mut out = vec![Binary64::new(-1.0); usize::from(given)];
        assert_eq!(
            run.read(1, Window::whole(&memory), &mut out),
            Ok(()),
            "{given} read"
        );
        assert_eq!(out, samples, "{given} read back");
    }
    let narrow = BufferRun::<Binary32>::new(Inputs::new(0), 5, 1, 64).expect("a run");
    let mut memory = vec![UNTOUCHED; 64];
    let samples = [Binary32::from_raw(f32::from_bits(0x0403_0201)); 2];
    assert_eq!(
        narrow.write(0, &samples, WindowMut::whole(&mut memory)),
        Ok(()),
        "binary32 written"
    );
    let mut expected = [1, 2, 3, 4].repeat(2);
    expected.resize(64, 0);
    assert_eq!(memory, expected, "binary32, then zeros");
    let mut held = (1..=5_u16)
        .flat_map(|value| f32::from(value).to_bits().to_le_bytes())
        .collect::<Vec<u8>>();
    held.resize(64, UNTOUCHED);
    let mut out = [Binary32::from_raw(-1.0); 3];
    assert_eq!(
        narrow.read(0, Window::whole(&held), &mut out),
        Ok(()),
        "binary32 read"
    );
    assert_eq!(
        out.map(Binary32::bits),
        [1.0_f32, 2.0_f32, 3.0_f32].map(|value| u64::from(value.to_bits())),
        "the first three alone"
    );
}

#[test]
fn reads_back_every_buffer_it_writes() {
    for frames in [1_u32, 7, 8, 9, 64, 441] {
        let run = BufferRun::<Binary64>::new(Inputs::new(128), frames, 3, 65_536).expect("a run");
        let mut memory = vec![UNTOUCHED; 65_536];
        // A value of its own for each frame of each buffer.
        let spans = [1.0_f64, 1_000.0_f64, 1_000_000.0_f64].map(|buffer| {
            (0..frames)
                .map(|frame| Binary64::new(buffer) + Binary64::new(f64::from(frame)))
                .collect::<Vec<Binary64>>()
        });
        for (buffer, span) in [2_u32, 1, 0].into_iter().zip(spans.iter().rev()) {
            assert_eq!(
                run.write(buffer, span, WindowMut::whole(&mut memory)),
                Ok(()),
                "write"
            );
        }
        for (buffer, span) in (0_u32..).zip(&spans) {
            let mut out = vec![Binary64::new(-1.0); span.len()];
            assert_eq!(
                run.read(buffer, Window::whole(&memory), &mut out),
                Ok(()),
                "read"
            );
            assert_eq!(&out, span, "buffer {buffer} of {frames} frames");
        }
    }
}

#[test]
fn refuses_a_copy_that_is_not_the_runs_leaving_both_sides() {
    let run = BufferRun::<Binary64>::new(Inputs::new(64), 2, 2, 192).expect("a run");
    let full = [Binary64::new(0.5); 3];
    for (index, frames, bytes, refusal) in [
        (
            2,
            2,
            192,
            CopyError::NoBuffer {
                index: 2,
                buffers: 2,
            },
        ),
        (
            u32::MAX,
            2,
            192,
            CopyError::NoBuffer {
                index: u32::MAX,
                buffers: 2,
            },
        ),
        (0, 0, 192, CopyError::Frames { given: 0, span: 2 }),
        (0, 3, 192, CopyError::Frames { given: 3, span: 2 }),
        (
            1,
            2,
            191,
            CopyError::OutsideWindow {
                buffer: [128, 192],
                window: [0, 191],
            },
        ),
        (
            0,
            2,
            64,
            CopyError::OutsideWindow {
                buffer: [64, 128],
                window: [0, 64],
            },
        ),
    ] {
        let given = full.get(..frames).expect("at most three");
        let mut memory = vec![UNTOUCHED; bytes];
        assert_eq!(
            run.write(index, given, WindowMut::whole(&mut memory)),
            Err(refusal),
            "write"
        );
        assert_eq!(memory, vec![UNTOUCHED; bytes], "memory left, {refusal}");
        let mut out = given.to_vec();
        assert_eq!(
            run.read(index, Window::whole(&memory), &mut out),
            Err(refusal),
            "read"
        );
        assert_eq!(out, given, "samples left, {refusal}");
    }
    let mut memory = vec![UNTOUCHED; 128];
    assert_eq!(
        run.write(
            0,
            full.first_chunk::<2>().expect("two"),
            WindowMut::whole(&mut memory)
        ),
        Ok(()),
        "buffer 0 lies in a memory that ends with it"
    );
}

/// Each fault of a copy stacked on the later ones: the first that holds is told, both sides
/// left as they are.
#[test]
fn tells_the_first_fault_of_a_copy_that_holds() {
    let run = BufferRun::<Binary64>::new(Inputs::new(64), 2, 2, 192).expect("a run");
    let many = [Binary64::new(0.5); 3];
    for (index, frames, refusal) in [
        (
            2,
            3,
            CopyError::NoBuffer {
                index: 2,
                buffers: 2,
            },
        ),
        (
            2,
            0,
            CopyError::NoBuffer {
                index: 2,
                buffers: 2,
            },
        ),
        (1, 3, CopyError::Frames { given: 3, span: 2 }),
        (1, 0, CopyError::Frames { given: 0, span: 2 }),
    ] {
        let given = many.get(..frames).expect("at most three");
        let mut memory = vec![UNTOUCHED; 8];
        assert_eq!(
            run.write(index, given, WindowMut::whole(&mut memory)),
            Err(refusal),
            "write"
        );
        assert_eq!(memory, vec![UNTOUCHED; 8], "memory left, {refusal}");
        let mut out = given.to_vec();
        assert_eq!(
            run.read(index, Window::whole(&memory), &mut out),
            Err(refusal),
            "read"
        );
        assert_eq!(out, given, "samples left, {refusal}");
    }
}

#[test]
fn says_why_a_copy_is_refused() {
    for (refusal, said) in [
        (
            CopyError::NoBuffer {
                index: 5,
                buffers: 3,
            },
            "a run of 3 buffer(s) has no buffer 5",
        ),
        (
            CopyError::Frames { given: 3, span: 2 },
            "a copy of 3 frames, outside 1 to the 2 frame(s) of its run of buffers",
        ),
        (
            CopyError::OutsideWindow {
                buffer: [64, 128],
                window: [4_294_967_232, 4_294_967_241],
            },
            "a buffer, bytes 64 to before 128, is outside the window of its memory, bytes \
             4294967232 to before 4294967241",
        ),
    ] {
        assert_eq!(refusal.to_string(), said, "{refusal:?}");
    }
}

/// A memory holding, from byte `offset`, a header of these fields, then `description`.
fn memory_with(offset: usize, version: u32, length: u32, description: &[u8]) -> Vec<u8> {
    let mut memory = vec![UNTOUCHED; offset];
    memory.extend(version.to_le_bytes());
    memory.extend(length.to_le_bytes());
    memory.extend(description);
    memory
}

#[test]
fn finds_the_version_and_the_description_of_a_header() {
    for offset in [0, 1, 64, 1_021] {
        let mut memory = memory_with(offset, 131_077, 3, b"abc");
        memory.extend(b"after");
        let header = Header::read(
            u32::try_from(offset).expect("a small offset"),
            Window::whole(&memory),
        );
        assert_eq!(
            header.map(|header| (header.version(), header.description_bytes())),
            Ok((ContractVersion::new(2, 5), &b"abc"[..])),
            "at {offset}"
        );
    }
}

/// A header left zeroed, as a module that writes none there leaves it, reads as version 0.0,
/// which this engine accepts, and an empty description, refused as one whose algorithm version
/// ends inside it, the cause `spec/box-contract.md`, section 5, names for such a module.
#[test]
fn refuses_a_zeroed_header_by_its_version() {
    let memory = [0_u8; 8];
    let header = Header::read(0, Window::whole(&memory)).expect("inside its memory");
    assert_eq!(header.version(), ContractVersion::new(0, 0), "version 0.0");
    assert_eq!(
        header.version().check(SUPPORTED_VERSIONS),
        Err(VersionError::Unfrozen {
            version: ContractVersion::new(0, 0),
            known: 1,
        }),
        "another minor version of major 0"
    );
    // Its description, were it read, would be refused by its first field too.
    assert_eq!(header.description_bytes(), &b""[..], "an empty description");
    let refused = Description::read(header.description_bytes())
        .err()
        .map(|error| error.to_string());
    assert_eq!(
        refused.as_deref(),
        Some("algorithm version: the bytes end inside it"),
        "refused by its first field"
    );
}

#[test]
fn reads_a_header_whose_description_ends_with_the_memory() {
    let memory = memory_with(8, 1, 4, b"last");
    let header = Header::read(8, Window::whole(&memory)).expect("inside its memory");
    assert_eq!(header.description_bytes(), b"last", "description");
    let empty = memory_with(0, 1, 0, b"");
    assert_eq!(
        Header::read(0, Window::whole(&empty)).map(Header::description_bytes),
        Ok(&b""[..]),
        "none: the header gives them"
    );
    assert_eq!(
        Description::read(&[])
            .err()
            .map(|error| (error.field, error.fault)),
        Some((Field::AlgorithmVersion, Fault::Truncated)),
        "and their reader refuses them"
    );
}

#[test]
fn refuses_a_header_that_ends_beyond_the_memory() {
    let memory = memory_with(0, 1, 0, b"");
    for offset in [1, 7, 8, 9, 1 << 31_u32, u32::MAX] {
        assert_eq!(
            Header::read(offset, Window::whole(&memory)).map(Header::version),
            Err(HeaderError::Header {
                offset,
                window: [0, 8]
            }),
            "at {offset}"
        );
    }
    assert_eq!(
        Header::read(0, Window::whole(&[])).map(Header::version),
        Err(HeaderError::Header {
            offset: 0,
            window: [0, 0]
        }),
        "no memory"
    );
}

#[test]
fn refuses_a_description_that_ends_beyond_the_memory() {
    for length in [4, 5, 1 << 31_u32, u32::MAX] {
        let memory = memory_with(16, 1, length, b"abc");
        assert_eq!(
            Header::read(16, Window::whole(&memory)).map(Header::version),
            Err(HeaderError::Description {
                offset: 24,
                length,
                window: [0, 27]
            }),
            "{length}"
        );
    }
}

#[test]
fn says_why_a_header_is_refused() {
    assert_eq!(
        HeaderError::Header {
            offset: 9,
            window: [0, 12]
        }
        .to_string(),
        "the module's header, 8 bytes at byte 9, ends before byte 17, outside the window of its \
         memory, bytes 0 to before 12",
        "header"
    );
    assert_eq!(
        HeaderError::Description {
            offset: 24,
            length: 4,
            window: [16, 27]
        }
        .to_string(),
        "the module's description, 4 byte(s) at byte 24, ends before byte 28, outside the window \
         of its memory, bytes 16 to before 27",
        "description"
    );
}

/// The bytes of a description of `inlets` inlets and `outlets` outlets, audio signals all.
fn ports(inlets: u8, outlets: u8) -> Vec<u8> {
    let named = |count: u8, prefix: char| {
        let ports: Vec<Vec<u8>> = "abcdefghi"
            .chars()
            .take(usize::from(count))
            .map(|letter| port(&format!("{prefix}{letter}"), "A signal", 0))
            .collect();
        assert_eq!(ports.len(), usize::from(count), "nine at most");
        list(&ports)
    };
    [
        vec![1, 0, 0, 0, 0, 0],
        text(b"runs"),
        text(b"Its runs"),
        named(inlets, 'i'),
        named(outlets, 'o'),
        list(&[]),
        list(&[]),
    ]
    .concat()
}

/// The runs of a box of `inlets` inlets and `outlets` outlets, binary64 spans of 2 frames,
/// a buffer of 64 bytes each.
#[expect(
    clippy::unwrap_in_result,
    reason = "a test fixture: its description is well formed"
)]
fn runs_of(
    inlets: u8,
    outlets: u8,
    at: [u32; 2],
    memory: u64,
) -> Result<Runs<Binary64>, RunsError> {
    let bytes = ports(inlets, outlets);
    let description = Description::read(&bytes).expect("a description");
    Runs::new(
        &description,
        Inputs::new(at[0]),
        Outputs::new(at[1]),
        2,
        memory,
    )
}

#[test]
fn gives_one_buffer_per_port_in_each_run() {
    for (inlets, outlets) in [(0, 0), (0, 1), (2, 1), (1, 3), (9, 0)] {
        let runs = runs_of(inlets, outlets, [1_024, 0], 4_096).expect("apart");
        assert_eq!(
            [runs.inputs(), runs.outputs()].map(|run| [run.buffers(), run.frames()]),
            [[u32::from(inlets), 2], [u32::from(outlets), 2]],
            "{inlets} inlets, {outlets} outlets"
        );
        assert_eq!(
            [runs.inputs().start(0), runs.outputs().start(0)],
            [(inlets > 0).then_some(1_024), (outlets > 0).then_some(0)],
            "where each run starts"
        );
    }
}

/// Inputs of 128 bytes and outputs of 64, at every aligned place around each other.
#[test]
fn refuses_runs_that_share_a_byte_and_accepts_runs_that_touch() {
    for (at, overlap) in [
        ([0, 128], false),
        ([128, 64], false),
        ([192, 128], false),
        ([64, 0], false),
        ([0, 64], true),
        ([0, 0], true),
        ([64, 128], true),
        ([128, 128], true),
        ([128, 192], true),
        ([128, 256], false),
    ] {
        let [inputs, outputs] = at.map(u64::from);
        assert_eq!(
            runs_of(2, 1, at, 1_024).err(),
            overlap.then_some(RunsError::Overlap {
                inputs: [inputs, inputs + 128],
                outputs: [outputs, outputs + 64],
            }),
            "inputs at {inputs}, outputs at {outputs}"
        );
    }
}

/// A run of no buffer takes no byte: it overlaps nothing, even inside the other run.
#[test]
fn an_empty_run_overlaps_nothing() {
    for at in [[0, 0], [64, 0], [128, 0], [0, 64]] {
        assert_eq!(
            runs_of(0, 3, at, 1_024).map(|runs| runs.inputs().buffers()),
            Ok(0),
            "no inlet, at {at:?}"
        );
    }
    for at in [[0, 0], [0, 64], [0, 128], [64, 0]] {
        assert_eq!(
            runs_of(3, 0, at, 1_024).map(|runs| runs.outputs().buffers()),
            Ok(0),
            "no outlet, at {at:?}"
        );
    }
}

#[test]
fn refuses_the_inputs_then_the_outputs_then_their_overlap() {
    for (inlets, outlets, at, memory, refusal) in [
        (
            2,
            1,
            [8, 8],
            1_024,
            RunsError::Inputs(RunError::Misaligned { offset: 8 }),
        ),
        (
            2,
            1,
            [0, 8],
            1_024,
            RunsError::Outputs(RunError::Misaligned { offset: 8 }),
        ),
        (
            2,
            1,
            [0, 0],
            127,
            RunsError::Inputs(RunError::OutsideMemory {
                end: 128,
                memory: 127,
            }),
        ),
        (
            2,
            1,
            [0, 128],
            191,
            RunsError::Outputs(RunError::OutsideMemory {
                end: 192,
                memory: 191,
            }),
        ),
        (
            2,
            1,
            [0, 64],
            191,
            RunsError::Overlap {
                inputs: [0, 128],
                outputs: [64, 128],
            },
        ),
    ] {
        assert_eq!(
            runs_of(inlets, outlets, at, memory).err(),
            Some(refusal),
            "{refusal}"
        );
    }
    let bytes = ports(1, 1);
    let description = Description::read(&bytes).expect("a description");
    assert_eq!(
        Runs::<Binary64>::new(&description, Inputs::new(0), Outputs::new(64), 0, 1_024).err(),
        Some(RunsError::Inputs(RunError::Span { frames: 0 })),
        "a span no engine block has"
    );
}

#[test]
fn says_why_runs_are_refused() {
    for (refusal, said) in [
        (
            RunsError::Inputs(RunError::Misaligned { offset: 8 }),
            "the inputs: a run of buffers starts at byte 8, not a multiple of 64",
        ),
        (
            RunsError::Outputs(RunError::Span { frames: 0 }),
            "the outputs: a run of buffers has a span of 0 frames, outside 1 to 1048576",
        ),
        (
            RunsError::Overlap {
                inputs: [0, 128],
                outputs: [64, 192],
            },
            "the inputs, bytes 0 to before 128, overlap the outputs, bytes 64 to before 192",
        ),
    ] {
        assert_eq!(refusal.to_string(), said, "{refusal:?}");
    }
}

/// Each offset gives the byte it holds, so that a run starts where its own export said: an
/// `Outputs` read as the inputs' byte, or a byte fixed, fails here.
#[test]
fn starts_each_run_at_the_byte_of_its_own_offset() {
    for byte in [0, 64, 4_294_967_232] {
        assert_eq!(
            (Inputs::new(byte).byte(), Outputs::new(byte).byte()),
            (byte, byte)
        );
    }
    let runs = runs_of(1, 1, [128, 256], 512).expect("two runs apart");
    assert_eq!(
        (runs.inputs().bytes()[0], runs.outputs().bytes()[0]),
        (128, 256)
    );
}

/// The largest slice (`isize::MAX` bytes) on a 32-bit target, such as WebAssembly's, and on a
/// 64-bit one: the largest window each width holds.
const LARGEST: [u64; 2] = [(1_u64 << 31_u32) - 1, (1_u64 << 63_u32) - 1];

/// The largest memory the contract defines, 32-bit: 2^32 bytes.
const LARGEST_MEMORY: u64 = 1 << 32_u32;

/// Starts of windows of each width, at 0, at 2^31 and at the last byte of a 32-bit memory.
const STARTS: [u32; 3] = [0, 1 << 31_u32, u32::MAX];

#[test]
fn places_bytes_in_a_window_at_both_pointer_widths() {
    for held in LARGEST {
        for start in STARTS {
            let first = u64::from(start);
            assert_eq!(
                placed(first, held, start, held),
                Some([0, held]),
                "the whole window of {held} bytes from {start}"
            );
            assert_eq!(
                placed(first, held + 1, start, held),
                None,
                "one byte past a window of {held} bytes from {start}"
            );
            assert_eq!(
                placed(first + held, 0, start, held),
                Some([held, held]),
                "no byte, at the end of a window of {held} bytes from {start}"
            );
            assert_eq!(
                placed(first + held + 1, 0, start, held),
                None,
                "no byte, one past the end of a window of {held} bytes from {start}"
            );
            assert_eq!(
                placed(first + 3, 5, start, held),
                Some([3, 8]),
                "five bytes, three into a window of {held} bytes from {start}"
            );
        }
        for start in [1, 1 << 31_u32, u32::MAX] {
            assert_eq!(
                placed(u64::from(start) - 1, 2, start, held),
                None,
                "from one byte before a window of {held} bytes from {start}"
            );
        }
    }
}

#[test]
fn places_no_byte_beyond_its_arithmetic() {
    assert_eq!(
        placed(u64::MAX, 1, 0, u64::MAX),
        None,
        "the place after the last overflows"
    );
    assert_eq!(
        placed(u64::MAX, 0, 0, u64::MAX),
        Some([u64::MAX, u64::MAX]),
        "the largest place, kept"
    );
    assert_eq!(
        placed(0, u64::MAX, 0, u64::MAX),
        Some([0, u64::MAX]),
        "the longest"
    );
}

/// A reader that subtracts the window's start without checking it, its places wrapping: a
/// buffer from one byte before the window wraps far past it, and its end back inside.
fn wrapping(first: u64, length: u64, start: u32, held: u64) -> Option<[u64; 2]> {
    let from = first.wrapping_sub(u64::from(start));
    let to = from.wrapping_add(length);
    (to <= held).then_some([from, to])
}

/// A reader that turns a place into an index of a host of `width` bits by a cast, which keeps
/// its low bits: on a 32-bit host, a place 2^32 bytes into the window reads as its first byte.
fn truncated(first: u64, length: u64, start: u32, held: u64, width: u32) -> Option<[u64; 2]> {
    let low = u64::MAX.checked_shr(64_u32.checked_sub(width)?)?;
    let from = first.checked_sub(u64::from(start))? & low;
    let to = from.checked_add(length)? & low;
    (from <= to && to <= held).then_some([from, to])
}

/// The cheats a window's check refuses, each accepted by its reader and refused by
/// [`placed`]: a start subtracted without a check, and a place cast to the host's width.
#[test]
fn refuses_what_a_wrapping_or_a_truncating_reader_accepts() {
    for start in [1, 1 << 31_u32, u32::MAX] {
        let before = u64::from(start) - 1;
        assert_eq!(
            wrapping(before, 2, start, LARGEST[0]),
            Some([u64::MAX, 1]),
            "accepted, wrapping, from {start}"
        );
        assert_eq!(
            placed(before, 2, start, LARGEST[0]),
            None,
            "refused, from {start}"
        );
    }
    for start in STARTS {
        let far = u64::from(start) + LARGEST_MEMORY;
        assert_eq!(
            truncated(far, 64, start, 128, 32),
            Some([0, 64]),
            "accepted at 32 bits, from {start}"
        );
        assert_eq!(
            truncated(far, 64, start, 128, 64),
            None,
            "refused at 64 bits, from {start}"
        );
        assert_eq!(placed(far, 64, start, 128), None, "refused, from {start}");
    }
}

/// The bytes of a module as a window holds them, from its first byte: a header, its
/// description of one inlet and one outlet, then, from byte 128, the inputs' buffer and the
/// outputs', each two binary64 frames in 64 bytes. The outputs hold a NaN, a subnormal number
/// and a normal one, to be read back canonical, flushed and kept.
fn module_image() -> Vec<u8> {
    let description = ports(1, 1);
    let length = u32::try_from(description.len()).expect("a short description");
    let mut image = memory_with(0, 0, length, &description);
    assert!(image.len() <= 128, "the header fits before the runs");
    image.resize(192, UNTOUCHED);
    image.extend(0xfff8_0000_dead_beef_u64.to_le_bytes());
    image.extend(1_u64.to_le_bytes());
    image.extend([UNTOUCHED; 48]);
    image
}

/// The bytes of [`module_image`].
const IMAGE_BYTES: u32 = 256;

/// What [`read_at`] reads a module to: its header's version and description, where its runs
/// lie, the bytes of its inputs' buffer and the bits of its outputs.
type Read = (ContractVersion, Vec<u8>, [[u64; 2]; 2], Vec<u8>, [u64; 2]);

/// The input samples written in the laws of windows.
const WRITTEN: [f64; 2] = [0.5, -2.0];

/// What a module at byte `start` of its memory reads to through a window holding its bytes
/// alone from there ([`module_image`]): its header's version and description, where its runs
/// lie from `start`, the bytes of the inputs' buffer once [`WRITTEN`] is written into it, and
/// the bits of the outputs read.
fn read_at(start: u32) -> Read {
    let mut image = module_image();
    let header = Header::read(start, Window::new(&image, start)).expect("inside its window");
    let (version, read) = (header.version(), header.description_bytes().to_vec());
    let description = Description::read(&read).expect("a description");
    let runs = Runs::<Binary64>::new(
        &description,
        Inputs::new(start.checked_add(128).expect("inside")),
        Outputs::new(start.checked_add(192).expect("inside")),
        2,
        LARGEST_MEMORY,
    )
    .expect("apart, inside the memory");
    let first = u64::from(start);
    let lying = [runs.inputs(), runs.outputs()].map(|run| {
        [run.start(0).expect("one buffer"), run.end()]
            .map(|byte| byte.checked_sub(first).expect("from the start"))
    });
    let samples = WRITTEN.map(Binary64::new);
    assert_eq!(
        runs.inputs()
            .write(0, &samples, WindowMut::new(&mut image, start)),
        Ok(()),
        "written at {start}"
    );
    let written = image.get(128..192).expect("the inputs' buffer").to_vec();
    let mut out = [Binary64::new(-1.0); 2];
    assert_eq!(
        runs.outputs().read(0, Window::new(&image, start), &mut out),
        Ok(()),
        "read at {start}"
    );
    (version, read, lying, written, out.map(Binary64::bits))
}

/// A module's bytes read through a window read as they do from byte 0, wherever it starts:
/// past 2^31, the largest slice of a 32-bit host, and up to the last place a 32-bit memory
/// holds them, without a memory of that size.
#[test]
fn reads_a_module_at_any_start_as_at_byte_0() {
    let mut written = [0.5_f64.to_bits(), (-2.0_f64).to_bits()]
        .map(u64::to_le_bytes)
        .concat();
    written.resize(64, 0);
    let at_0 = read_at(0);
    assert_eq!(
        at_0,
        (
            ContractVersion::new(0, 0),
            ports(1, 1),
            [[128, 192], [192, 256]],
            written,
            [0x7ff8_0000_0000_0000, 0]
        ),
        "at byte 0"
    );
    let last = u32::try_from(LARGEST_MEMORY - u64::from(IMAGE_BYTES)).expect("inside");
    for start in [
        64,
        (1 << 31_u32) - IMAGE_BYTES,
        (1 << 31_u32) - 64,
        1 << 31_u32,
        (1 << 31_u32) + 64,
        last - IMAGE_BYTES,
        last,
    ] {
        assert_eq!(read_at(start), at_0, "at byte {start}");
    }
    assert_eq!(
        u64::from(last) + u64::from(IMAGE_BYTES),
        LARGEST_MEMORY,
        "the last ends with the largest memory"
    );
}

/// A window refuses what is not all inside it, one byte before its first or past its last,
/// and accepts what ends with it, past 2^31 and at the end of the largest memory.
#[test]
fn refuses_a_module_at_the_edges_of_its_window() {
    let image = module_image();
    assert_eq!(
        u32::try_from(image.len()),
        Ok(IMAGE_BYTES),
        "the image's bytes"
    );
    let description = ports(1, 1);
    let length = u32::try_from(description.len()).expect("a short description");
    let header_end = 8 + description.len();
    for start in [1 << 31_u32, u32::MAX - (IMAGE_BYTES - 1)] {
        let first = u64::from(start);
        let end = first + u64::from(IMAGE_BYTES);
        assert_eq!(
            Header::read(start - 1, Window::new(&image, start)).map(Header::version),
            Err(HeaderError::Header {
                offset: start - 1,
                window: [first, end]
            }),
            "a header from one byte before the window at {start}"
        );
        let held = image.get(..header_end).expect("the header");
        assert_eq!(
            Header::read(start, Window::new(held, start)).map(Header::description_bytes),
            Ok(description.as_slice()),
            "a description that ends with the window at {start}"
        );
        let short = image.get(..header_end - 1).expect("the header");
        let short_end = first + u64::try_from(header_end - 1).expect("a short header");
        assert_eq!(
            Header::read(start, Window::new(short, start)).map(Header::version),
            Err(HeaderError::Description {
                offset: first + 8,
                length,
                window: [first, short_end]
            }),
            "a description one byte past the window at {start}"
        );
        let inputs = BufferRun::<Binary64>::new(Inputs::new(start + 128), 2, 1, LARGEST_MEMORY)
            .expect("a run");
        let outputs = BufferRun::<Binary64>::new(Outputs::new(start + 192), 2, 1, LARGEST_MEMORY)
            .expect("a run");
        let after = image.get(129..).expect("from its second byte");
        let after_bytes = u64::try_from(after.len()).expect("a short window");
        assert_eq!(
            wrapping(first + 128, 64, start + 129, after_bytes),
            Some([u64::MAX, 63]),
            "a reader that wraps reads the buffer from one byte before the window at {start}"
        );
        let before = CopyError::OutsideWindow {
            buffer: [first + 128, first + 192],
            window: [first + 129, end],
        };
        copies_nothing(inputs, after, start + 129, before);
        let past = CopyError::OutsideWindow {
            buffer: [first + 192, end],
            window: [first, end - 1],
        };
        copies_nothing(
            outputs,
            image.get(..255).expect("all but the last"),
            start,
            past,
        );
        let mut out = [Binary64::new(-1.0); 2];
        assert_eq!(
            outputs.read(0, Window::new(&image, start), &mut out),
            Ok(()),
            "a buffer that ends with the window at {start}"
        );
    }
    assert_eq!(
        Header::read(u32::MAX, Window::new(&[0], u32::MAX)).map(Header::version),
        Err(HeaderError::Header {
            offset: u32::MAX,
            window: [u64::from(u32::MAX), LARGEST_MEMORY]
        }),
        "a header at the last byte of the largest memory"
    );
}

/// Asserts that buffer 0 of `run`, through a window of `bytes` from byte `start`, is refused
/// as `refused`, both ways, the window's bytes and the samples left as they are.
fn copies_nothing(run: BufferRun<Binary64>, bytes: &[u8], start: u32, refused: CopyError) {
    let mut held = bytes.to_vec();
    let samples = WRITTEN.map(Binary64::new);
    assert_eq!(
        run.write(0, &samples, WindowMut::new(&mut held, start)),
        Err(refused),
        "written"
    );
    assert_eq!(held, bytes, "the window's bytes left, {refused}");
    let mut out = [Binary64::new(-1.0); 2];
    assert_eq!(
        run.read(0, Window::new(bytes, start), &mut out),
        Err(refused),
        "read"
    );
    assert_eq!(out, [Binary64::new(-1.0); 2], "the samples left, {refused}");
}
