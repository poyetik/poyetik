//! Tests of the math layer.

use alloc::format;
use alloc::vec;
use alloc::vec::Vec;

use super::to_binary32;
use crate::host::{Delivered, Raw};
use crate::tests::{frames_of_duration, hann_sums_bounds, larger, longest_window, rates};
use crate::{AlgorithmVersion, ObjectSpec, ParamSpec, ParamValues, Spec};
use crate::{
    ArithmeticMode, ArithmeticOption, BLOCK_SIZE, Binary32, Binary64, Block, Create, Driven,
    Driving, Factory, MODE, Object, Precision, RenderFormat, Sample, SampleRate,
    UnknownArithmeticOptions, Values,
};

/// The nearest binary32 to the binary64 `bits`, worked out in integers from IEEE 754 alone
/// (round to nearest, ties to even; NaN by the rule of [`to_binary32`]): a reference
/// independent of the conversion under test.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "a test reference on the fields of one binary64 value: every exponent and count is bounded by the format, far from overflow"
)]
fn reference(bits: u64) -> u32 {
    let sign = u32::try_from(bits >> 63_u32).expect("one bit") << 31_u32;
    let exponent = i64::try_from((bits >> 52_u32) & 0x7ff).expect("11 bits");
    let fraction = bits & 0x000f_ffff_ffff_ffff;
    if exponent == 0x7ff {
        return if fraction == 0 {
            sign | 0x7f80_0000
        } else {
            sign | 0x7fc0_0000 | u32::try_from((fraction >> 29_u32) & 0x003f_ffff).expect("22 bits")
        };
    }
    if exponent == 0 && fraction == 0 {
        return sign;
    }
    // The magnitude is m · 2^p, m a whole number below 2^53.
    let (mantissa, power) = if exponent == 0 {
        (fraction, -1074_i64)
    } else {
        (fraction | 1_u64 << 52_u32, exponent - 1075)
    };
    // Its leading power of two, and the spacing of binary32 values there: 2^(top - 23),
    // never below 2^-149, the spacing of subnormals.
    let top = 63 - i64::from(mantissa.leading_zeros()) + power;
    let quantum = (top - 23).max(-149);
    // The magnitude in units of that spacing, rounded to nearest, ties to even.
    let shift = quantum - power;
    let units = if shift <= 0 {
        mantissa << u32::try_from(-shift).expect("small")
    } else if shift >= 64 {
        0
    } else {
        let shift = u32::try_from(shift).expect("below 64");
        let (kept, rest, half) = (
            mantissa >> shift,
            mantissa & ((1_u64 << shift) - 1),
            1_u64 << (shift - 1),
        );
        if rest > half || (rest == half && kept & 1 == 1) {
            kept + 1
        } else {
            kept
        }
    };
    // `units · 2^quantum` encoded: a subnormal below 2^23 units at the smallest spacing,
    // else a normal (2^24 units after rounding up is 2^23 units of the next spacing).
    let (units, quantum) = if units == 1_u64 << 24_u32 {
        (1_u64 << 23_u32, quantum + 1)
    } else {
        (units, quantum)
    };
    if units < 1_u64 << 23_u32 {
        return sign | u32::try_from(units).expect("below 2^23");
    }
    let biased = quantum + 150;
    if biased >= 0xff {
        return sign | 0x7f80_0000;
    }
    sign | u32::try_from(biased).expect("8 bits") << 23_u32
        | u32::try_from(units - (1_u64 << 23_u32)).expect("23 bits")
}

#[test]
fn the_reference_rounds_like_ieee_754_on_worked_values() {
    // Values worked out by hand, so that the reference itself is checked.
    let cases: [(u64, u32); 9] = [
        (1.0_f64.to_bits(), 0x3f80_0000),
        (0.1_f64.to_bits(), 0x3dcc_cccd),
        // 1 + 2^-24, exactly halfway: ties to even, 1.
        (0x3ff0_0000_1000_0000, 0x3f80_0000),
        // 1 + 3 · 2^-24, halfway above an odd significand: up.
        (0x3ff0_0000_3000_0000, 0x3f80_0002),
        // 2^-149, the smallest subnormal binary32.
        (0x36a0_0000_0000_0000, 0x0000_0001),
        // 2^-150, halfway to zero: ties to even, +0.
        (0x3690_0000_0000_0000, 0x0000_0000),
        // The largest binary32, and the next binary64 above its halfway point: infinity.
        (0x47ef_ffff_e000_0000, 0x7f7f_ffff),
        (0x47ef_ffff_f000_0000, 0x7f80_0000),
        // A negative quiet NaN with a payload: its top 22 bits.
        (0xfff8_0000_2000_0001, 0xffc0_0001),
    ];
    for (bits, expected) in cases {
        assert_eq!(reference(bits), expected, "{bits:#018x}");
    }
}

#[test]
fn rounds_binary64_to_the_nearest_binary32() {
    let mut runner = crate::tests::splitmix::Draws::new();
    for _ in 0_u32..200_000_u32 {
        let bits = runner.next();
        let value = f64::from_bits(bits);
        assert_eq!(
            to_binary32(value).to_bits(),
            reference(bits),
            "{bits:#018x}"
        );
    }
    // Every binary32 exponent, with the halfway points around each: the boundaries of
    // rounding, overflow and the subnormal range.
    for exponent in 0_u64..0x800 {
        for fraction in [
            0_u64,
            1,
            0x0000_0000_1000_0000,
            0x0000_0000_0fff_ffff,
            0x0000_0000_1000_0001,
            0x0000_0000_3000_0000,
            0x000f_ffff_f000_0000,
            0x000f_ffff_ffff_ffff,
            0x0008_0000_0000_0000,
        ] {
            for sign in [0_u64, 1 << 63_u32] {
                let bits = sign | exponent << 52_u32 | fraction;
                assert_eq!(
                    to_binary32(f64::from_bits(bits)).to_bits(),
                    reference(bits),
                    "{bits:#018x}"
                );
            }
        }
    }
}

#[test]
fn names_the_precisions_and_the_render_formats() {
    assert_eq!(
        Precision::default(),
        Precision::Binary64,
        "binary64 by default"
    );
    assert_eq!(
        Precision::ALL,
        [Precision::Binary64, Precision::Binary32],
        "both"
    );
    assert_eq!(
        Precision::ALL.map(Precision::bits),
        [64_u8, 32_u8],
        "their widths"
    );
    let described: Vec<(&str, u8, u8)> = RenderFormat::ALL
        .iter()
        .map(|format| {
            (
                format.name(),
                format.precision().bits(),
                format.sample_bits(),
            )
        })
        .collect();
    assert_eq!(
        described,
        [
            ("binary64", 64, 64),
            ("binary64-as-binary32", 64, 32),
            ("binary32", 32, 32)
        ],
        "every render format: its name, precision and sample width"
    );
    assert_eq!(
        format!("{}", RenderFormat::Binary64AsBinary32),
        "binary64-as-binary32",
        "shown by its name"
    );
}

#[test]
fn defines_the_arithmetic_options_by_their_flags() {
    assert_eq!(
        ArithmeticOption::ALL.map(ArithmeticOption::flag),
        [1_u64, 2, 4],
        "fused multiply-add, reassociable operations, platform math functions"
    );
    assert_eq!(ArithmeticMode::STRICT.bits(), 0, "all off");
    assert_eq!(MODE.bits(), BUILT_MODE, "the mode of this build");
}

/// The flags of the mode this build was made in, written apart from the code under test:
/// the strict mode, but in xtask's fused test build.
#[cfg(not(poyetik_math = "fused"))]
const BUILT_MODE: u64 = 0;

/// The flags of the mode this build was made in: fused multiply-add, in xtask's fused
/// test build.
#[cfg(poyetik_math = "fused")]
const BUILT_MODE: u64 = 1;

/// The proof xtask's fused test build reads in its output: this test exists, and passes,
/// only when the option is in force.
#[cfg(poyetik_math = "fused")]
#[test]
fn is_built_with_the_fused_multiply_add_option() {
    assert_eq!(MODE.bits(), 1, "fused multiply-add");
}

#[test]
fn reads_every_known_mode_and_refuses_every_unknown_flag() {
    for bits in 0_u64..8 {
        assert_eq!(
            ArithmeticMode::from_bits(bits).map(ArithmeticMode::bits),
            Ok(bits),
            "{bits:#b}"
        );
    }
    for bit in 3_u32..64 {
        for known in [0_u64, 7] {
            let unknown = 1_u64 << bit;
            assert_eq!(
                ArithmeticMode::from_bits(known | unknown).map_err(UnknownArithmeticOptions::bits),
                Err(unknown),
                "bit {bit}, with {known:#b}: the unknown bits only"
            );
        }
    }
    let refused = ArithmeticMode::from_bits(9).expect_err("flag 3 is unknown");
    assert_eq!(
        format!("{refused}"),
        "unknown arithmetic options: 0x0000000000000008",
        "explained, the known flag left out"
    );
}

#[test]
fn reports_unknown_options_as_an_error() {
    /// Compiles only for an error type.
    const fn error<E: core::error::Error>() {}
    error::<UnknownArithmeticOptions>();
}

/// Shorthand for a binary64 sample.
fn wide(value: f64) -> Binary64 {
    Binary64::from_raw(value)
}

/// Shorthand for a binary32 sample.
fn narrow(value: f32) -> Binary32 {
    Binary32::from_raw(value)
}

#[test]
fn computes_each_precision_with_the_pinned_libm() {
    // Known values first, so that the function is the right one, then the delegation.
    assert_eq!(wide(0.0).sin().bits(), 0, "sin 0");
    assert_eq!(narrow(-0.0).sin().bits(), 0x8000_0000, "sin -0");
    assert_eq!(
        wide(core::f64::consts::FRAC_PI_2).sin().raw().to_bits(),
        1.0_f64.to_bits(),
        "sin π/2"
    );
    assert_eq!(
        narrow(core::f32::consts::FRAC_PI_2).sin().raw().to_bits(),
        1.0_f32.to_bits(),
        "sinf π/2"
    );
    for value in [0.5_f64, 1.0_f64, 3.0_f64, 6.25_f64, -2.5_f64, 1e-300_f64] {
        assert_eq!(
            wide(value).sin().bits(),
            libm::sin(value).to_bits(),
            "{value}"
        );
        let rounded = to_binary32(value);
        assert_eq!(
            narrow(rounded).sin().bits(),
            u64::from(libm::sinf(rounded).to_bits()),
            "{rounded}"
        );
    }
    assert_ne!(
        narrow(1.0).sin().to_binary64().bits(),
        wide(1.0).sin().bits(),
        "each in its own precision"
    );
    for (value, floor) in [
        (2.5_f64, 2.0_f64),
        (-0.5_f64, -1.0_f64),
        (-0.0_f64, -0.0_f64),
        (7.0_f64, 7.0_f64),
    ] {
        assert_eq!(wide(value).floor().bits(), floor.to_bits(), "{value}");
        assert_eq!(
            narrow(to_binary32(value)).floor().bits(),
            u64::from(to_binary32(floor).to_bits()),
            "{value}"
        );
    }
}

