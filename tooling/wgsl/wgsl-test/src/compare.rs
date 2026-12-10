//! What a kernel wrote compared with a reference: bit for bit by default, or within a
//! tolerance stated with its derivation, and the first difference reported with its index,
//! the inputs that produced it, and both values.
//!
//! Bit for bit means the bits, not the numbers: `-0.0` differs from `0.0`, and a
//! NaN differs from one of another payload. A tolerance applies to `f32` values
//! only, an integer being right or wrong; under one, `-0.0` and `0.0` are the same number,
//! and a value that is not finite (a NaN, an infinity) matches the same bits only,
//! as bit for bit (matching any NaN with any other is roadmap #46 step 11).
//!
//! What WGSL leaves to the GPU is compared as it comes: a GPU may flush subnormal numbers to
//! zero and fuse a product and a sum, and wgpu leaves Metal's fast math on (wgpu-hal 30.0.2's
//! `src/metal/device.rs` sets a shader's compile options' language version and preserved
//! invariance only, so that Metal's default holds; read, not measured), so that a kernel's
//! bits are the same on every GPU only where its operations are exact. The units in the last
//! place counted here are the floats between two values, not WGSL's ULP, which at a power of
//! two is the smaller of the gaps on its two sides (tolerances derived from WGSL's accuracies are
//! roadmap #46 step 11).

use core::cmp::Ordering;
use core::fmt;

use crate::run::RunError;
use crate::safe::safe_message;

#[cfg(test)]
#[path = "compare_tests.rs"]
mod tests;

/// What the values of a buffer written through mixed members or a padded layout are called.
pub(crate) const MIXED: &str = "mixed or padded";

