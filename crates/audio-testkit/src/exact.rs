//! An exponential and a logarithm in double-double precision, for the references of tests.
//!
//! Double-double arithmetic holds a value as the unevaluated sum of two binary64 terms,
//! about 106 significant bits. It is computed apart from the math layer and from `libm`,
//! whose results it judges. Each function states its error bound and where it comes from:
//! `2^-100` relative for [`exp`], `2^-99` for [`ln`], far below the `2^-53` of a binary64
//! rounding, so that a bound on the engine's rounding (`spec/measurements.md`, "Ramps") can
//! be checked against it with its own error well inside the bound. The tests hold both
//! functions to values computed apart at 60 decimal digits (`spec/exp-ln-vectors.json`) and
//! to known constants.

#![forbid(unsafe_code)]

/// A double-double: the value `hi + lo`, about 106 significant bits.
///
/// Its two terms are binary64 numbers with `|lo|` at most half a unit in the last place of
/// `hi`. Compared by its terms' bits in tests, never by `==` on floats.
#[derive(Debug, Clone, Copy)]
pub struct DoubleDouble {
    /// The leading term, the value rounded to binary64.
    hi: f64,
    /// The trailing term, what `hi` leaves of the value.
    lo: f64,
}

/// `ln 2` as three binary64 terms whose sum is within `2^-160` of it.
///
/// The constant is `0.693147180559945309417232121458176568075500134360255254120680...`; its
/// terms are held to the vectors by a test.
const LN_2: [f64; 3] = [
    f64::from_bits(0x3fe6_2e42_fefa_39ef),
    f64::from_bits(0x3c7a_bc9e_3b39_803f),
    f64::from_bits(0x3907_b57a_079a_1934),
];

/// Dekker's splitting factor, `2^27 + 1`: splits a binary64 into two halves of 26 bits.
const SPLITTER: f64 = 134_217_729.0;

/// `2^52 + 2^51`: added to an integer-valued binary64 of magnitude below `2^31`, it leaves
/// that integer, in two's complement, in the low 32 bits of the sum.
const INTEGER_SHIFTER: f64 = 6_755_399_441_055_744.0;

/// The error of an exponential ramp's exact frame computed with these functions, relative.
///
/// The frame is `b · exp((ln e − ln b) · p)` for normal binary64s `b` and `e` and a fraction `p = k / n`
/// of integers below `2^53`, as the tests of the ramps compute it (`ramp_bound.rs`,
/// `zipper.rs`). [`ln`] is within `2^-99` of each end's logarithm, so `ln e − ln b` within
/// `2^-99 (|ln e| + |ln b|)` and the difference's rounding, `2^-104` of it; `|ln e| + |ln b|`
/// is at most `2 · 709.79`, below `2^10.48`, the ends being normal; the fraction and the
/// product round within `2^-102` each, so the argument of [`exp`] is within about `2^-88.5`
/// absolute, which moves `e^x` by as much relative; [`exp`] adds `2^-100`, the product by the
/// base `2^-102`. Below `2^-88`.
pub const RAMP_REFERENCE_ERROR: f64 = f64::from_bits(0x3a70_0000_0000_0000);

/// The largest magnitude of an argument [`exp`] takes: above `1021 ln 2`, about 707.7, the
/// reach of a ramp (`spec/measurements.md`, "Ramps"), and about `2^1074.8` for `e^745`,
/// beyond the largest binary64; its `scale` stays within `2^11`, the range [`reduced`] is
/// derived for.
const EXPONENT_REACH: f64 = 745.0;

/// The terms of the exponential's series after `1`.
///
/// With `|r| ≤ ln 2 / 2`, about `2^-1.53`, the first term left out, `r^31 / 31!`, is below
/// `2^-158`.
const EXPONENTIAL_TERMS: u32 = 30;

/// The odd terms of the series `atanh s = s + s^3/3 + s^5/5 + …` after `s`.
///
/// With `|s| ≤ 1/5`, the first left out, `s^47/47`, is below `2^-112` relative to `s`.
const LOGARITHM_TERMS: u32 = 22;

/// `left + right` exactly, as its rounded sum and the rounding's error (Knuth's two-sum).
///
/// Exact for any two binary64 numbers whose sum does not overflow.
fn two_sum(left: f64, right: f64) -> (f64, f64) {
    let sum = left + right;
    let right_part = sum - left;
    let error = (left - (sum - right_part)) + (right - right_part);
    (sum, error)
}

/// `left + right` exactly, given `|left| ≥ |right|` or `left` zero (Dekker's fast two-sum).
fn fast_two_sum(left: f64, right: f64) -> (f64, f64) {
    let sum = left + right;
    (sum, right - (sum - left))
}