#[test]
fn operates_and_compares_as_ieee_754() {
    // Each operator is the float's, correctly rounded: worked values, signed zeros.
    assert_eq!(
        (wide(0.1) + wide(0.2)).bits(),
        0x3fd3_3333_3333_3334,
        "0.1 + 0.2"
    );
    assert_eq!(
        (narrow(0.1) + narrow(0.2)).bits(),
        0x3e99_999a,
        "0.1 + 0.2 in binary32"
    );
    assert_eq!((wide(1.0) - wide(1.0)).bits(), 0, "+0");
    assert_eq!(
        (narrow(1.5) - narrow(2.0)).raw().to_bits(),
        (-0.5_f32).to_bits(),
        "-0.5"
    );
    assert_eq!(
        (wide(3.0) * wide(0.5)).raw().to_bits(),
        1.5_f64.to_bits(),
        "1.5"
    );
    assert_eq!((narrow(-2.0) * narrow(0.0)).bits(), 0x8000_0000, "-0");
    assert_eq!((wide(1.0) / wide(3.0)).bits(), 0x3fd5_5555_5555_5555, "1/3");
    assert_eq!(
        (narrow(1.0) / narrow(3.0)).bits(),
        0x3eaa_aaab,
        "1/3 in binary32"
    );
    assert_eq!((-wide(0.0)).bits(), 1 << 63_u32, "-(+0)");
    assert_eq!((-narrow(2.0)).raw().to_bits(), (-2.0_f32).to_bits(), "-2");
    let mut sum = wide(1.0);
    sum += wide(0.5);
    sum -= wide(0.25);
    assert_eq!(sum.raw().to_bits(), 1.25_f64.to_bits(), "+= and -=");
    let mut narrow_sum = narrow(1.0);
    narrow_sum += narrow(0.5);
    narrow_sum -= narrow(2.0);
    assert_eq!(
        narrow_sum.raw().to_bits(),
        (-0.5_f32).to_bits(),
        "+= and -= in binary32"
    );
    assert!(
        wide(1.0) < wide(2.0) && narrow(-1.0) < narrow(0.0),
        "ordered"
    );
    assert!(wide(f64::NAN) != wide(f64::NAN), "NaN is unordered");
    assert_eq!(wide(0.0), wide(-0.0), "zeros compare equal");
    assert_eq!(Binary64::TAU.raw().to_bits(), 0x4019_21fb_5444_2d18, "2π");
    assert_eq!(Binary64::ONE.raw().to_bits(), 1.0_f64.to_bits(), "1");
    assert_eq!(
        Binary64::new(0.25).raw().to_bits(),
        0.25_f64.to_bits(),
        "a literal"
    );
    assert_eq!(
        Binary64::from(SampleRate::new(44_100).expect("valid rate"))
            .raw()
            .to_bits(),
        44_100.0_f64.to_bits(),
        "a rate, exactly"
    );
}

/// `a × a - 1` for `a = 1 + 2^-27`, the product rounded then the sum: `a²` is
/// `1 + 2^-26 + 2^-54`, whose last term is a quarter of an ulp of 1, so the product rounds to
/// `1 + 2^-26` and the result is 2^-26.
const TWO_ROUNDINGS_64: u64 = 0x3e50_0000_0000_0000;

/// The same with one rounding (fused): 2^-26 + 2^-54, exact.
const ONE_ROUNDING_64: u64 = 0x3e50_0000_0100_0000;

/// The binary32 counterpart, `a = 1 + 2^-12`: `a²` is `1 + 2^-11 + 2^-24`, its last term
/// half an ulp of 1, rounding to the even `1 + 2^-11`: 2^-11 in two roundings.
const TWO_ROUNDINGS_32: u32 = 0x3a00_0000;

/// The fused binary32 result: 2^-11 + 2^-24, exact.
const ONE_ROUNDING_32: u32 = 0x3a00_0400;

/// The binary64 `mul_then_add` this build must give.
#[cfg(not(poyetik_math = "fused"))]
const MUL_THEN_ADD_64: u64 = TWO_ROUNDINGS_64;

/// The binary64 `mul_then_add` of the fused test build.
#[cfg(poyetik_math = "fused")]
const MUL_THEN_ADD_64: u64 = ONE_ROUNDING_64;

/// The binary32 `mul_then_add` this build must give.
#[cfg(not(poyetik_math = "fused"))]
const MUL_THEN_ADD_32: u32 = TWO_ROUNDINGS_32;

/// The binary32 `mul_then_add` of the fused test build.
#[cfg(poyetik_math = "fused")]
const MUL_THEN_ADD_32: u32 = ONE_ROUNDING_32;

#[test]
fn multiplies_then_adds_in_the_mode_of_the_build() {
    // Inputs where one rounding and two differ, the two worked out by hand above.
    let near_one = wide(f64::from_bits(0x3ff0_0000_0200_0000)); // 1 + 2^-27
    assert_eq!(
        near_one.mul_then_add(near_one, wide(-1.0)).bits(),
        MUL_THEN_ADD_64,
        "binary64"
    );
    assert_eq!(
        (near_one * near_one + wide(-1.0)).bits(),
        TWO_ROUNDINGS_64,
        "the operators round twice in every build"
    );
    assert_ne!(
        TWO_ROUNDINGS_64, ONE_ROUNDING_64,
        "the inputs tell the modes apart"
    );
    let narrow_one = narrow(f32::from_bits(0x3f80_0800)); // 1 + 2^-12
    assert_eq!(
        narrow_one.mul_then_add(narrow_one, narrow(-1.0)).bits(),
        u64::from(MUL_THEN_ADD_32),
        "binary32"
    );
    assert_ne!(
        TWO_ROUNDINGS_32, ONE_ROUNDING_32,
        "the inputs tell the modes apart"
    );
    // Special values: signed zeros and infinities follow IEEE 754 in either mode.
    assert_eq!(
        wide(-0.0).mul_then_add(wide(1.0), wide(-0.0)).bits(),
        1 << 63_u32,
        "-0 × 1 + -0 = -0"
    );
    assert_eq!(
        narrow(f32::INFINITY)
            .mul_then_add(narrow(2.0), narrow(1.0))
            .raw(),
        f32::INFINITY,
        "infinity"
    );
}

#[test]
fn converts_and_flushes_in_each_precision() {
    assert_eq!(
        Binary64::from_binary64(wide(0.1)).bits(),
        0.1_f64.to_bits(),
        "exact"
    );
    assert_eq!(
        Binary32::from_binary64(wide(0.1)).bits(),
        0x3dcc_cccd,
        "rounded"
    );
    assert_eq!(
        narrow(f32::from_bits(1)).to_binary64().bits(),
        0x36a0_0000_0000_0000,
        "2^-149, exactly"
    );
    assert_eq!(
        wide(-0.5).to_binary64().bits(),
        (-0.5_f64).to_bits(),
        "itself"
    );
    // A binary32 NaN widened from its bits, the same on every target: its sign, the quiet
    // bit set, its 22 payload bits moved up by 29.
    for (narrow_bits, wide_bits, what) in [
        (
            0x7f80_0001_u32,
            0x7ff8_0000_2000_0000_u64,
            "a signaling NaN, quieted",
        ),
        (0xffc0_0005, 0xfff8_0000_a000_0000, "a negative quiet NaN"),
        (0x7fff_ffff, 0x7fff_ffff_e000_0000, "the largest payload"),
        (0x7fc0_0000, 0x7ff8_0000_0000_0000, "the default NaN"),
    ] {
        let widened = narrow(f32::from_bits(narrow_bits)).to_binary64();
        assert_eq!(widened.bits(), wide_bits, "{what}");
        assert_eq!(
            Binary32::from_binary64(widened).bits(),
            u64::from(narrow_bits | 0x0040_0000),
            "{what}: back to binary32, quieted"
        );
    }
    assert_eq!(
        narrow(f32::NEG_INFINITY).to_binary64().bits(),
        0xfff0_0000_0000_0000,
        "an infinity is a number"
    );
    assert_eq!(
        wide(f64::from_bits(1)).flush().bits(),
        0,
        "binary64 subnormal"
    );
    assert_eq!(
        wide(-f64::MIN_POSITIVE).flush().raw().to_bits(),
        (-f64::MIN_POSITIVE).to_bits(),
        "binary64 normal"
    );
    // 2^-1000 is normal in binary64 and below every binary32: a binary64 flush keeps it.
    let below_binary32 = f64::from_bits(0x0170_0000_0000_0000);
    assert_eq!(
        wide(below_binary32).flush().raw().to_bits(),
        below_binary32.to_bits(),
        "kept"
    );
    assert_eq!(
        narrow(-f32::from_bits(1)).flush().bits(),
        0x8000_0000,
        "binary32 subnormal"
    );
    assert_eq!(
        narrow(f32::MIN_POSITIVE).flush().raw().to_bits(),
        f32::MIN_POSITIVE.to_bits(),
        "binary32 normal"
    );
    assert_eq!(Binary64::PRECISION, Precision::Binary64, "binary64");
    assert_eq!(Binary32::PRECISION, Precision::Binary32, "binary32");
    let loud64: Vec<u64> = Binary64::SILENCE
        .iter()
        .map(|sample| sample.bits())
        .filter(|bits| *bits != 0)
        .collect();
    assert_eq!(
        loud64,
        Vec::<u64>::new(),
        "binary64 silence: +0 in every frame"
    );
    let loud32: Vec<u64> = Binary32::SILENCE
        .iter()
        .map(|sample| sample.bits())
        .filter(|bits| *bits != 0)
        .collect();
    assert_eq!(
        loud32,
        Vec::<u64>::new(),
        "binary32 silence: +0 in every frame"
    );
}

#[test]
fn delivers_a_render_as_it_is_or_rounded_to_binary32() {
    let nan = f64::from_bits(0x7ff4_0000_0000_0001);
    assert_eq!(
        <f64 as Delivered<Binary64>>::deliver(wide(nan)).to_bits(),
        nan.to_bits(),
        "binary64 as it is"
    );
    assert_eq!(
        <f32 as Delivered<Binary32>>::deliver(narrow(f32::from_bits(0xffa0_0002))).to_bits(),
        0xffa0_0002,
        "binary32 as it is"
    );
    assert_eq!(
        <f32 as Delivered<Binary64>>::deliver(wide(0.1)).to_bits(),
        0x3dcc_cccd,
        "binary64 rounded"
    );
    assert_eq!(
        <f32 as Delivered<Binary64>>::deliver(wide(nan)).to_bits(),
        0x7fe0_0000,
        "a NaN by its bits"
    );
}