/// The values of a buffer, read back or expected. They have no equality of their own, which
/// would be the floats' (`-0.0` equal to `0.0`): [`compare()`] compares them.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum Values<'values> {
    /// `u32` values.
    U32(&'values [u32]),
    /// `i32` values.
    I32(&'values [i32]),
    /// `f32` values.
    F32(&'values [f32]),
    /// Raw bytes, of a binding of mixed members.
    Bytes(&'values [u8]),
}

impl Values<'_> {
    /// What the values are, as WGSL names them (`bytes` for raw bytes).
    pub(crate) const fn kind(self) -> &'static str {
        match self {
            Self::U32(_) => "u32",
            Self::I32(_) => "i32",
            Self::F32(_) => "f32",
            Self::Bytes(_) => "bytes",
        }
    }

    /// How many values they hold.
    const fn len(self) -> usize {
        match self {
            Self::U32(values) => values.len(),
            Self::I32(values) => values.len(),
            Self::F32(values) => values.len(),
            Self::Bytes(values) => values.len(),
        }
    }
}

/// How far a value read back may be from its reference.
///
/// A bound is made by [`Tolerance::ulps`] or [`Tolerance::absolute`] only, which refuse one
/// that could never apply:
///
/// ```compile_fail,E0639
/// let unchecked = wgsl_test::Tolerance::Absolute { max: -1.0, derivation: String::new() };
/// ```
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub enum Tolerance {
    /// Bit for bit: the default, and the only one integers and bytes take.
    #[default]
    Exact,
    /// At most `max` units in the last place apart: the floats between the two values,
    /// counted along the number line, `-0.0` and `0.0` being one.
    #[non_exhaustive]
    Ulps {
        /// The most units in the last place allowed.
        max: u32,
        /// Why that many: the derivation of the bound, shown with every difference.
        derivation: String,
    },
    /// At most `max` apart, exactly: the distance is not rounded before it is compared, so
    /// that the bound holds strictly however far apart the values lie.
    #[non_exhaustive]
    Absolute {
        /// The largest distance allowed: finite and not negative.
        max: f32,
        /// Why that much: the derivation of the bound, shown with every difference.
        derivation: String,
    },
}

impl Tolerance {
    /// At most `max` units in the last place apart, for the reason `derivation`.
    ///
    /// # Errors
    ///
    /// Returns [`Mismatch::BadTolerance`] when `derivation` says nothing.
    pub fn ulps(max: u32, derivation: &str) -> Result<Self, Mismatch> {
        derived(derivation).map(|derivation| Self::Ulps { max, derivation })
    }

    /// At most `max` apart, for the reason `derivation`.
    ///
    /// A bound derived as a real number is given rounded up to the next `f32` (toward positive
    /// infinity), so that a kernel within the derived bound never fails at the edge; the
    /// derivation says so.
    ///
    /// # Errors
    ///
    /// Returns [`Mismatch::BadTolerance`] when `max` is not finite or is negative, or
    /// `derivation` says nothing.
    pub fn absolute(max: f32, derivation: &str) -> Result<Self, Mismatch> {
        if !(max.is_finite() && max >= 0.0_f32) {
            return Err(Mismatch::BadTolerance(format!(
                "an absolute tolerance of {max:?}: give a finite bound, not negative"
            )));
        }
        derived(derivation).map(|derivation| Self::Absolute { max, derivation })
    }

    /// Why this tolerance cannot apply to `values`, if it cannot: a tolerance other than
    /// exact applies to `f32` values only, decided on the values' own variant.
    pub(crate) fn refuses(&self, values: Values<'_>) -> Option<String> {
        match (self, values) {
            (Self::Exact, _) | (Self::Ulps { .. } | Self::Absolute { .. }, Values::F32(_)) => None,
            (Self::Ulps { .. } | Self::Absolute { .. }, other) => Some(format!(
                "a tolerance on {}: only f32 values take one, the others are compared bit for bit",
                other.kind()
            )),
        }
    }

    /// Whether `actual` is close enough to `expected`.
    fn admits(&self, actual: f32, expected: f32) -> bool {
        if actual.to_bits() == expected.to_bits() {
            return true;
        }
        match *self {
            Self::Exact => false,
            Self::Ulps { .. } | Self::Absolute { .. } if !both_finite(actual, expected) => false,
            Self::Ulps { max, .. } => ulps_apart(actual, expected) <= u64::from(max),
            Self::Absolute { max, .. } => within(actual, expected, max),
        }
    }

    /// How far apart `actual` and `expected` are, in this tolerance's unit, and the most
    /// it allows; none when exact. Values that are not both finite have no distance, and the
    /// report says that instead.
    ///
    /// It describes a refused pair, the one it is shown for: an absolute distance `f64`
    /// rounds to the bound is past it exactly ([`within`]), so it reads "more than" the bound,
    /// both in `f64`, so that two equal numbers never read apart.
    fn apart(&self, actual: f32, expected: f32) -> Option<String> {
        let (distance, max, unit, derivation) = match *self {
            Self::Exact => return None,
            Self::Ulps {
                max,
                ref derivation,
            } => (
                ulps_apart(actual, expected).to_string(),
                max.to_string(),
                " ulps",
                derivation,
            ),
            Self::Absolute {
                max,
                ref derivation,
            } => {
                let (apart, most) = (distance(actual, expected), f64::from(max));
                let past = if matches!(apart.partial_cmp(&most), Some(Ordering::Equal)) {
                    "more than "
                } else {
                    ""
                };
                (
                    format!("{past}{apart:?}"),
                    format!("{most:?}"),
                    "",
                    derivation,
                )
            }
        };
        let why = safe_message(derivation);
        Some(if both_finite(actual, expected) {
            format!("{distance}{unit} apart, at most {max} allowed: {why}")
        } else {
            format!(
                "not both finite, so equal only with the same bits (at most {max}{unit} allowed: {why})"
            )
        })
    }

    /// Whether the value `actual` is close enough to `expected`, a value of the same kind:
    /// integers and bytes equal, floats within this tolerance.
    fn admits_value(&self, actual: Value, expected: Value) -> bool {
        match (actual, expected) {
            (Value::F32(read), Value::F32(wanted)) => self.admits(read, wanted),
            _ => actual == expected,
        }
    }

    /// How far apart the values `actual` and `expected` are, for floats under a tolerance.
    fn apart_value(&self, actual: Value, expected: Value) -> Option<String> {
        match (actual, expected) {
            (Value::F32(read), Value::F32(wanted)) => self.apart(read, wanted),
            _ => None,
        }
    }
}

/// The derivation of a bound, which must say something.
///
/// # Errors
///
/// Returns [`Mismatch::BadTolerance`] when it says nothing.
fn derived(derivation: &str) -> Result<String, Mismatch> {
    if derivation.trim().is_empty() {
        return Err(Mismatch::BadTolerance(
            "a tolerance with no derivation: say why the bound holds".to_owned(),
        ));
    }
    Ok(derivation.to_owned())
}

/// Whether two floats have a distance: neither is a NaN or an infinity.
const fn both_finite(actual: f32, expected: f32) -> bool {
    actual.is_finite() && expected.is_finite()
}

/// The place of `value` along the number line of finite floats, `-0.0` and `0.0` at 0.
fn place(value: f32) -> i64 {
    let bits = value.to_bits();
    let magnitude = i64::from(bits & 0x7fff_ffff_u32);
    if bits & 0x8000_0000_u32 == 0 {
        magnitude
    } else {
        magnitude.wrapping_neg()
    }
}

/// The units in the last place between two finite floats.
fn ulps_apart(actual: f32, expected: f32) -> u64 {
    place(actual).abs_diff(place(expected))
}

/// Whether two finite floats are at most `max` apart, exactly: their difference is computed
/// in `f64`, which may round it when they lie more than a factor 2^29 apart, and the
/// rounding error of that subtraction, found exactly (Knuth's two-sum), decides when the
/// rounded difference meets the bound.
fn within(actual: f32, expected: f32, max: f32) -> bool {
    let (read, wanted) = (f64::from(actual), f64::from(expected));
    let difference = read - wanted;
    let back = difference - read;
    let error = (read - (difference - back)) + (-wanted - back);
    match difference.abs().partial_cmp(&f64::from(max)) {
        Some(Ordering::Less) => true,
        // The exact distance is |difference + error|: within the bound when the error is
        // zero or points back towards zero.
        Some(Ordering::Equal) => {
            matches!(error.partial_cmp(&0.0), Some(Ordering::Equal))
                || error.is_sign_negative() != difference.is_sign_negative()
        }
        Some(Ordering::Greater) | None => false,
    }
}

/// The distance between two finite floats, in `f64`, as reports show it.
fn distance(actual: f32, expected: f32) -> f64 {
    (f64::from(actual) - f64::from(expected)).abs()
}

/// One value, read back or expected, shown with its bits when they say more than its
/// number, and equal to another of its kind when their bits are.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub enum Value {
    /// A `u32`.
    U32(u32),
    /// An `i32`.
    I32(i32),
    /// An `f32`.
    F32(f32),
    /// A byte.
    Byte(u8),
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (*self, *other) {
            (Self::U32(left), Self::U32(right)) => left == right,
            (Self::I32(left), Self::I32(right)) => left == right,
            (Self::F32(left), Self::F32(right)) => left.to_bits() == right.to_bits(),
            (Self::Byte(left), Self::Byte(right)) => left == right,
            _ => false,
        }
    }
}