/// The halves of `value` (Dekker's split), each of at most 26 significant bits.
///
/// `value = high + low`, so that the product of two halves is exact. Valid for `|value|`
/// below `2^996`.
fn split(value: f64) -> (f64, f64) {
    let scaled = SPLITTER * value;
    let high = scaled - (scaled - value);
    (high, value - high)
}

/// `left · right` exactly, as its rounded product and the rounding's error.
///
/// Dekker's two-product, written without a fused multiply-add, which the project does not
/// call.
fn two_product(left: f64, right: f64) -> (f64, f64) {
    let product = left * right;
    let (left_high, left_low) = split(left);
    let (right_high, right_low) = split(right);
    let error =
        ((left_high * right_high - product) + left_high * right_low + left_low * right_high)
            + left_low * right_low;
    (product, error)
}

impl DoubleDouble {
    /// One, exactly.
    pub const ONE: Self = Self { hi: 1.0, lo: 0.0 };

    /// The binary64 `value`, exactly.
    #[must_use]
    pub const fn from_f64(value: f64) -> Self {
        Self { hi: value, lo: 0.0 }
    }

    /// The value `hi + lo` normalized, so that `lo` is at most half a unit of `hi`.
    #[must_use]
    pub fn from_terms(hi: f64, lo: f64) -> Self {
        let (hi, lo) = two_sum(hi, lo);
        Self { hi, lo }
    }

    /// The leading term: the value rounded to binary64.
    #[must_use]
    pub const fn hi(self) -> f64 {
        self.hi
    }

    /// The trailing term.
    #[must_use]
    pub const fn lo(self) -> f64 {
        self.lo
    }

    /// The quotient by a binary64 `divisor`, its error at most `2^-102` relative.
    ///
    /// The first quotient's remainder, computed exactly, is divided again.
    #[must_use]
    pub fn div_f64(self, divisor: f64) -> Self {
        let first = self.hi / divisor;
        let (product, error) = two_product(first, divisor);
        let remainder = ((self.hi - product) - error) + self.lo;
        let (hi, lo) = fast_two_sum(first, remainder / divisor);
        Self { hi, lo }
    }

    /// The value times `2^power`, exactly while both terms stay normal.
    ///
    /// Each term is multiplied by two or by a half `|power|` times.
    #[must_use]
    pub fn scaled(self, power: i32) -> Self {
        let factor = if power.is_negative() {
            0.5_f64
        } else {
            2.0_f64
        };
        let mut scaled = self;
        for _ in 0..power.unsigned_abs() {
            scaled = Self {
                hi: scaled.hi * factor,
                lo: scaled.lo * factor,
            };
        }
        scaled
    }

    /// The sum, its error at most `2^-104` relative.
    ///
    /// The accurate double-double sum: both pairs of terms summed exactly, then renormalized
    /// twice.
    #[must_use]
    pub fn plus(self, other: Self) -> Self {
        let (sum, error) = two_sum(self.hi, other.hi);
        let (low_sum, low_error) = two_sum(self.lo, other.lo);
        let (sum, error) = fast_two_sum(sum, error + low_sum);
        let (hi, lo) = fast_two_sum(sum, error + low_error);
        Self { hi, lo }
    }

    /// The negation, exactly.
    #[must_use]
    pub fn negated(self) -> Self {
        Self {
            hi: -self.hi,
            lo: -self.lo,
        }
    }

    /// The difference, as the sum of the negation.
    #[must_use]
    pub fn minus(self, other: Self) -> Self {
        self.plus(other.negated())
    }

    /// The product, its error at most `2^-102` relative.
    ///
    /// The leading product is exact, the two cross products rounded once each, the product
    /// of the trailing terms left out.
    #[must_use]
    pub fn times(self, other: Self) -> Self {
        let (product, error) = two_product(self.hi, other.hi);
        let error = error + (self.hi * other.lo + self.lo * other.hi);
        let (hi, lo) = fast_two_sum(product, error);
        Self { hi, lo }
    }

    /// The quotient, its error at most `2^-102` relative.
    ///
    /// Three binary64 quotients, each of what the ones before leave, the remainders computed
    /// in double-double.
    #[must_use]
    pub fn over(self, divisor: Self) -> Self {
        let first = self.hi / divisor.hi;
        let remainder = self.minus(divisor.times(Self::from_f64(first)));
        let second = remainder.hi / divisor.hi;
        let remainder = remainder.minus(divisor.times(Self::from_f64(second)));
        let third = remainder.hi / divisor.hi;
        Self::from_terms(first, second).plus(Self::from_f64(third))
    }
}