#[test]
fn delivers_no_subnormal_in_any_format() {
    // Decision 11: delivery is a flush point, decided after the rounding to binary32, each
    // subnormal given as a zero of its sign; the smallest normal value of each format kept.
    let binary64 =
        |bits: u64| <f64 as Delivered<Binary64>>::deliver(wide(f64::from_bits(bits))).to_bits();
    assert_eq!(
        [
            0x0000_0000_0000_0001,
            0x800f_ffff_ffff_ffff,
            0x0010_0000_0000_0000,
            0x8010_0000_0000_0000,
        ]
        .map(binary64),
        [
            0,
            0x8000_0000_0000_0000,
            0x0010_0000_0000_0000,
            0x8010_0000_0000_0000
        ],
        "binary64: subnormals flushed, the smallest normals kept"
    );
    let binary32 =
        |bits: u32| <f32 as Delivered<Binary32>>::deliver(narrow(f32::from_bits(bits))).to_bits();
    assert_eq!(
        [0x0000_0001, 0x807f_ffff, 0x0080_0000, 0x8080_0000].map(binary32),
        [0, 0x8000_0000, 0x0080_0000, 0x8080_0000],
        "binary32: subnormals flushed, the smallest normals kept"
    );
    let rounded =
        |bits: u64| <f32 as Delivered<Binary64>>::deliver(wide(f64::from_bits(bits))).to_bits();
    assert_eq!(
        [
            // The largest binary32 subnormal, exact in binary64, and 0.75 · 2^-126.
            0x380f_ffff_c000_0000,
            0xb808_0000_0000_0000,
            // Just below the midpoint between the largest binary32 subnormal and 2^-126:
            // rounds down to the subnormal, flushed.
            0x380f_ffff_dfff_ffff,
            // The midpoint, a tie to the even 2^-126, and the largest binary64 below
            // 2^-126: both round up to 2^-126, a normal value, kept.
            0x380f_ffff_e000_0000,
            0xb80f_ffff_ffff_ffff,
            // 2^-143, normal in binary64, a binary32 subnormal once rounded: flushed.
            0x3700_0000_0000_0000,
        ]
        .map(rounded),
        [0, 0x8000_0000, 0, 0x0080_0000, 0x8080_0000, 0],
        "binary64 given as binary32: flushed after the rounding"
    );
    // A sample known not to be subnormal in its precision (a channel that is no sum) is
    // given as it is in the same precision, so a subnormal there would pass (the box law
    // keeps it out); rounded to binary32, it is still flushed.
    assert_eq!(
        <f64 as Delivered<Binary64>>::deliver_unsummed(wide(f64::from_bits(1))).to_bits(),
        1,
        "binary64 as it is"
    );
    assert_eq!(
        <f32 as Delivered<Binary32>>::deliver_unsummed(narrow(f32::from_bits(1))).to_bits(),
        1,
        "binary32 as it is"
    );
    assert_eq!(
        <f32 as Delivered<Binary64>>::deliver_unsummed(wide(f64::from_bits(0xb808_0000_0000_0000)))
            .to_bits(),
        0x8000_0000,
        "binary64 given as binary32: flushed after the rounding"
    );
}

/// A box that outputs the width of the precision it computes in, and the sum of its
/// parameters weighted 1 and 2: what its factory gave it, in order.
#[derive(Debug)]
struct Width {
    /// The sum of its parameters, weighted.
    sum: f64,
    /// The sample rate it was created at, in megahertz.
    rate: f64,
}

impl<S: Sample, const N: usize> Object<S, N> for Width {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        let value = wide(f64::from(S::PRECISION.bits()) + (self.sum + self.rate));
        for output in outputs {
            output.fill(S::from_binary64(value));
        }
    }
}

impl<S: Sample, const N: usize> Driven<S, N, 2> for Width {
    fn set(&mut self, values: Values<2>) {
        let [once, twice] = values.get();
        self.sum = once.raw() + 2.0_f64 * twice.raw();
    }

    fn process_driven(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        driving: Driving<'_, N, 2>,
    ) {
        let [once, twice] = driving.blocks();
        let width = f64::from(S::PRECISION.bits());
        for output in outputs {
            for ((sample, first), second) in output.iter_mut().zip(once).zip(twice) {
                let sum = first.raw() + 2.0_f64 * second.raw();
                *sample = S::from_binary64(wide(width + (sum + self.rate)));
            }
        }
    }
}

impl Create<2> for Width {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 2] = &[
        crate::param!("once", "added once", 0.0, 0.0, 1.0),
        crate::param!("twice", "added twice", 0.0, 0.0, 1.0),
    ];

    fn create<S: Sample, const N: usize>(
        rate: SampleRate,
        values: Values<2>,
    ) -> impl Driven<S, N, 2> + 'static {
        let [once, twice] = values.get();
        Self {
            sum: once.raw() + 2.0_f64 * twice.raw(),
            rate: f64::from(rate.hz()) / 1e6_f64,
        }
    }
}

/// The box type of [`Width`], whose values these tests give unchecked.
const WIDTH: ObjectSpec = ObjectSpec::new::<Width, 2>(
    "width~",
    "the width of its samples",
    &[],
    &[],
    &[],
    AlgorithmVersion::FIRST,
);

#[test]
fn a_factory_creates_instances_in_either_precision() {
    let factory = Factory::new::<Width, 2>();
    let rate = SampleRate::new(8_000).expect("valid rate");
    let mut out64 = [Binary64::SILENCE];
    factory
        .create::<Binary64, BLOCK_SIZE>(
            rate,
            &ParamValues::flushed(&Spec::new(WIDTH), vec![wide(0.25), wide(0.5)]),
        )
        .expect("a test build holds every engine block")
        .process(&[], &mut out64);
    assert_eq!(out64[0][0].bits(), 65.258_f64.to_bits(), "binary64");
    let mut out32 = [Binary32::SILENCE];
    factory
        .create::<Binary32, BLOCK_SIZE>(
            rate,
            &ParamValues::flushed(&Spec::new(WIDTH), vec![wide(0.25), wide(0.5)]),
        )
        .expect("a test build holds every engine block")
        .process(&[], &mut out32);
    assert_eq!(
        out32[0][0].bits(),
        u64::from(33.258_f32.to_bits()),
        "binary32"
    );
    for given in [0, 1, 3] {
        let params = vec![wide(0.25); given];
        assert!(
            factory
                .create::<Binary64, BLOCK_SIZE>(
                    rate,
                    &ParamValues::flushed(&Spec::new(WIDTH), params)
                )
                .is_none(),
            "{given} value(s) for two parameters: no instance, never an invented value"
        );
    }
    assert!(format!("{factory:?}").starts_with("Factory"), "{factory:?}");
}

/// The interpolator of ITU-R BS.1770-4, Annex 2, as the standard prints it: twelve rows of
/// the four phases.
const BS1770_ROWS: [[f64; 4]; 12] = [
    [
        0.001_708_984_375_f64,
        -0.029_174_804_687_5_f64,
        -0.018_920_898_437_5_f64,
        -0.008_300_781_25_f64,
    ],
    [
        0.010_986_328_125_f64,
        0.029_296_875_f64,
        0.033_081_054_687_5_f64,
        0.014_892_578_125_f64,
    ],
    [
        -0.019_653_320_312_5_f64,
        -0.051_757_812_5_f64,
        -0.058_227_539_062_5_f64,
        -0.026_611_328_125_f64,
    ],
    [
        0.033_203_125_f64,
        0.089_111_328_125_f64,
        0.101_562_5_f64,
        0.047_607_421_875_f64,
    ],
    [
        -0.059_448_242_187_5_f64,
        -0.166_503_906_25_f64,
        -0.200_317_382_812_5_f64,
        -0.102_294_921_875_f64,
    ],
    [
        0.137_329_101_562_5_f64,
        0.465_087_890_625_f64,
        0.779_785_156_25_f64,
        0.972_167_968_75_f64,
    ],
    [
        0.972_167_968_75_f64,
        0.779_785_156_25_f64,
        0.465_087_890_625_f64,
        0.137_329_101_562_5_f64,
    ],
    [
        -0.102_294_921_875_f64,
        -0.200_317_382_812_5_f64,
        -0.166_503_906_25_f64,
        -0.059_448_242_187_5_f64,
    ],
    [
        0.047_607_421_875_f64,
        0.101_562_5_f64,
        0.089_111_328_125_f64,
        0.033_203_125_f64,
    ],
    [
        -0.026_611_328_125_f64,
        -0.058_227_539_062_5_f64,
        -0.051_757_812_5_f64,
        -0.019_653_320_312_5_f64,
    ],
    [
        0.014_892_578_125_f64,
        0.033_081_054_687_5_f64,
        0.029_296_875_f64,
        0.010_986_328_125_f64,
    ],
    [
        -0.008_300_781_25_f64,
        -0.018_920_898_437_5_f64,
        -0.029_174_804_687_5_f64,
        0.001_708_984_375_f64,
    ],
];

#[test]
fn holds_the_true_peak_interpolator_of_the_standard_exact_in_both_precisions() {
    for (tap, row) in BS1770_ROWS.iter().enumerate() {
        for (phase, coefficient) in row.iter().enumerate() {
            let held = super::TRUE_PEAK_FILTER[phase][tap];
            assert_eq!(
                held.to_bits(),
                coefficient.to_bits(),
                "phase {phase}, tap {tap}"
            );
            // A multiple of 2^-13 below 1: exact in binary32 too.
            assert_eq!(
                f64::from(to_binary32(held)).to_bits(),
                held.to_bits(),
                "exact in binary32"
            );
            assert_eq!(
                (held * 8192.0_f64).fract().to_bits(),
                0,
                "a multiple of 2^-13"
            );
        }
    }
    assert_eq!(super::TRUE_PEAK_TAPS, 12, "48 taps in 4 phases");
}

/// The interpolator in `S`, each phase reversed: the order of a window oldest first.
fn filter<S: Sample>() -> Vec<S> {
    super::TRUE_PEAK_FILTER
        .iter()
        .flat_map(|phase| phase.iter().rev())
        .map(|tap| S::from_binary64(super::Binary64(*tap)))
        .collect()
}

fn estimates_the_true_peak_of_an_impulse_at_each_tap<S: Sample>() {
    // One sample of ±1 at tap `k` (`k` frames before the newest, the window being oldest
    // first): each phase gives its coefficient `k`, and the two samples estimated
    // themselves, 5 and 6 frames back, give 1.
    for sign in [1.0_f64, -1.0_f64] {
        for tap in 0..super::TRUE_PEAK_TAPS {
            let mut window = [S::ZERO; super::TRUE_PEAK_TAPS];
            window[super::TRUE_PEAK_TAPS.saturating_sub(1).saturating_sub(tap)] =
                S::from_binary64(super::Binary64(sign));
            let expected = if tap == 5 || tap == 6 {
                1.0_f64
            } else {
                BS1770_ROWS[tap]
                    .iter()
                    .fold(0.0_f64, |peak, coefficient| larger(peak, coefficient.abs()))
            };
            assert_eq!(
                super::true_peak(&window, &filter::<S>(), super::TRUE_PEAK_TAPS),
                S::from_binary64(super::Binary64(expected)),
                "{sign} at tap {tap}"
            );
        }
    }
}

#[test]
fn estimates_the_true_peak_of_an_impulse_at_each_tap_in_each_precision() {
    estimates_the_true_peak_of_an_impulse_at_each_tap::<Binary64>();
    estimates_the_true_peak_of_an_impulse_at_each_tap::<Binary32>();
}