impl Eq for Value {}

/// As it is shown: a failed test prints its error's `Debug`.
impl fmt::Debug for Value {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl fmt::Display for Value {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::U32(value) => write!(formatter, "{value} (0x{value:08x})"),
            Self::I32(value) => write!(formatter, "{value} (0x{value:08x})"),
            Self::F32(value) => write!(formatter, "{value:?} (0x{:08x})", value.to_bits()),
            Self::Byte(value) => write!(formatter, "0x{value:02x}"),
        }
    }
}

/// Where the values a check compares are.
#[derive(Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Place {
    /// A binding a kernel wrote ([`Outputs::check`](crate::Outputs::check)).
    Binding {
        /// Its bind group (`@group`).
        group: u32,
        /// Its binding in the group (`@binding`).
        binding: u32,
    },
    /// A buffer of a set ([`Buffers::check`](crate::Buffers::check)), shown by its order
    /// among the set's buffers, from 0, as [`Buffers::add`](crate::Buffers::add) made them.
    Buffer(crate::BufferId),
}

impl fmt::Display for Place {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Binding { group, binding } => {
                write!(formatter, "group {group} binding {binding}")
            }
            Self::Buffer(id) => write!(formatter, "buffer {} of its set", id.index()),
        }
    }
}

/// As it is shown: a failed test prints its error's `Debug`, the place among it.
impl fmt::Debug for Place {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

/// Why what a kernel wrote does not match its reference.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Mismatch {
    /// The buffer compared could not be read back, or is of another set
    /// ([`Buffers::check`](crate::Buffers::check)).
    Unread(RunError),
    /// The kernel does not write that binding: none, or one it only reads.
    NotWritten {
        /// The bind group (`@group`).
        group: u32,
        /// The binding in the group (`@binding`).
        binding: u32,
    },
    /// The reference is not of the values compared with it.
    Kinds {
        /// What the values compared are: `u32`, `i32`, `f32`, `bytes`, or `mixed or padded`
        /// for a binding of members of several kinds or of a layout with padding.
        actual: &'static str,
        /// What the reference is.
        expected: &'static str,
    },
    /// The tolerance cannot apply: on values other than `f32`, on values proven exact
    /// ([`Tier::Exact`](crate::Tier::Exact): put by the test, or computed from such values by
    /// kernels whose shaders all declare that tier), which are compared bit for bit, or made
    /// with no derivation or with a bound that is not finite or is negative.
    BadTolerance(String),
    /// Not as many values as the reference.
    Lengths {
        /// The values compared.
        actual: usize,
        /// The values of the reference.
        expected: usize,
    },
    /// The first value outside the tolerance.
    Differs {
        /// Its index, in values (in bytes for raw bytes).
        index: usize,
        /// The reference's value.
        expected: Value,
        /// The value compared.
        actual: Value,
        /// How far apart they are and the most allowed, with the tolerance's derivation;
        /// none when compared bit for bit.
        apart: Option<String>,
        /// The inputs that produced it, as the test describes them, if it does.
        inputs: Option<String>,
        /// The adapter that computed it, for values a kernel wrote
        /// ([`Outputs::check`](crate::Outputs::check), [`Buffers::check`](crate::Buffers::check)).
        adapter: Option<String>,
    },
    /// Why the values at `place` do not match: what a check of a kernel's outputs or of a
    /// set's buffer finds, the binding or the buffer named ([`compare`] knows no place).
    ///
    /// The crate makes it only around [`Mismatch::Kinds`], [`Mismatch::BadTolerance`],
    /// [`Mismatch::Lengths`] and [`Mismatch::Differs`], never around another `In`, a
    /// [`Mismatch::NotWritten`] or a [`Mismatch::Unread`] (a law of its tests holds it); the
    /// type does not refuse one a caller builds, which still shows on one line.
    In {
        /// Where the values compared are.
        place: Place,
        /// Why they do not match: [`Mismatch::Kinds`], [`Mismatch::BadTolerance`],
        /// [`Mismatch::Lengths`] or [`Mismatch::Differs`].
        mismatch: Box<Self>,
    },
}