/// `count · ln 2` for an integer `count` of at most `2^11` in magnitude.
///
/// Its error is at most `2^-103` relative: each term of [`LN_2`] times `count`, the first two
/// products exact (two-product), the third rounded once (below `2^-150` absolute, the third
/// term being below `2^-110` and `count` at most `2^11`), and two sums within `2^-104` each.
fn ln_2_times(count: f64) -> DoubleDouble {
    let [first, second, third] = LN_2;
    let (product, error) = two_product(first, count);
    let (second_product, second_error) = two_product(second, count);
    DoubleDouble::from_terms(product, error)
        .plus(DoubleDouble::from_terms(second_product, second_error))
        .plus(DoubleDouble::from_f64(third * count))
}

/// `argument − count · ln 2` for an integer `count` of at most `2^11` in magnitude.
///
/// Each term of [`LN_2`] times `count` (the first two exactly, by two-product) is subtracted
/// in turn, the largest first, so that the cancellation between `argument` and
/// `count · ln 2` happens before anything is rounded; a double-double `count · ln 2` would
/// hold only `2^-106` of its own magnitude, `2^-96` absolute near 709, all of it left in the
/// result. After the first subtraction every partial result is within `2^-44` of the
/// result `r` (`|count| ≤ 2^11` times the first term's error, below `2^-55`), so the four
/// sums, each within `2^-104` of its result, leave at most `2^-102 (|r| + 2^-44)`, and the
/// third product's rounding and [`LN_2`]'s own truncation below `2^-150` absolute.
fn reduced(argument: DoubleDouble, count: f64) -> DoubleDouble {
    let [first, second, third] = LN_2;
    let (product, error) = two_product(first, count);
    let (second_product, second_error) = two_product(second, count);
    DoubleDouble::from_f64(argument.hi())
        .minus(DoubleDouble::from_terms(product, error))
        .minus(DoubleDouble::from_terms(second_product, second_error))
        .minus(DoubleDouble::from_f64(third * count))
        .plus(DoubleDouble::from_f64(argument.lo()))
}

/// `e^argument` as a double-double and a power of two: `value · 2^scale`.
///
/// `scale` is the nearest integer to `argument / ln 2` (as computed in binary64), so that
/// `value` lies within about `[0.7, 1.42]` and stays normal however small or large the
/// exponential is. `e^r` for `r = argument − scale · ln 2`, `|r| ≤ 0.35` (`ln 2 / 2` and
/// the binary64 quotient's rounding), is its series to `r^30/30!` in Horner's form,
/// `s_n = 1 + (r · s_(n+1)) / n`, `s_n` within `[0.7, 1.42]`: step `n` rounds its product
/// and its quotient within `2^-102` each and its sum within `2^-104`, and carries the error
/// of `s_(n+1)` times `|r| · s_(n+1) / (n · s_n) ≤ 0.71 / n`, so that `s_2` is within
/// `1.2 · 2^-102` and `s_1` within `0.25 · 2^-102 + 0.71 · (2 + 1.2) · 2^-102 ≤ 2.52 · 2^-102`;
/// the reduction (`reduced`) moves `e^r` by `|r|` times its relative error,
/// `0.35 · 2^-102 (1 + 2^-44 / |r|)`, at most `0.71 · 2^-102` with its absolute part; the
/// truncation is below `2^-158`. In all, `3.3 · 2^-102 < 2^-100` relative. The tests hold it
/// to values computed apart at 60 digits, within `2^-100` relative.
///
/// # Errors
///
/// Returns `None` for an argument whose leading term is not a number or exceeds
/// 745 in magnitude, an infinity included, where `scale` would leave the
/// range the reduction is derived for.
#[must_use]
pub fn exp(argument: DoubleDouble) -> Option<(DoubleDouble, i32)> {
    if argument.hi().is_nan() || argument.hi().abs() > EXPONENT_REACH {
        return None;
    }
    let [ln_2, _, _] = LN_2;
    let count = libm::rint(argument.hi() / ln_2);
    let remainder = reduced(argument, count);
    let mut sum = DoubleDouble::ONE;
    for index in (1..=EXPONENTIAL_TERMS).rev() {
        sum = DoubleDouble::ONE.plus(remainder.times(sum).div_f64(f64::from(index)));
    }
    Some((sum, integer(count)))
}