#[test]
fn estimates_the_true_peak_of_any_history_as_the_largest_phase() {
    // Against a reference summing each phase in plain order: the same value up to the
    // rounding of twelve products and sums, relative 2^-48 for samples of ±1.
    let mut draws = crate::tests::splitmix::Draws::new();
    for _ in 0_u16..1_000 {
        let history: [f64; super::TRUE_PEAK_TAPS] = core::array::from_fn(|_| {
            f64::from_bits((0x3ff_u64 << 52_u32) | (draws.next() >> 12_u32)) - 1.5_f64
        });
        let reference = super::TRUE_PEAK_FILTER
            .iter()
            .map(|phase| {
                phase
                    .iter()
                    .zip(history)
                    .map(|(tap, sample)| tap * sample)
                    .fold(0.0_f64, |sum, term| sum + term)
                    .abs()
            })
            .fold(larger(history[5].abs(), history[6].abs()), larger);
        let mut window = history.map(super::Binary64);
        window.reverse();
        let estimate = super::true_peak(&window, &filter::<Binary64>(), super::TRUE_PEAK_TAPS).0;
        assert!(
            (estimate - reference).abs() <= reference * f64::EPSILON * 32.0_f64,
            "{estimate} for {reference}"
        );
    }
}

#[test]
fn needs_no_reduction_up_to_the_ceiling_and_the_exact_share_and_margin_above() {
    let ceiling = super::Binary64(0.75_f64);
    let margin = super::Kept(super::Binary64(0.000_976_562_5_f64));
    for peak in [-0.0_f64, 0.0_f64, 0.5_f64, 0.75_f64] {
        assert_eq!(
            super::reduction_needed(super::Binary64(peak), ceiling, margin)
                .0
                .0
                .to_bits(),
            0.0_f64.to_bits(),
            "{peak}: exactly +0, no margin"
        );
    }
    assert_eq!(
        super::reduction_needed(super::Binary64(1.5_f64), ceiling, margin),
        super::Kept(super::Binary64(0.500_976_562_5_f64)),
        "half taken away, and the margin"
    );
    assert_eq!(
        super::reduction_needed(
            super::Binary32(3.0_f32),
            super::Binary32(0.75_f32),
            super::Kept(super::Binary32(0.25_f32))
        ),
        super::Kept(super::Binary32(1.0_f32)),
        "in binary32"
    );
}

#[test]
fn keeps_every_need_above_zero_at_least_the_least_share() {
    // The least need above zero is the share of the peak just above the ceiling, the next
    // number up, with no margin: at least 2^-54 in binary64 and 2^-25 in binary32, far
    // above 2^-100, so `reduction_needed` keeps it without `kept`'s comparison. At every
    // ceiling of the limiter's range, -20 to 0 dBTP by hundredths of a decibel, in each
    // precision; its control, the least share met, within a factor of 4 of the bound, so
    // that the sweep reaches the regime the bound is for.
    let (least64, least32) = (libm::exp2(-54.0_f64), libm::exp2f(-25.0_f32));
    let (mut met64, mut met32) = (f64::INFINITY, f32::INFINITY);
    for hundredths in -2_000_i16..=0 {
        let ceiling = libm::pow(10.0_f64, f64::from(hundredths) / 2_000.0_f64);
        let need = super::reduction_needed(
            super::Binary64(f64::from_bits(ceiling.to_bits() + 1)),
            super::Binary64(ceiling),
            super::Kept::ZERO,
        );
        assert!(need.0.0 >= least64, "{hundredths}: {:e}", need.0.0);
        assert_eq!(super::kept(need.0), need, "{hundredths}: kept as it is");
        if need.0.0 < met64 {
            met64 = need.0.0;
        }
        let ceiling32 = libm::powf(10.0_f32, f32::from(hundredths) / 2_000.0_f32);
        let need32 = super::reduction_needed(
            super::Binary32(f32::from_bits(ceiling32.to_bits() + 1)),
            super::Binary32(ceiling32),
            super::Kept::ZERO,
        );
        assert!(
            need32.0.0 >= least32,
            "{hundredths} in binary32: {:e}",
            need32.0.0
        );
        assert_eq!(
            super::kept(need32.0),
            need32,
            "{hundredths} in binary32: kept as it is"
        );
        if need32.0.0 < met32 {
            met32 = need32.0.0;
        }
    }
    assert!(
        met64 < 4.0_f64 * least64,
        "least met in binary64: {met64:e}"
    );
    assert!(
        met32 < 4.0_f32 * least32,
        "least met in binary32: {met32:e}"
    );
}

#[test]
fn needs_everything_and_the_margin_taken_away_from_a_peak_beyond_the_format() {
    // A true peak that overflowed to infinity, from finite samples whose interpolated sum
    // exceeds the largest value, needs the whole signal taken away and the margin, never
    // none.
    assert_eq!(
        super::reduction_needed(
            super::Binary64(f64::INFINITY),
            super::Binary64(0.75_f64),
            super::Kept(super::Binary64(0.25_f64))
        ),
        super::Kept(super::Binary64(1.25_f64)),
        "in binary64"
    );
    assert_eq!(
        super::reduction_needed(
            super::Binary32(f32::INFINITY),
            super::Binary32(0.75_f32),
            super::Kept(super::Binary32(0.25_f32))
        ),
        super::Kept(super::Binary32(1.25_f32)),
        "in binary32"
    );
}

/// The true-peak estimate of a phase of four unit taps over `[largest, negative, largest,
/// negative]`: the reduction order adds the first and third terms, then the second and
/// fourth, which overflow to opposite infinities, whose sum is NaN.
fn estimates_a_phase_overflowing_both_ways_as_infinite<S: Sample>(largest: S, negative: S) {
    let one = S::from_binary64(super::Binary64(1.0_f64));
    let estimate = super::true_peak(&[largest, negative, largest, negative], &[one; 4], 4);
    assert!(
        !estimate.is_finite() && estimate > S::ZERO,
        "an infinite peak, never one a NaN sum leaves out"
    );
}

#[test]
fn estimates_a_phase_overflowing_both_ways_as_infinite_in_each_precision() {
    estimates_a_phase_overflowing_both_ways_as_infinite(
        super::Binary64(f64::MAX),
        super::Binary64(f64::MIN),
    );
    estimates_a_phase_overflowing_both_ways_as_infinite(
        super::Binary32(f32::MAX),
        super::Binary32(f32::MIN),
    );
}

#[test]
fn keeps_a_share_of_its_way_per_frame_at_every_rate() {
    // The mode crossfade's keep per frame, `exp(-1 / frames)` of 20 ms, is a share: zero or
    // at least `2^-100`, at most 1, at every rate the engine accepts, so that a share decayed
    // by it stays at most what it was (`Share::decayed`); each rate computed, not sampled.
    let least = libm::exp2(-100.0_f64);
    let (mut rates, mut outside) = (0_u32, Vec::new());
    for hz in SampleRate::MIN..=SampleRate::MAX {
        let keep = super::limiter::fade_keep(SampleRate::new(hz).expect("a rate"))
            .value()
            .raw();
        if !(keep.to_bits() == 0 || (least..=1.0_f64).contains(&keep)) {
            outside.push((hz, keep));
        }
        rates += 1;
    }
    assert_eq!(outside, Vec::<(u32, f64)>::new(), "keeps outside a share");
    assert_eq!(rates, 384_000 - 8_000 + 1, "every rate, counted apart");
}

#[test]
fn complements_a_share_within_its_bounds() {
    // `1 - s` of a share is a share: 1 for 0 and for the least share, `2^-100` (`1 - 2^-100`
    // rounds to 1), 0 for 1, and `2^-53` for the largest share below 1, the least non-zero
    // complement, far above `2^-100`.
    let least = libm::exp2(-100.0_f64);
    for (share, complement) in [
        (0.0_f64, 1.0_f64),
        (least, 1.0_f64),
        (0.25_f64, 0.75_f64),
        (0.5_f64, 0.5_f64),
        (1.0_f64 - libm::exp2(-53.0_f64), libm::exp2(-53.0_f64)),
        (1.0_f64, 0.0_f64),
    ] {
        assert_eq!(
            super::Share(super::Binary64(share))
                .complement()
                .value()
                .raw()
                .to_bits(),
            complement.to_bits(),
            "{share:e}"
        );
    }
}

#[test]
fn crossfades_reductions_down_to_the_least_kept() {
    let (quarter, half) = (super::Binary64(0.25_f64), super::Binary64(0.5_f64));
    // Below the least value kept, `2^-100`, a crossfaded reduction is zero; at it, kept.
    let least = libm::exp2(-100.0_f64);
    assert_eq!(
        super::crossfaded(half, super::Share(quarter)),
        super::Kept(super::Binary64(0.125_f64)),
        "a crossfaded reduction"
    );
    assert_eq!(
        super::crossfaded(super::Binary64(least), super::Share(half))
            .0
            .0
            .to_bits(),
        0.0_f64.to_bits(),
        "below the least value kept, zero"
    );
    assert_eq!(
        super::crossfaded(super::Binary64(2.0_f64 * least), super::Share(half))
            .0
            .0,
        least,
        "at the least value kept, kept"
    );
}

#[test]
fn decays_approaches_shares_and_complements_reductions() {
    assert_eq!(
        super::decayed(
            super::Kept(super::Binary64(0.5_f64)),
            super::Binary64(0.5_f64)
        ),
        super::Kept(super::Binary64(0.25_f64)),
        "kept"
    );
    assert_eq!(
        super::decayed(
            super::Kept(super::Binary64(f64::MIN_POSITIVE)),
            super::Binary64(0.5_f64)
        )
        .0
        .0
        .to_bits(),
        0,
        "flushed to zero, never stalling"
    );
    assert_eq!(
        super::decayed(
            super::Kept(super::Binary32(f32::MIN_POSITIVE)),
            super::Binary32(0.5_f32)
        )
        .0
        .0
        .to_bits(),
        0,
        "in binary32 too"
    );
    assert_eq!(
        super::approached(
            super::Kept(super::Binary64(0.25_f64)),
            super::Kept(super::Binary64(0.75_f64)),
            super::Binary64(0.5_f64)
        ),
        super::Kept(super::Binary64(0.5_f64)),
        "halfway"
    );
    assert_eq!(
        super::approached(
            super::Kept(super::Binary64(0.75_f64)),
            super::Kept(super::Binary64(0.25_f64)),
            super::Binary64(0.25_f64)
        ),
        super::Kept(super::Binary64(0.625_f64)),
        "downward too"
    );
    assert_eq!(
        super::Share(super::Binary64(0.25_f64)).complement(),
        super::Share(super::Binary64(0.75_f64)),
        "one minus"
    );
    assert_eq!(
        super::Share(super::Binary64(0.5_f64)).decayed(super::Share(super::Binary64(0.25_f64))),
        super::Share(super::Binary64(0.125_f64)),
        "a share decayed"
    );
    assert_eq!(
        super::Kept(super::Binary64(0.25_f64)).larger(super::Kept(super::Binary64(0.5_f64))),
        super::Kept(super::Binary64(0.5_f64)),
        "the larger, second"
    );
    assert_eq!(
        super::Kept(super::Binary64(0.5_f64)).larger(super::Kept(super::Binary64(0.25_f64))),
        super::Kept(super::Binary64(0.5_f64)),
        "the larger, first"
    );
    assert_eq!(
        super::with_gain(super::Binary64(-0.5_f64), super::Binary64(0.75_f64)),
        super::Binary64(-0.375_f64),
        "a sample times its gain"
    );
    assert_eq!(
        super::with_gain(super::Binary64(f64::MIN_POSITIVE), super::Binary64(0.5_f64))
            .0
            .to_bits(),
        0,
        "a normal sample reduced to a subnormal is flushed"
    );
    assert_eq!(
        super::gain(super::Binary64(0.25_f64)),
        super::Binary64(0.75_f64),
        "one minus the reduction"
    );
    assert_eq!(
        super::gain(super::Binary64(1.5_f64)).0.to_bits(),
        0,
        "a reduction past all of the signal takes all of it, a positive zero"
    );
    assert_eq!(
        super::gain(super::Binary64(1.0_f64)).0.to_bits(),
        0,
        "all of it, a positive zero"
    );
}

