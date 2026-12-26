//! Tests of the flush of subnormal samples to zero.

use super::{
    binary32 as flush, binary64, canonical_bits_32, canonical_bits_64, finite_bits_32,
    finite_bits_64, kept_as_parameter, opaque_bits, parameter,
};

/// The smallest normal binary32 value, 2^-126, written as a literal (not read from
/// the constants of the code under test).
const SMALLEST_NORMAL: f64 = 1.175_494_350_822_287_5e-38;

/// What [`flush`] must give, computed on the binary64 side: a binary32 value is exact
/// in binary64, where it is a normal number whatever its binary32 class, so the
/// comparison with 2^-126 is exact and no hardware flush mode can touch it.
fn expected(value: f32) -> u32 {
    let wide = f64::from(value);
    // A NaN compares false: it keeps its bits.
    if wide.abs() < SMALLEST_NORMAL {
        value.to_bits() & 0x8000_0000_u32
    } else {
        value.to_bits()
    }
}

#[test]
fn the_threshold_is_the_smallest_normal() {
    assert_eq!(
        SMALLEST_NORMAL.to_bits(),
        (1_023_u64 - 126) << 52_u32,
        "2^-126: a biased exponent of 1023 - 126, no fraction"
    );
    assert_eq!(
        SMALLEST_NORMAL.to_bits(),
        f64::from(f32::MIN_POSITIVE).to_bits(),
        "binary32's smallest normal"
    );
}

#[test]
fn flushes_every_subnormal_to_a_zero_of_its_sign() {
    // Every subnormal binary32 value, both signs: 2^24 values.
    for fraction in 1_u32..0x0080_0000_u32 {
        for sign in [0_u32, 0x8000_0000_u32] {
            let value = f32::from_bits(sign | fraction);
            assert_eq!(flush(value).to_bits(), sign, "{:#010x}", value.to_bits());
            assert_eq!(flush(value).to_bits(), expected(value), "{value:e}");
        }
    }
}

#[test]
fn keeps_every_other_class_bit_for_bit() {
    // Every exponent but the subnormal one, with fractions at both ends and between,
    // both signs: normals from the smallest, infinities, NaN payloads (quiet and
    // signaling).
    for exponent in 1_u32..=0xff_u32 {
        for fraction in [0_u32, 1, 0x0012_3457, 0x0040_0000, 0x007f_ffff] {
            for sign in [0_u32, 0x8000_0000_u32] {
                let bits = sign | exponent << 23_u32 | fraction;
                let value = f32::from_bits(bits);
                assert_eq!(flush(value).to_bits(), bits, "{bits:#010x}");
                assert_eq!(flush(value).to_bits(), expected(value), "{bits:#010x}");
            }
        }
    }
    assert_eq!(flush(0.0).to_bits(), 0_u32, "+0");
    assert_eq!(flush(-0.0).to_bits(), 0x8000_0000_u32, "-0");
    assert_eq!(
        flush(f32::MIN_POSITIVE).to_bits(),
        f32::MIN_POSITIVE.to_bits(),
        "the smallest normal"
    );
}

/// The smallest normal binary64 value, 2^-1022, written as a literal.
const SMALLEST_NORMAL_64: f64 = 2.225_073_858_507_201_4e-308;

#[test]
fn the_binary64_threshold_is_the_smallest_normal() {
    assert_eq!(
        SMALLEST_NORMAL_64.to_bits(),
        1_u64 << 52_u32,
        "2^-1022: a biased exponent of 1, no fraction"
    );
    assert_eq!(
        SMALLEST_NORMAL_64.to_bits(),
        f64::MIN_POSITIVE.to_bits(),
        "binary64's smallest normal"
    );
}

#[test]
fn flushes_binary64_subnormals_to_a_zero_of_their_sign() {
    // Fractions at both ends of the subnormal range and between, every bit position.
    let mut fractions: alloc::vec::Vec<u64> = (0_u32..52_u32).map(|bit| 1_u64 << bit).collect();
    fractions.extend([
        0x000f_ffff_ffff_ffff_u64,
        0x0001_2345_6789_abcd,
        3,
        0x0008_0000_0000_0001,
    ]);
    for fraction in fractions {
        for sign in [0_u64, 1_u64 << 63_u32] {
            let value = f64::from_bits(sign | fraction);
            assert!(value.abs() < SMALLEST_NORMAL_64, "{value:e} is subnormal");
            assert_eq!(binary64(value).to_bits(), sign, "{:#018x}", value.to_bits());
        }
    }
}

#[test]
fn keeps_every_other_binary64_class_bit_for_bit() {
    for exponent in [1_u64, 2, 0x3fe, 0x3ff, 0x400, 0x7fe, 0x7ff] {
        for fraction in [0_u64, 1, 0x0008_0000_0000_0000, 0x000f_ffff_ffff_ffff] {
            for sign in [0_u64, 1_u64 << 63_u32] {
                let bits = sign | exponent << 52_u32 | fraction;
                let value = f64::from_bits(bits);
                assert!(!value.is_subnormal(), "{bits:#018x}");
                assert_eq!(binary64(value).to_bits(), bits, "{bits:#018x}");
            }
        }
    }
    assert_eq!(binary64(0.0).to_bits(), 0_u64, "+0");
    assert_eq!(binary64(-0.0).to_bits(), 1_u64 << 63_u32, "-0");
    assert_eq!(
        binary64(SMALLEST_NORMAL_64).to_bits(),
        SMALLEST_NORMAL_64.to_bits(),
        "the smallest normal"
    );
}