/// `ln value` for a positive normal binary64 `value`, its error below `2^-99` relative.
///
/// `value = m · 2^e` with `m ∈ [3/4, 3/2)` read from its bits, `ln value = e · ln 2 + ln m`,
/// and `ln m = 2 atanh s`, `s = (m − 1)/(m + 1)`, `|s| ≤ 1/5`, by the series
/// `S = 1 + s²(1/3 + s²(1/5 + …))` in Horner's form, with `δ = 2^-102`: `m − 1` exact
/// (Sterbenz) and `m + 1` exact (two-sum), so `s` within `δ`, `s²` within `3δ`; each step
/// of the series rounds its quotient and its product within `δ` and its sum within
/// `δ / 4`, and its last step carries what the steps after it leave damped by
/// `s² · S' / S ≤ 1/24`, `S'` itself within `δ + δ / 4` and what it carries, below `1.3δ`, so `S` within `δ / 4 + (4δ + 1.3δ) / 24 ≤ 0.47δ`; `s · S` within
/// `δ + δ + 0.47δ`, the truncation below `2^-112`, so `ln m` within `ε = 2.5δ`. `e · ln 2`
/// is within `δ / 2` (`ln_2_times`), and their sum rounds within `δ / 4` more. Where the
/// two have one sign (`e = 0`, or `m` on the side of 1 that `e`'s sign gives) the result
/// is within `ε + δ / 4 = 2.75δ`. They partly cancel where `e = 1`, `m < 1`, the result at
/// least `ln 2 − ln(4/3) ≥ 0.405`, and where `e = −1`, `m ≥ 1`, at least `ln 2 − ln(3/2)
/// ≥ 0.287`: `(0.693 · δ / 2 + 0.405 · 2.5δ) / 0.287 + δ / 4 ≤ 5δ < 2^-99` relative, the
/// worst; for `|e| ≥ 2` the sum is at least `2 ln 2 − 0.405` and the bound smaller.
/// Computed apart from [`exp`], so that each is checked by the vectors independently of
/// the other.
///
/// # Errors
///
/// Returns `None` for a value that is not positive and normal (zero, negative, subnormal,
/// infinite or not a number), whose logarithm is outside what this computes.
#[must_use]
pub fn ln(value: f64) -> Option<DoubleDouble> {
    let bits = value.to_bits();
    let biased = (bits >> 52_u32) & 0x7ff;
    if bits >> 63_u32 != 0 || biased == 0 || biased == 0x7ff {
        return None;
    }
    // The fraction's bits under the exponent of 1: no bit of either in common, so the sum is
    // their union and never wraps.
    let significand =
        f64::from_bits((bits & 0x000f_ffff_ffff_ffff).wrapping_add(0x3ff0_0000_0000_0000));
    // The biased exponent, from 1 to 2046, as a binary64: the significand bits of `2^52`,
    // which hold it exactly (the sum never wraps), then `2^52` taken off.
    let exponent = f64::from_bits(0x4330_0000_0000_0000_u64.wrapping_add(biased))
        - f64::from_bits(0x4330_0000_0000_0000)
        - 1_023.0_f64;
    // `m` in [3/4, 3/2): a significand of 3/2 or more (its first fraction bit set) halved.
    // Every significand is valid on either side, so the split is told by a bit, never by a
    // comparison whose one equal value either side would take alike.
    let (reduced, exponent) = if bits & 0x0008_0000_0000_0000 == 0 {
        (significand, exponent)
    } else {
        (significand * 0.5_f64, exponent + 1.0_f64)
    };
    let (above, above_error) = two_sum(reduced, 1.0_f64);
    let ratio = DoubleDouble::from_f64(reduced - 1.0_f64)
        .over(DoubleDouble::from_terms(above, above_error));
    let square = ratio.times(ratio);
    let mut sum = DoubleDouble::ONE.div_f64(odd(LOGARITHM_TERMS));
    for index in (0..LOGARITHM_TERMS).rev() {
        sum = DoubleDouble::ONE
            .div_f64(odd(index))
            .plus(square.times(sum));
    }
    Some(ln_2_times(exponent).plus(ratio.times(sum).scaled(1)))
}

/// The odd number `2 · index + 1`, as a binary64.
fn odd(index: u32) -> f64 {
    2.0_f64 * f64::from(index) + 1.0_f64
}

/// An integer-valued binary64 of magnitude below `2^31` as an `i32`.
///
/// Read from the bits of its sum with [`INTEGER_SHIFTER`], since the project casts no float
/// to an integer.
fn integer(count: f64) -> i32 {
    let low = (count + INTEGER_SHIFTER).to_bits() & 0xffff_ffff;
    let bytes = u32::try_from(low).unwrap_or(0).to_le_bytes();
    i32::from_le_bytes(bytes)
}

#[cfg(test)]
#[path = "exact_tests.rs"]
mod tests;