#[test]
fn accumulates_and_slides_the_hann_sums_as_the_exact_sums_of_the_window() {
    // Over random reductions in [0, 1), at several lengths, as the limiter keeps them: the
    // sums slid frame by frame, and replaced every `length` frames by the sums accumulated
    // over that run, each value at the position it holds at the run's last frame (`added`),
    // so never slid more than `length - 1` times since they were exact; each against the
    // window's sums computed apart in binary64 (the plain sum, and the sums of each value
    // times the cosine and the sine of `2π (k + 1) / (length + 1)` at its position `k`, by
    // libm), within the bounds derived for them, the reference's error included
    // (`hann_sums_bounds`); a window of ones has a mean of one, within the turning parts'
    // bound over `length + 1` and the mean's three roundings.
    // The bounds read `V`, the largest value the sums carried since they were exact: the window
    // and the `length - 1` values before it. A falling window of two frames, 0.99 then 0.01,
    // 0.02 and 0.01, whose slid sum carries the rounding of 0.99 after it left (2.78e-17
    // against the 2.22e-17 a bound from the window alone allows), is run beside the drawn ones.
    let mut draws = crate::tests::splitmix::Draws::new();
    let mut runs: Vec<(usize, Vec<f64>)> = [1_usize, 2, 7, 72, 300]
        .into_iter()
        .map(|length| {
            let values = (0..length * 5)
                .map(|_| f64::from_bits((0x3ff_u64 << 52_u32) | (draws.next() >> 12_u32)) - 1.0_f64)
                .collect();
            (length, values)
        })
        .collect();
    runs.push((2, vec![0.99_f64, 0.01_f64, 0.02_f64, 0.01_f64]));
    for (length, values) in runs {
        let phasor: Vec<(Binary64, Binary64)> = (1..=length)
            .map(|steps| super::limiter::turned(steps, length))
            .collect();
        let span = f64::from(u32::try_from(length + 1).expect("small"));
        let angle = |position: usize| {
            core::f64::consts::TAU * f64::from(u32::try_from(position + 1).expect("small")) / span
        };
        let turn = phasor[0];
        let mut sums = super::HannSums::<Binary64>::ZERO;
        let mut next = super::HannSums::<Binary64>::ZERO;
        for (index, value) in values.iter().enumerate() {
            let oldest = index
                .checked_sub(length)
                .map_or(0.0_f64, |earlier| values[earlier]);
            // The position this value holds at the end of its run of `length` frames.
            let position = length - 1 - index % length;
            next = next.added(super::Binary64(*value), phasor[position]);
            let window =
                (0..length).map(|back| index.checked_sub(back).map_or(0.0_f64, |at| values[at]));
            let exact = (
                window.clone().sum::<f64>(),
                window
                    .clone()
                    .enumerate()
                    .map(|(back, term)| term * libm::cos(angle(back)))
                    .sum::<f64>(),
                window
                    .enumerate()
                    .map(|(back, term)| term * libm::sin(angle(back)))
                    .sum::<f64>(),
            );
            let largest = (0..2 * length - 1)
                .map(|back| index.checked_sub(back).map_or(0.0_f64, |at| values[at]))
                .fold(0.0_f64, larger);
            let (plain, turning) = hann_sums_bounds(length, largest);
            let close = |computed: super::HannSums<Binary64>, what: &str| {
                for (got, wanted, bound) in [
                    (computed.sum.0, exact.0, plain),
                    (computed.real.0, exact.1, turning),
                    (computed.imaginary.0, exact.2, turning),
                ] {
                    assert!(
                        (got - wanted).abs() <= bound,
                        "{length}, frame {index}, {what}: {got} and {wanted}, {bound} allowed"
                    );
                }
            };
            if position == 0 {
                close(next, "accumulated");
                (sums, next) = (next, super::HannSums::ZERO);
            } else {
                sums = sums.advanced(super::Binary64(*value), super::Binary64(oldest), turn);
                close(sums, "slid");
            }
        }
        // A window of ones: the Hann weights sum to `length + 1`, so the mean is one.
        let ones = (0..length).fold(super::HannSums::<Binary64>::ZERO, |partial, position| {
            partial.added(super::Binary64(1.0_f64), phasor[position])
        });
        let mean = ones.smoothed(super::limiter::scale(length)).0;
        let (_, turning) = hann_sums_bounds(length, 1.0_f64);
        let within = turning / f64::from(u32::try_from(length + 1).expect("small"))
            + 3.0_f64 * libm::exp2(-53.0_f64);
        assert!(
            (mean - 1.0_f64).abs() <= within,
            "{length}: the mean of ones is {mean}, within {within}"
        );
    }
}

#[test]
fn computes_the_limiter_coefficients_from_its_settings() {
    use super::limiter::{amplitude, fast_release, frames, keep, scale, step};
    let rate = SampleRate::new(48_000).expect("a rate");
    assert_eq!(
        frames(super::Binary64(1.5_f64), rate),
        72,
        "1.5 ms at 48 kHz"
    );
    assert_eq!(
        frames(super::Binary64(0.01_f64), rate),
        1,
        "at least one frame"
    );
    assert_eq!(
        frames(super::Binary64(1.0_f64 / 96.0_f64), rate),
        1,
        "half a frame rounds up"
    );
    assert_eq!(
        frames(super::Binary64(f64::NAN), rate),
        usize::MAX,
        "no count saturates"
    );
    // e^-1, computed apart; libm's exp is within an ulp of it.
    assert!(
        (keep(super::Binary64(1000.0_f64 / 48_000.0_f64), rate).0 - 0.367_879_441_171_442_33_f64)
            .abs()
            <= f64::EPSILON,
        "one frame's constant keeps 1/e"
    );
    // e^-0.5, computed apart.
    assert!(
        (keep(super::Binary64(2000.0_f64 / 48_000.0_f64), rate).0 - 0.606_530_659_712_633_4_f64)
            .abs()
            <= f64::EPSILON,
        "two frames' constant keeps e^-1/2"
    );
    assert_eq!(
        step(super::Binary64(0.25_f64)),
        super::Binary64(0.75_f64),
        "the gap closed"
    );
    assert_eq!(
        amplitude(super::Binary64(0.0_f64)),
        super::Binary64(1.0_f64),
        "0 dB"
    );
    assert!(
        (amplitude(super::Binary64(-20.0_f64)).0 - 0.1_f64).abs() < 1e-15_f64,
        "-20 dB"
    );
    assert!(
        (amplitude(super::Binary64(-1.0_f64)).0 - 0.891_250_938_133_745_6_f64).abs() < 1e-15_f64,
        "-1 dBTP"
    );
    assert_eq!(
        fast_release(
            super::Binary64(100.0_f64),
            super::Binary64(0.0_f64),
            super::Binary64(10.0_f64)
        ),
        super::Binary64(100.0_f64),
        "fixed"
    );
    assert_eq!(
        fast_release(
            super::Binary64(100.0_f64),
            super::Binary64(1.0_f64),
            super::Binary64(10.0_f64)
        ),
        super::Binary64(10.0_f64),
        "a tenth"
    );
    assert_eq!(scale(3), super::Binary64(0.25_f64), "one over four");
}

#[test]
fn derives_the_limiter_margin_from_the_window() {
    use super::limiter::margin;
    // 64 units of 2^-53 per frame, exactly: 2^-47 per frame, written apart.
    for (frames, expected) in [
        (1_usize, 7.105_427_357_601_002e-15_f64),
        (4, 2.842_170_943_040_401e-14_f64),
        (72, 5.115_907_697_472_721e-13_f64),
        (1_920, 1.364_242_052_659_392_4e-11_f64),
    ] {
        assert_eq!(
            margin(frames).value().0.to_bits(),
            expected.to_bits(),
            "{frames} frames"
        );
    }
    // It covers the control path's roundings, ρ = (43 frames + 3) units of 2^-53, at every
    // window of the ranges, from the shortest (0.5 ms at 8 kHz, 4 frames) to the longest
    // (5 ms at 384 kHz, 1,920): the `limiter_roundings` of the measurements' vectors, which
    // the oracle reads too, each also computed apart.
    let vectors: serde_json::Value =
        serde_json::from_str(MEASUREMENT_VECTORS).expect("the measurements' vectors");
    let roundings = vectors["limiter_roundings"].as_array().expect("roundings");
    let frames_of = |vector: &serde_json::Value| {
        usize::try_from(vector["frames"].as_u64().expect("frames")).expect("small")
    };
    assert_eq!(
        roundings.iter().map(frames_of).collect::<Vec<_>>(),
        [1_usize, 4, 72, 1_920],
        "the windows"
    );
    assert!(
        roundings
            .iter()
            .map(frames_of)
            .any(|frames| frames == longest_window()),
        "the vectors reach the longest window, {}",
        longest_window()
    );
    for vector in roundings {
        let frames = frames_of(vector);
        // In units of 2^-53, an integer, so that no decimal is parsed.
        let units = u32::try_from(vector["units"].as_u64().expect("units")).expect("small");
        let rounding = f64::from(units) * libm::exp2(-53.0_f64);
        assert_eq!(
            rounding.to_bits(),
            crate::tests::rounding_of(frames).to_bits(),
            "{frames} frames"
        );
        assert!(margin(frames).value().0 > rounding, "{frames} frames");
    }
}

/// The known-answer vectors of the measurements (`spec/measurements.md`), whose
/// `limiter_roundings` hold the limiter's control-path rounding `ρ`.
const MEASUREMENT_VECTORS: &str = include_str!("../../../spec/measurement-vectors.json");