impl fmt::Display for Mismatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotWritten { group, binding } => fmt::Display::fmt(
                &RunError::NotWritten {
                    group: *group,
                    binding: *binding,
                },
                formatter,
            ),
            Self::Unread(error) => write!(formatter, "unread: {error}"),
            Self::Kinds { actual, expected } => write!(
                formatter,
                "different kinds: {actual} values compared with a reference of {expected}{}",
                if *actual == MIXED {
                    ": compare bytes"
                } else {
                    ""
                }
            ),
            Self::BadTolerance(why) => write!(formatter, "bad tolerance: {}", safe_message(why)),
            Self::Lengths { actual, expected } => write!(
                formatter,
                "different lengths: {actual} values compared with a reference of {expected}"
            ),
            Self::Differs {
                index,
                expected,
                actual,
                apart,
                inputs,
                adapter,
            } => {
                let apart = apart.as_ref().map_or_else(
                    || ", bit for bit expected".to_owned(),
                    |apart| format!(", {}", safe_message(apart)),
                );
                let inputs = inputs.as_ref().map_or_else(String::new, |inputs| {
                    format!("; inputs: {}", safe_message(inputs))
                });
                let adapter = adapter.as_ref().map_or_else(String::new, |adapter| {
                    format!(" on {}", safe_message(adapter))
                });
                write!(
                    formatter,
                    "first difference at index {index}{adapter}: expected {expected}, actual \
                     {actual}{apart}{inputs}"
                )
            }
            Self::In { place, mismatch } => write!(formatter, "{place}: {mismatch}"),
        }
    }
}