#[test]
fn tells_which_values_a_parameter_keeps_from_their_bits() {
    let below = f64::from_bits(SMALLEST_NORMAL.to_bits() - 1);
    for (value, kept) in [
        (0.0_f64, true),
        (-0.0_f64, true),
        (SMALLEST_NORMAL, true),
        (-SMALLEST_NORMAL, true),
        (below, false),
        (-below, false),
        (f64::MIN_POSITIVE, false),
        (f64::from_bits(1), false),
        (-f64::from_bits(1), false),
        (1.0_f64, true),
        (f64::MAX, true),
        (f64::NEG_INFINITY, true),
        (f64::from_bits(0x7ff8_0000_0000_0001), true),
    ] {
        assert_eq!(kept_as_parameter(value), kept, "{value:e}");
        assert_eq!(
            opaque_bits(value),
            value.to_bits(),
            "{value:e}: the bits unchanged"
        );
    }
}

#[test]
fn makes_a_parameter_below_the_smallest_normal_binary32_a_zero_of_its_sign() {
    let below = f64::from_bits(SMALLEST_NORMAL.to_bits() - 1);
    for (value, kept) in [
        (SMALLEST_NORMAL, SMALLEST_NORMAL.to_bits()),
        (-SMALLEST_NORMAL, (-SMALLEST_NORMAL).to_bits()),
        (below, 0_u64),
        (-below, 0x8000_0000_0000_0000),
        (f64::MIN_POSITIVE, 0),
        (f64::from_bits(1), 0),
        (-f64::from_bits(1), 0x8000_0000_0000_0000),
        (0.0_f64, 0),
        (-0.0_f64, 0x8000_0000_0000_0000),
        (1.0_f64, 1.0_f64.to_bits()),
        (-20_000.5_f64, (-20_000.5_f64).to_bits()),
        (f64::INFINITY, f64::INFINITY.to_bits()),
        (f64::NEG_INFINITY, f64::NEG_INFINITY.to_bits()),
        (f64::from_bits(0x7ff8_0000_0000_0001), 0x7ff8_0000_0000_0001),
    ] {
        assert_eq!(parameter(value).to_bits(), kept, "{value:e}");
    }
}

#[test]
fn flushes_a_widened_binary32_parameter_as_the_binary32_flush() {
    // Every exponent, both signs, the smallest and largest fractions: the rule of a
    // binary64 parameter gives a format 1 parameter exactly its flushed binary32 value.
    for exponent in 0_u32..=0xff {
        for fraction in [0_u32, 1, 0x40_0000, 0x7f_ffff] {
            for sign in [0_u32, 0x8000_0000] {
                let value = f32::from_bits(sign | (exponent << 23_u32) | fraction);
                assert_eq!(
                    parameter(f64::from(value)).to_bits(),
                    f64::from(flush(value)).to_bits(),
                    "{value:e}"
                );
            }
        }
    }
}

/// NaNs of both signs, quiet and signaling, at the ends of their payloads, with the numbers
/// next to them: each bit pattern and whether it is a NaN, written as literals.
const NAN_EDGES_64: [(u64, bool); 14] = [
    (0x7ff0_0000_0000_0000, false),
    (0xfff0_0000_0000_0000, false),
    (0x7fef_ffff_ffff_ffff, false),
    (0x0000_0000_0000_0000, false),
    (0x8000_0000_0000_0000, false),
    (0x0000_0000_0000_0001, false),
    (0x800f_ffff_ffff_ffff, false),
    (0x7ff0_0000_0000_0001, true),
    (0xfff0_0000_0000_0001, true),
    (0x7ff7_ffff_ffff_ffff, true),
    (0x7ff8_0000_0000_0000, true),
    (0xfff8_0000_0000_0000, true),
    (0x7fff_ffff_ffff_ffff, true),
    (0xffff_ffff_ffff_ffff, true),
];

/// The same edges in binary32.
const NAN_EDGES_32: [(u32, bool); 14] = [
    (0x7f80_0000, false),
    (0xff80_0000, false),
    (0x7f7f_ffff, false),
    (0x0000_0000, false),
    (0x8000_0000, false),
    (0x0000_0001, false),
    (0x807f_ffff, false),
    (0x7f80_0001, true),
    (0xff80_0001, true),
    (0x7fbf_ffff, true),
    (0x7fc0_0000, true),
    (0xffc0_0000, true),
    (0x7fff_ffff, true),
    (0xffff_ffff, true),
];

#[test]
fn makes_every_nan_canonical_and_keeps_every_other_bit() {
    for (bits, nan) in NAN_EDGES_64 {
        let expected = if nan { 0x7ff8_0000_0000_0000 } else { bits };
        assert_eq!(canonical_bits_64(bits), expected, "{bits:#x}");
    }
    for (bits, nan) in NAN_EDGES_32 {
        let expected = if nan { 0x7fc0_0000 } else { bits };
        assert_eq!(canonical_bits_32(bits), expected, "{bits:#x}");
    }
}

#[test]
fn tells_a_finite_value_from_an_infinity_or_a_nan_by_its_bits() {
    // Of the edges, the infinities of both signs and every NaN are not finite; the largest
    // finite value, the zeros and the subnormals at both ends are.
    for (bits, nan) in NAN_EDGES_64 {
        let infinite = bits == 0x7ff0_0000_0000_0000 || bits == 0xfff0_0000_0000_0000;
        assert_eq!(finite_bits_64(bits), !nan && !infinite, "{bits:#x}");
    }
    for (bits, nan) in NAN_EDGES_32 {
        let infinite = bits == 0x7f80_0000 || bits == 0xff80_0000;
        assert_eq!(finite_bits_32(bits), !nan && !infinite, "{bits:#x}");
    }
}