#[test]
fn rounds_toward_zero_into_each_precision() {
    let toward = |value: f64| Binary32::toward_zero(super::Binary64(value)).raw();
    // Binary64 keeps every value, its bits.
    for value in [
        0.1_f64,
        -0.1_f64,
        -0.0_f64,
        f64::MAX,
        f64::MIN_POSITIVE / 2.0_f64,
    ] {
        assert_eq!(
            Binary64::toward_zero(super::Binary64(value)).0.to_bits(),
            value.to_bits(),
            "{value}"
        );
    }
    // 0.1 lies below its nearest binary32 (0.100000001490116), so it steps one toward zero;
    // 0.891250938133745 lies above its nearest (0.891250908374786), which is kept; 0.5 is
    // exact.
    for (value, expected) in [
        (0.1_f64, 0.099_999_994_f32),
        (-0.1_f64, -0.099_999_994_f32),
        (0.891_250_938_133_745_6_f64, 0.891_250_9_f32),
        (-0.891_250_938_133_745_6_f64, -0.891_250_9_f32),
        (0.5_f64, 0.5_f32),
        (-0.5_f64, -0.5_f32),
        // Beyond the largest binary32, whose nearest is infinite: the largest.
        (f64::MAX, f32::MAX),
        (f64::MIN, f32::MIN),
        // An infinity is no number beyond the format: it stays one.
        (f64::INFINITY, f32::INFINITY),
        (f64::NEG_INFINITY, f32::NEG_INFINITY),
        // Below the smallest subnormal: a zero of its sign.
        (1e-50_f64, 0.0_f32),
        (-1e-50_f64, -0.0_f32),
        (0.0_f64, 0.0_f32),
        (-0.0_f64, -0.0_f32),
        // Just above the smallest subnormal, whose nearest it is: kept.
        (1.5e-45_f64, f32::from_bits(1)),
        // Just below it, rounded up to it by the nearest: a zero.
        (1.3e-45_f64, 0.0_f32),
    ] {
        assert_eq!(toward(value).to_bits(), expected.to_bits(), "{value}");
    }
    assert!(toward(f64::NAN).is_nan(), "a NaN stays one");
}

#[test]
fn rounds_to_counts_exactly_or_refuses() {
    for (raw, count) in [
        (0.0_f64, Some(0)),
        (-0.0_f64, Some(0)),
        (-0.4_f64, Some(0)),
        (0.49_f64, Some(0)),
        (0.5_f64, Some(1)),
        (1.5_f64, Some(2)),
        (2.5_f64, Some(3)),
        (1_920.0_f64, Some(1_920)),
        (2_147_483_648.0_f64, Some(2_147_483_648)),
        (4_294_967_295.0_f64, Some(u32::MAX)),
        (4_294_967_295.4_f64, Some(u32::MAX)),
        (4_294_967_295.5_f64, None),
        (-0.5_f64, None),
        (f64::NAN, None),
        (f64::INFINITY, None),
    ] {
        assert_eq!(super::Binary64(raw).rounded_count(), count, "{raw}");
    }
    assert_eq!(Binary64::from_count(0), super::Binary64(0.0_f64), "zero");
    assert_eq!(
        Binary64::from_count(1_920),
        super::Binary64(1_920.0_f64),
        "a count"
    );
    assert_eq!(
        Binary64::from_count(usize::MAX),
        super::Binary64(f64::from(u32::MAX)),
        "saturates"
    );
}

#[test]
fn computes_the_bessel_function_of_the_kaiser_window() {
    use super::limiter::bessel_i0;
    // Known values of I0, computed apart.
    for (x, value) in [
        (0.0_f64, 1.0_f64),
        (1.0_f64, 1.266_065_877_752_008_4_f64),
        (2.5_f64, 3.289_839_144_050_123_f64),
        (5.0_f64, 27.239_871_823_604_442_f64),
        // The largest argument its terms are counted for.
        (10.0_f64, 2_815.716_628_466_254_4_f64),
    ] {
        let computed = bessel_i0(super::Binary64(x)).0;
        assert!(
            (computed - value).abs() <= value * 4.0_f64 * f64::EPSILON,
            "I0({x}) = {computed}"
        );
    }
}

#[test]
fn keeps_the_sign_of_zeros_as_documented() {
    let (plus, minus) = (super::Binary64(0.0_f64), super::Binary64(-0.0_f64));
    assert_eq!(
        super::magnitude(plus).0.to_bits(),
        0.0_f64.to_bits(),
        "+0 stays +0"
    );
    assert_eq!(
        super::magnitude(minus).0.to_bits(),
        (-0.0_f64).to_bits(),
        "-0 keeps its sign"
    );
    assert_eq!(
        super::magnitude(super::Binary64(-2.0_f64)),
        super::Binary64(2.0_f64),
        "negated"
    );
    assert_eq!(
        super::larger(plus, minus).0.to_bits(),
        0.0_f64.to_bits(),
        "the first when equal"
    );
    assert_eq!(
        super::larger(minus, plus).0.to_bits(),
        (-0.0_f64).to_bits(),
        "the first when equal"
    );
    let (one, two) = (super::Binary64(1.0_f64), super::Binary64(2.0_f64));
    assert_eq!(super::smaller(one, two), one, "the first, smaller");
    assert_eq!(super::smaller(two, one), one, "the second, smaller");
    assert_eq!(
        super::smaller(plus, minus).0.to_bits(),
        0.0_f64.to_bits(),
        "the first when equal"
    );
    assert_eq!(
        super::smaller(minus, plus).0.to_bits(),
        (-0.0_f64).to_bits(),
        "the first when equal"
    );
}

/// The Kaiser-windowed sinc interpolator, written apart from the math layer's: point `m`
/// of `phases × taps`, `u = (m - c) / phases` input frames from the centre `c`, is
/// `sin(π u) / (π u) × I0(β √(1 - ((m - c)/c)²)) / I0(β)`, I0 summed over sixty terms; tap
/// `k` of phase `p` is point `k × phases + p`, each phase then divided by its sum.
fn reference_interpolator(phases: usize, taps: usize, beta: f64) -> Vec<f64> {
    let bessel = |x: f64| {
        // Sixty terms: far past convergence for arguments up to 10.
        let (mut term, mut sum) = (1.0_f64, 1.0_f64);
        for order in 1_u32..=60 {
            let ratio = x / 2.0_f64 / f64::from(order);
            term *= ratio * ratio;
            sum += term;
        }
        sum
    };
    let count = |value: usize| f64::from(u32::try_from(value).expect("small"));
    let centre = (count(phases.saturating_mul(taps)) - 1.0_f64) / 2.0_f64;
    let mut all = Vec::new();
    for phase in 0..phases {
        let row: Vec<f64> = (0..taps)
            .map(|tap| {
                let offset = count(tap.saturating_mul(phases).saturating_add(phase)) - centre;
                let angle = core::f64::consts::PI * offset / count(phases);
                let ratio = offset / centre;
                libm::sin(angle) / angle * bessel(beta * libm::sqrt(1.0_f64 - ratio * ratio))
                    / bessel(beta)
            })
            .collect();
        let gain = row.iter().fold(0.0_f64, |sum, tap| sum + tap);
        all.extend(row.iter().map(|tap| tap / gain));
    }
    all
}

#[test]
fn computes_the_windowed_interpolators_as_their_formula() {
    for (phases, taps, beta) in [
        (4_usize, 32_usize, 2.5_f64),
        (8, 128, 5.0_f64),
        (2, 6, 1.0_f64),
    ] {
        let computed = super::limiter::interpolator(phases, taps, super::Binary64(beta));
        let reference = reference_interpolator(phases, taps, beta);
        assert_eq!(computed.len(), reference.len(), "{phases} × {taps}");
        for (index, (one, other)) in computed.iter().zip(&reference).enumerate() {
            assert!(
                (one.0 - other).abs() <= 1e-14_f64,
                "{phases} × {taps}, point {index}: {} and {other}",
                one.0
            );
        }
    }
}

#[test]
fn checks_the_frames_after_the_last_eight() {
    // An engine block that is no whole number of eights: its last frames are checked one by
    // one, a non-finite one among them seen.
    let finite: [Binary64; 3] = [Binary64::ONE; 3];
    assert!(super::all_finite(&finite), "finite");
    let mut last = finite;
    last[2] = Binary64::from_raw(f64::NAN);
    assert!(!super::all_finite(&last), "a NaN in the last frames");
    let mut narrow: [Binary32; 11] = [Binary32::from_raw(1.0_f32); 11];
    assert!(super::all_finite(&narrow), "finite, binary32");
    narrow[10] = Binary32::from_raw(f32::INFINITY);
    assert!(
        !super::all_finite(&narrow),
        "an infinity after the first eight"
    );
}

#[test]
fn keeps_no_value_below_the_least_and_says_where_it_lies() {
    // `T = 2^-100`, written as its own decimal: `2^-53` times `64 × 2^-53`, the margin of the
    // shortest window and the least positive need (`super::limiter::margin(1)`), and `2^922`
    // times the smallest normal number.
    let least = libm::exp2(-100.0_f64);
    assert_eq!(super::LEAST_KEPT.0.to_bits(), least.to_bits(), "2^-100");
    assert_eq!(
        super::limiter::margin(1).value().0 * libm::exp2(-53.0_f64),
        least,
        "2^-53 times the least margin"
    );
    // Its domain, the values of the control path, zero or above (`decayed`, `approached` and
    // the crossfade's product of values zero or above): a zero of either sign is +0; and
    // outside it, a negative value is +0 too, an infinity kept, and a NaN of either sign
    // kept as it is, bit for bit, as its doc says (no value of the control path is one).
    for (value, kept) in [
        (f64::NAN, f64::NAN),
        (-f64::NAN, -f64::NAN),
        (-1.0_f64, 0.0_f64),
        (f64::INFINITY, f64::INFINITY),
        (-0.0_f64, 0.0_f64),
        (0.0_f64, 0.0_f64),
        (least * (1.0_f64 - libm::exp2(-53.0_f64)), 0.0_f64),
        (least, least),
        (0.5_f64, 0.5_f64),
    ] {
        assert_eq!(
            super::kept(super::Binary64(value)).0.0.to_bits(),
            kept.to_bits(),
            "{value:e}"
        );
    }
    let least32 = libm::exp2f(-100.0_f32);
    for (value, kept) in [
        (f32::NAN, f32::NAN),
        (least32 * (1.0_f32 - libm::exp2f(-24.0_f32)), 0.0_f32),
        (least32, least32),
    ] {
        assert_eq!(
            super::kept(super::Binary32(value)).0.0.to_bits(),
            kept.to_bits(),
            "{value:e} in binary32"
        );
    }
    // A decay and an approach end at zero below it, from the least value kept: halved, or
    // moved down by half toward zero.
    let (least, half) = (
        super::Kept(super::Binary64(least)),
        super::Binary64(0.5_f64),
    );
    assert_eq!(super::decayed(least, half).0.0.to_bits(), 0, "decayed");
    assert_eq!(
        super::approached(least, super::Kept::ZERO, half)
            .0
            .0
            .to_bits(),
        0,
        "approached"
    );
}