/// As it is shown: a failed test prints its error's `Debug`.
impl fmt::Debug for Mismatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl core::error::Error for Mismatch {}

/// What describes the inputs that produced the value at an index, for the report of a
/// difference: called once, at the first difference only.
pub type Inputs<'describe> = &'describe dyn Fn(usize) -> String;

/// The values of a comparison, one pair at a time.
type Pairs<'values> = Box<dyn Iterator<Item = (Value, Value)> + 'values>;

/// Each value of `actual` beside the value of `expected` at its index, as far as both go:
/// made one at a time, since a pair takes several times the bytes of its values.
///
/// # Errors
///
/// Returns [`Mismatch::Kinds`] when they are not values of one kind.
fn pairs<'values>(
    actual: Values<'values>,
    expected: Values<'values>,
) -> Result<Pairs<'values>, Mismatch> {
    Ok(match (actual, expected) {
        (Values::U32(read), Values::U32(wanted)) => paired(read, wanted, Value::U32),
        (Values::I32(read), Values::I32(wanted)) => paired(read, wanted, Value::I32),
        (Values::F32(read), Values::F32(wanted)) => paired(read, wanted, Value::F32),
        (Values::Bytes(read), Values::Bytes(wanted)) => paired(read, wanted, Value::Byte),
        _ => {
            return Err(Mismatch::Kinds {
                actual: actual.kind(),
                expected: expected.kind(),
            });
        }
    })
}

/// Each of `read` beside the one of `wanted` at its index, as a `value`.
fn paired<'values, T: Copy>(
    read: &'values [T],
    wanted: &'values [T],
    value: fn(T) -> Value,
) -> Pairs<'values> {
    Box::new(
        read.iter()
            .zip(wanted)
            .map(move |(left, right)| (value(*left), value(*right))),
    )
}

/// Compares `actual` with the reference `expected`, value by value, within `tolerance`.
///
/// Values given here carry no proof: a tolerance is taken whatever computed them, a shader
/// declaring the exact tier included. Only [`Outputs::check`](crate::Outputs::check) and
/// [`Buffers::check`](crate::Buffers::check), which know what computed the values, hold
/// values proven exact to bit for bit; carrying a proof to bare values is roadmap #46
/// step 38.
///
/// # Errors
///
/// Returns why they do not match, the first that holds of: values of different kinds, a
/// tolerance that cannot apply to them, different lengths, and the first value outside the
/// tolerance, with the inputs `inputs` describes at its index.
pub fn compare(
    actual: Values<'_>,
    expected: Values<'_>,
    tolerance: &Tolerance,
    inputs: Option<Inputs<'_>>,
) -> Result<(), Mismatch> {
    comparing(actual, expected, tolerance, inputs, None)
}

/// [`compare`], a difference naming `adapter`, the GPU that computed `actual`, if any.
///
/// # Errors
///
/// Returns what [`compare`] returns.
pub(crate) fn comparing(
    actual: Values<'_>,
    expected: Values<'_>,
    tolerance: &Tolerance,
    inputs: Option<Inputs<'_>>,
    adapter: Option<&str>,
) -> Result<(), Mismatch> {
    let paired = pairs(actual, expected)?;
    if let Some(why) = tolerance.refuses(expected) {
        return Err(Mismatch::BadTolerance(why));
    }
    if actual.len() != expected.len() {
        return Err(Mismatch::Lengths {
            actual: actual.len(),
            expected: expected.len(),
        });
    }
    let first = paired
        .enumerate()
        .find(|(_, (read, wanted))| !tolerance.admits_value(*read, *wanted));
    first.map_or(Ok(()), |(index, (read, wanted))| {
        Err(Mismatch::Differs {
            index,
            expected: wanted,
            actual: read,
            apart: tolerance.apart_value(read, wanted),
            inputs: inputs.map(|describe| describe(index)),
            adapter: adapter.map(str::to_owned),
        })
    })
}
