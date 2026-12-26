//! Subnormal numbers flushed to zero, in software (`spec/engine-design.md`, decision 11).
//!
//! WebAssembly has no hardware flush-to-zero, and a native host may turn one on: the
//! engine flushes at defined points itself (every box output and every recursive state,
//! each frame; every parameter when a plan is built; every sample read from a module's
//! memory; every sample delivered to a host),
//! so that every target computes the same bits, a host mode changes no bit an operation
//! rounding exactly gives (but a result rounded into [2^-126 − 2^-150, 2^-126) just
//! before a flush point: decision 11, **Browsers**), and recursive tails never slow down on
//! subnormal arithmetic.

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

/// The sign bit of a binary32 value.
const SIGN_32: u32 = 0x8000_0000;

/// The exponent bits of a binary32 value: all zero for a zero or a subnormal.
const EXPONENT_32: u32 = 0x7f80_0000;

/// The sign bit of a binary64 value.
const SIGN_64: u64 = 0x8000_0000_0000_0000;

/// The exponent bits of a binary64 value: all zero for a zero or a subnormal.
const EXPONENT_64: u64 = 0x7ff0_0000_0000_0000;

/// `value`, or a zero of its sign when it is subnormal.
///
/// A subnormal is nonzero and below the smallest normal binary32 value, 2^-126, in
/// magnitude. Every other value keeps its bits: zeros, normals, infinities and NaN
/// payloads.
///
/// Decided from the bits alone, with integer operations: a hardware mode that treats
/// subnormal operands as zero (denormals-are-zero) cannot change the decision, as it could
/// a floating-point comparison.
#[must_use]
#[inline]
pub(crate) const fn binary32(value: f32) -> f32 {
    let bits = value.to_bits();
    if bits & EXPONENT_32 == 0 {
        f32::from_bits(bits & SIGN_32)
    } else {
        value
    }
}

/// `value`, or a zero of its sign when it is subnormal: below the smallest normal binary64
/// value, 2^-1022, in magnitude. Decided from the bits alone, as [`binary32`].
#[must_use]
#[inline]
pub(crate) const fn binary64(value: f64) -> f64 {
    let bits = value.to_bits();
    if bits & EXPONENT_64 == 0 {
        f64::from_bits(bits & SIGN_64)
    } else {
        value
    }
}

/// The binary64 exponent bits of 2^-126, the smallest normal binary32 value.
const SMALLEST_NORMAL_32_IN_64: u64 = 0x3810_0000_0000_0000;

/// 2^-126, the smallest normal binary32 value, as a binary64: the least magnitude a
/// parameter keeps ([`parameter`]), and so the least floor of an exponential ramp.
pub(crate) const SMALLEST_NORMAL_32: f64 = f64::from_bits(SMALLEST_NORMAL_32_IN_64);

/// A parameter value, `value`, or a zero of its sign when its magnitude is nonzero and
/// below 2^-126, the smallest normal binary32 value (`spec/engine-design.md`, decisions 5
/// and 11): what a binary32 value flushed by [`binary32`] gives once widened, and the rule
/// binary64 parameters follow, before any rounding to binary32. Decided from the bits
/// alone, as [`binary32`].
#[must_use]
#[inline]
pub(crate) const fn parameter(value: f64) -> f64 {
    let bits = value.to_bits();
    if bits & EXPONENT_64 < SMALLEST_NORMAL_32_IN_64 {
        f64::from_bits(bits & SIGN_64)
    } else {
        value
    }
}

/// The bits of `value`, hidden from the optimizer as the bits of a float.
///
/// An optimizing build may turn an integer test of a float's bits into a float comparison
/// it holds equal under IEEE arithmetic: at opt-level 2, LLVM turned the zero test of the
/// range rule's reachable bound, as written before [`kept_as_parameter`] took its bits
/// through this function, into `fcmp oeq …, 0.0`, which a host flushing subnormal numbers
/// answers true for -2^-1074 (#24 step 180, measured on aarch64 on 2026-11-27). Bits read
/// through [`core::hint::black_box`] are an integer the optimizer cannot trace back to a
/// float, so every test of them stays an integer test whatever the host's mode. It costs a
/// store and a load, paid only where a range or a setting is checked, never per sample.
#[must_use]
#[inline]
pub(crate) const fn opaque_bits(value: f64) -> u64 {
    core::hint::black_box(value.to_bits())
}

/// Whether [`parameter`] keeps `value` as it is: a zero, or at least 2^-126 in magnitude
/// (infinities and NaN included), decided from its [`opaque_bits`].
#[must_use]
#[inline]
pub(crate) const fn kept_as_parameter(value: f64) -> bool {
    let bits = opaque_bits(value);
    bits & !SIGN_64 == 0 || bits & EXPONENT_64 >= SMALLEST_NORMAL_32_IN_64
}

/// The bits of the canonical binary32 NaN: positive, quiet, without a payload.
const CANONICAL_NAN_32: u32 = 0x7fc0_0000;

/// The bits of the canonical binary64 NaN: positive, quiet, without a payload.
const CANONICAL_NAN_64: u64 = 0x7ff8_0000_0000_0000;

/// The binary32 value of bits `bits`, or the canonical NaN when it is one, as bits
/// (`spec/box-contract.md`, section 3). Decided from the bits alone, as [`binary32`].
#[must_use]
#[inline]
pub(crate) const fn canonical_bits_32(bits: u32) -> u32 {
    if bits & !SIGN_32 > EXPONENT_32 {
        CANONICAL_NAN_32
    } else {
        bits
    }
}

/// The binary64 value of bits `bits`, or the canonical NaN when it is one, as bits. Decided
/// from the bits alone, as [`binary32`].
#[must_use]
#[inline]
pub(crate) const fn canonical_bits_64(bits: u64) -> u64 {
    if bits & !SIGN_64 > EXPONENT_64 {
        CANONICAL_NAN_64
    } else {
        bits
    }
}

/// Whether the binary32 value of bits `bits` is finite: its exponent bits not all ones (an
/// infinity or a NaN). Decided from the bits alone, as [`binary32`].
#[must_use]
#[inline]
pub(crate) const fn finite_bits_32(bits: u32) -> bool {
    bits & EXPONENT_32 != EXPONENT_32
}

/// Whether the binary64 value of bits `bits` is finite, as [`finite_bits_32`].
#[must_use]
#[inline]
pub(crate) const fn finite_bits_64(bits: u64) -> bool {
    bits & EXPONENT_64 != EXPONENT_64
}

#[cfg(test)]
#[path = "flush_tests.rs"]
mod tests;