#[test]
fn turns_no_phasor_part_below_two_to_the_minus_55_up_to_the_longest_window() {
    // The least factors of the limiter's control path (`spec/measurements.md`, "The true-peak
    // limiter", step 7): every part of every phasor a window of up to the longest
    // ([`longest_window`], the largest maximum lookahead at the highest rate) turns, its step's
    // included (one step of the window), is zero or at least `2^-55` in magnitude, the nearest a
    // computed angle comes to a quarter or a half turn, and neither part of a step is zero; and the
    // least Hann weight of the longest window `L`, `(1 - cos(2π / (L + 1))) / (L + 1)`, computed
    // apart, is above `2^-29`.
    let least = libm::exp2(-55.0_f64);
    let longest = longest_window();
    for length in 1..=longest {
        for steps in 1..=length {
            let (cos, sin) = super::limiter::turned(steps, length);
            // The bits of `libm`'s cosine and sine of the angle computed in plain binary64,
            // which audio-testkit's
            // `turns_every_phasor_part_within_an_ulp_up_to_the_longest_window` holds within an
            // ulp of the exact ones.
            let angle = core::f64::consts::TAU * f64::from(u32::try_from(steps).expect("small"))
                / f64::from(u32::try_from(length + 1).expect("small"));
            assert_eq!(
                (cos.0.to_bits(), sin.0.to_bits()),
                (libm::cos(angle).to_bits(), libm::sin(angle).to_bits()),
                "{steps} steps of {length} frames"
            );
            if steps == 1 {
                assert!(
                    cos.0 != 0.0_f64 && sin.0 != 0.0_f64,
                    "the step of {length} frames: {cos:?}, {sin:?}"
                );
            }
            for part in [cos.0, sin.0] {
                assert!(
                    part == 0.0_f64 || part.abs() >= least,
                    "{steps} steps of {length} frames: {part:e}"
                );
            }
        }
    }
    let span = f64::from(u32::try_from(longest + 1).expect("small"));
    let weight = (1.0_f64 - libm::cos(core::f64::consts::TAU / span)) / span;
    assert!(weight > libm::exp2(-29.0_f64), "{weight:e}");
}

#[test]
fn counts_the_frames_of_a_release_to_zero() {
    use super::limiter::{keep, rest_frames, step};
    use crate::Setting;
    // `71 / share` rounded to the nearest, plus 2, written apart; none for no share.
    assert_eq!(rest_frames(super::Binary64(0.5_f64)), 144, "142 and 2");
    assert_eq!(
        rest_frames(super::Binary64(1.0_f64 / 80.0_f64)),
        5_682,
        "5,680 and 2"
    );
    assert_eq!(
        rest_frames(super::Binary64(0.0_f64)),
        u64::MAX,
        "no share: never"
    );
    // The premise of step 6's slack (`spec/measurements.md`, "The true-peak limiter"), at
    // every rate of the matrix, from the settings' ranges (the domain, read from the code on
    // purpose; the decay below is the test's own): `(2M - 1.5)c < 1` and
    // `(K - 2M)(c - 5u) > ln((1 + 2^-30)·2^100)`, `M` the largest maximum lookahead in frames
    // (counted apart), `c = 1 - exp(-1/f)` the share of the shortest release, `f` its frames,
    // computed apart, `K` the rest's count and `u = 2^-53`. A maximum lookahead widened to
    // 10 ms against a 10 ms release breaks the first.
    let unit = libm::exp2(-53.0_f64);
    let needed = libm::log((1.0_f64 + libm::exp2(-30.0_f64)) * libm::exp2(100.0_f64));
    let (shortest, longest) = Setting::Release.range();
    let (_, most) = Setting::MaximumLookahead.range();
    for rate in rates() {
        let hz = rate.hz();
        let maximum =
            f64::from(u32::try_from(frames_of_duration(most.raw(), rate)).expect("small"));
        let release = f64::from(hz) * shortest.raw() / 1_000.0_f64;
        let share = 1.0_f64 - libm::exp(-1.0_f64 / release);
        let product = (2.0_f64 * maximum - 1.5_f64) * share;
        assert!(product < 1.0_f64, "{hz} Hz: (2M - 1.5)c = {product}");
        let count = rest_frames(step(keep(shortest, rate)));
        let count = f64::from(u32::try_from(count).expect("a count"));
        let slack = (count - 2.0_f64 * maximum) * (share - 5.0_f64 * unit);
        assert!(
            slack > needed,
            "{hz} Hz: n(c - 5u) = {slack} against {needed}"
        );
    }
    // At the shortest release at the lowest rate and the longest at the highest (from the
    // ranges: 10 ms at 8 kHz and 1,000 ms at 384 kHz today), a slow stage and a fast stage at
    // the same share, from the largest value a stage holds, `1 + 2^-30` (step 2), reach zero
    // within those frames less twice the largest maximum lookahead there (5 ms today, its
    // frames counted apart), the frames a hold and a window's released reductions outlast a
    // need, the slack the rest's count leaves (step 6); and not within nine tenths of them
    // (the count is not loose by more).
    for (release, hz) in [(shortest, SampleRate::MIN), (longest, SampleRate::MAX)] {
        let rate = SampleRate::new(hz).expect("a rate");
        let maximum = u64::try_from(frames_of_duration(most.raw(), rate)).expect("small");
        let kept = keep(release, rate);
        let share = step(kept);
        let frames = rest_frames(share) - 2 * maximum;
        let largest = super::Kept(super::Binary64(1.0_f64 + libm::exp2(-30.0_f64)));
        let (mut slow, mut fast) = (largest, largest);
        for frame in 1..=frames {
            slow = super::approached(slow, super::Kept::ZERO, share);
            fast = super::decayed(fast, kept);
            if frame == frames * 9 / 10 {
                assert!(
                    slow.0.0 > 0.0_f64 && fast.0.0 > 0.0_f64,
                    "{release:?} at {hz} Hz: not zero at {frame}"
                );
            }
        }
        assert_eq!(
            (slow.0.0.to_bits(), fast.0.0.to_bits()),
            (0, 0),
            "{release:?} at {hz} Hz: zero within {frames} frames"
        );
    }
}

/// `body` run as on a host of the mode `host`, the one call of `as_host` in this file: the
/// forced mode is test support, which Clippy refuses anywhere else (`clippy.toml`), so this
/// expectation also proves the lint fires. Gives the mode read back, as `as_host` does.
#[expect(
    clippy::disallowed_methods,
    reason = "the rounding just before a flush point is measured under each host's flush mode on purpose, through this helper only"
)]
fn on_host<R>(host: fpenv::host::Word, body: impl FnOnce() -> R) -> (fpenv::host::Word, R) {
    fpenv::host::as_host(host, body)
}

/// The half of the range [2^-126 − 2^-150, 2^-126) (binary64: [2^-1022 − 2^-1075, 2^-1022))
/// an exact result lies in, which decides what a flush that tells tininess after rounding
/// gives: x86's FTZ, and aarch64's FZ with AH set, round the exact value to the format's
/// precision as if the exponent had no lower limit, then flush it if it is still below the
/// smallest normal.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Half {
    /// [2^-126 − 2^-150, 2^-126 − 2^-151): rounded to the precision, it stays below 2^-126
    /// (its lower end exactly so), so every flush gives a zero of its sign.
    Lower,
    /// [2^-126 − 2^-151, 2^-126): rounded to the precision, it reaches 2^-126 (its lower end
    /// a tie, rounded to even, up), so only a flush that tells tininess before rounding
    /// gives a zero.
    Upper,
}

/// A reduced sample whose exact value lies just below the smallest normal of its format,
/// each sign: the bits of the sample and of the gain, the half of the range it lies in,
/// then the bits of the smallest normal of that sign. The products and their halves are
/// checked apart from the code under test, in [`reduces_into_the_rounding_range_exactly`].
struct BelowNormal {
    /// The sample's bits, widened to 64.
    sample: u64,
    /// The gain's bits, widened to 64.
    gain: u64,
    /// The half of the range the exact product lies in.
    half: Half,
    /// The smallest normal of the product's sign: what IEEE arithmetic gives.
    normal: u64,
    /// A zero of the product's sign: what a flush gives, in either half before rounding,
    /// in the lower half after.
    zero: u64,
}

/// The binary32 cases, each sign: 2^-126 · (1 − 2^-24), the range's lower end, exact in 24
/// bits; (2^-126 + 1449 · 2^-149) · (1 − 2898 · 2^-24), inside the lower half; and
/// (2^-126 + 2^-149) · (1 − 2^-23) = 2^-126 · (1 − 2^-46), inside the upper half.
const BELOW_NORMAL_32: [BelowNormal; 6] = [
    BelowNormal {
        sample: 0x0080_0000,
        gain: 0x3f7f_ffff,
        half: Half::Lower,
        normal: 0x0080_0000,
        zero: 0,
    },
    BelowNormal {
        sample: 0x0080_05a9,
        gain: 0x3f7f_f4ae,
        half: Half::Lower,
        normal: 0x0080_0000,
        zero: 0,
    },
    BelowNormal {
        sample: 0x0080_0001,
        gain: 0x3f7f_fffe,
        half: Half::Upper,
        normal: 0x0080_0000,
        zero: 0,
    },
    BelowNormal {
        sample: 0x8080_0000,
        gain: 0x3f7f_ffff,
        half: Half::Lower,
        normal: 0x8080_0000,
        zero: 0x8000_0000,
    },
    BelowNormal {
        sample: 0x8080_05a9,
        gain: 0x3f7f_f4ae,
        half: Half::Lower,
        normal: 0x8080_0000,
        zero: 0x8000_0000,
    },
    BelowNormal {
        sample: 0x8080_0001,
        gain: 0x3f7f_fffe,
        half: Half::Upper,
        normal: 0x8080_0000,
        zero: 0x8000_0000,
    },
];

/// The binary64 cases, each sign: 2^-1022 · (1 − 2^-53), the range's lower end, exact in 53
/// bits; (2^-1022 + (2^25 + 1) · 2^-1074) · (1 − (2^26 + 2) · 2^-53), inside the lower
/// half; and (2^-1022 + 2^-1074) · (1 − 2^-52) = 2^-1022 · (1 − 2^-104), inside the upper
/// half.
const BELOW_NORMAL_64: [BelowNormal; 6] = [
    BelowNormal {
        sample: 0x0010_0000_0000_0000,
        gain: 0x3fef_ffff_ffff_ffff,
        half: Half::Lower,
        normal: 0x0010_0000_0000_0000,
        zero: 0,
    },
    BelowNormal {
        sample: 0x0010_0000_0200_0001,
        gain: 0x3fef_ffff_fbff_fffe,
        half: Half::Lower,
        normal: 0x0010_0000_0000_0000,
        zero: 0,
    },
    BelowNormal {
        sample: 0x0010_0000_0000_0001,
        gain: 0x3fef_ffff_ffff_fffe,
        half: Half::Upper,
        normal: 0x0010_0000_0000_0000,
        zero: 0,
    },
    BelowNormal {
        sample: 0x8010_0000_0000_0000,
        gain: 0x3fef_ffff_ffff_ffff,
        half: Half::Lower,
        normal: 0x8010_0000_0000_0000,
        zero: 0x8000_0000_0000_0000,
    },
    BelowNormal {
        sample: 0x8010_0000_0200_0001,
        gain: 0x3fef_ffff_fbff_fffe,
        half: Half::Lower,
        normal: 0x8010_0000_0000_0000,
        zero: 0x8000_0000_0000_0000,
    },
    BelowNormal {
        sample: 0x8010_0000_0000_0001,
        gain: 0x3fef_ffff_ffff_fffe,
        half: Half::Upper,
        normal: 0x8010_0000_0000_0000,
        zero: 0x8000_0000_0000_0000,
    },
];

#[test]
fn reduces_into_the_rounding_range_exactly() {
    // Each case's significands and the power of two its product is scaled by: a sample
    // whose exponent field is 1 (binary32 2^-126 = 2^23 · 2^-149, binary64 2^-1022 =
    // 2^52 · 2^-1074) times a gain just below one (binary32 (2^24 − k) · 2^-24, binary64
    // (2^53 − k) · 2^-53). The range [2^-126 − 2^-150, 2^-126) is [2^47 − 2^23, 2^47) in
    // units of 2^-173, and [2^-1022 − 2^-1075, 2^-1022) is [2^105 − 2^52, 2^105) in units
    // of 2^-1127. Its halves meet at 2^47 − 2^22 (2^105 − 2^51): the integers of 24 (53)
    // bits nearest below 2^47 (2^105) are 2^47 − 2^23 (2^105 − 2^52), apart by 2^23
    // (2^52), so a product below their midpoint rounds down to the first, still below the
    // smallest normal, and one at or above it rounds up (the midpoint a tie, to the even
    // 2^47).
    let (low_32, high_32) = ((1_u128 << 47_u32) - (1 << 23_u32), 1_u128 << 47_u32);
    let (low_64, high_64) = ((1_u128 << 105_u32) - (1 << 52_u32), 1_u128 << 105_u32);
    let (middle_32, middle_64) = (
        (1_u128 << 47_u32) - (1 << 22_u32),
        (1_u128 << 105_u32) - (1 << 51_u32),
    );
    for (cases, sample_bits, gain_bits, low, middle, high, mantissa) in [
        (
            &BELOW_NORMAL_32,
            23_u32,
            24_u32,
            low_32,
            middle_32,
            high_32,
            0x7f_ffff_u64,
        ),
        (
            &BELOW_NORMAL_64,
            52,
            53,
            low_64,
            middle_64,
            high_64,
            0xf_ffff_ffff_ffff,
        ),
    ] {
        for case in cases {
            // The sample's significand, its hidden bit set (exponent field 1), and the
            // gain's, read as an integer of `gain_bits` bits (its exponent field −1).
            let sample = u128::from(case.sample & mantissa) + (1 << sample_bits);
            let gain = u128::from(case.gain & mantissa) + (1 << (gain_bits - 1));
            let product = sample * gain;
            assert!(
                low <= product && product < high,
                "{:#x} · {:#x}: {product:#x} not in [{low:#x}, {high:#x})",
                case.sample,
                case.gain
            );
            assert_eq!(
                if product < middle {
                    Half::Lower
                } else {
                    Half::Upper
                },
                case.half,
                "{:#x} · {:#x}: {product:#x} against {middle:#x}",
                case.sample,
                case.gain
            );
        }
        let lower = cases.iter().filter(|case| case.half == Half::Lower).count();
        assert_eq!(
            lower, 4,
            "a tie and a value inside the lower half, of each sign"
        );
        // A tie and a value strictly inside, of each sign.
        let ties = cases
            .iter()
            .filter(|case| {
                u128::from(case.sample & mantissa) + (1 << sample_bits) == 1 << sample_bits
            })
            .count();
        assert_eq!(ties, 2, "the lower end of each sign, the others inside");
    }
}

/// The bits of `with_gain` given each case of `cases` under the mode `host`, with the mode
/// read back.
fn reduced_on<S: Raw>(
    host: fpenv::host::Word,
    cases: &[BelowNormal],
    sample: fn(u64) -> S,
) -> (fpenv::host::Word, Vec<u64>) {
    on_host(host, || {
        cases
            .iter()
            .map(|case| super::with_gain(sample(case.sample), sample(case.gain)).bits())
            .collect()
    })
}

/// A binary32 sample from its bits widened to 64.
fn narrow_bits(bits: u64) -> Binary32 {
    narrow(f32::from_bits(u32::try_from(bits).expect("binary32 bits")))
}

/// A binary64 sample from its bits.
fn wide_bits(bits: u64) -> Binary64 {
    wide(f64::from_bits(bits))
}

/// The modes of this architecture's processors that flush subnormal results, each with its
/// name, the bits of it a processor may lack, and whether it decides tininess before
/// rounding (a zero in either half of the range) or after (a zero in the lower half only),
/// with and without those bits.
#[cfg(target_arch = "x86_64")]
const FLUSH_MODES: [(&str, fpenv::host::Word, fpenv::host::Word, bool, bool); 1] = [(
    "FTZ and DAZ: tiny only after rounding",
    fpenv::host::FLUSHING,
    0,
    false,
    false,
)];

/// The modes of this architecture's processors that flush subnormal results, each with its
/// name, the bits of it a processor may lack, and whether it decides tininess before
/// rounding (a zero in either half of the range) or after (a zero in the lower half only),
/// with and without those bits. AH (bit 1 of FPCR, `FEAT_AFP`) makes FZ decide after rounding; an
/// Apple M2 reads it back as zero.
#[cfg(target_arch = "aarch64")]
const FLUSH_MODES: [(&str, fpenv::host::Word, fpenv::host::Word, bool, bool); 3] = [
    (
        "FZ, AH clear: tiny before rounding",
        fpenv::host::FLUSH_TO_ZERO,
        0,
        true,
        true,
    ),
    // FIZ (bit 0), which an Apple M2 reads back as zero, flushes subnormal inputs only:
    // the cases' inputs are normal, so its lack changes nothing.
    (
        "FZ, FZ16 and FIZ: tiny before rounding",
        fpenv::host::FLUSHING,
        0x1,
        true,
        true,
    ),
    (
        "FZ with AH: tiny only after rounding",
        fpenv::host::FLUSH_TO_ZERO | 0x2,
        0x2,
        false,
        true,
    ),
];

#[test]
fn reduces_a_sample_below_the_smallest_normal_as_each_host_flushes() {
    flushes_as_each_host("binary32", &BELOW_NORMAL_32, |host| {
        reduced_on(host, &BELOW_NORMAL_32, narrow_bits)
    });
    flushes_as_each_host("binary64", &BELOW_NORMAL_64, |host| {
        reduced_on(host, &BELOW_NORMAL_64, wide_bits)
    });
}

/// Asserts that `results` gives the smallest normal of each case of `cases` in the default
/// mode; a zero of its sign under a flush mode that decides tininess before rounding; and,
/// under one that decides it after, a zero in the lower half and the smallest normal in the
/// upper; each mode read back in force first.
fn flushes_as_each_host(
    format: &str,
    cases: &[BelowNormal],
    results: impl Fn(fpenv::host::Word) -> (fpenv::host::Word, Vec<u64>),
) {
    let normals: Vec<u64> = cases.iter().map(|case| case.normal).collect();
    let zeros: Vec<u64> = cases.iter().map(|case| case.zero).collect();
    let after: Vec<u64> = cases
        .iter()
        .map(|case| match case.half {
            Half::Lower => case.zero,
            Half::Upper => case.normal,
        })
        .collect();
    let (default, ieee) = results(fpenv::host::DEFAULT);
    assert_eq!(
        // Only the bits that flush: the default word of x86_64 holds the exception masks,
        // which `FLUSHING` sets too.
        default & fpenv::host::FLUSHING & !fpenv::host::DEFAULT,
        0,
        "{format}: no flush in the default mode"
    );
    assert_eq!(
        ieee, normals,
        "{format}: rounded up to the smallest normal by IEEE"
    );
    for (name, word, optional, before, without) in FLUSH_MODES {
        let (set, given) = results(fpenv::host::DEFAULT | word);
        assert_eq!(
            set & fpenv::host::FLUSH_TO_ZERO,
            fpenv::host::FLUSH_TO_ZERO,
            "{format}, {name}: flush-to-zero set"
        );
        let zeroed = if set & word == word {
            before
        } else {
            assert_eq!(
                word & !set,
                optional,
                "{format}, {name}: only its optional bits lacking"
            );
            without
        };
        let expected = if zeroed { &zeros } else { &after };
        assert_eq!(&given, expected, "{format}, {name}");
    }
}

/// A ramp's ends in order, the lower first, and a frame held between them: kept when within,
/// each end where it lies beyond it, the end itself when equal.
#[test]
fn orders_a_ramps_ends_and_holds_a_frame_between_them() {
    use super::ramp::{held, ordered};
    assert_eq!(ordered(1.0_f64, 3.0_f64), (1.0_f64, 3.0_f64), "in order");
    assert_eq!(ordered(3.0_f64, 1.0_f64), (1.0_f64, 3.0_f64), "reversed");
    assert_eq!(
        ordered(-3.0_f64, -1.0_f64),
        (-3.0_f64, -1.0_f64),
        "negative"
    );
    assert_eq!(ordered(2.0_f64, 2.0_f64), (2.0_f64, 2.0_f64), "equal");
    let (low, high) = (1.0_f64, 3.0_f64);
    let after = |value: f64| f64::from_bits(value.to_bits() + 1);
    let before = |value: f64| f64::from_bits(value.to_bits() - 1);
    for (value, expected) in [
        (2.0_f64, 2.0_f64),
        (after(low), after(low)),
        (before(high), before(high)),
        (low, low),
        (high, high),
        (before(low), low),
        (after(high), high),
        (0.5_f64, low),
        (4.0_f64, high),
    ] {
        assert_eq!(
            held(value, low, high).to_bits(),
            expected.to_bits(),
            "{value:?} in [{low:?}, {high:?}]"
        );
    }
}

#[test]
fn tells_its_sign_by_its_sign_bit_zeros_and_nans_included() {
    // -0 apart from +0, which comparison cannot tell (finding C03 of the deep review of
    // block 8 part 1, `osc~`'s state domain).
    let cases = [
        (0x0000_0000_0000_0000_u64, false),
        (0x8000_0000_0000_0000, true),
        (0x3FF0_0000_0000_0000, false),
        (0xBFF0_0000_0000_0000, true),
        (0x0000_0000_0000_0001, false),
        (0x8000_0000_0000_0001, true),
        (0x7FF8_0000_0000_0000, false),
        (0xFFF8_0000_0000_0000, true),
        (0x7FF0_0000_0000_0000, false),
        (0xFFF0_0000_0000_0000, true),
    ];
    for (bits, negative) in cases {
        assert_eq!(
            Binary64::from_bits(bits).is_sign_negative(),
            negative,
            "{bits:016x}"
        );
    }
}
