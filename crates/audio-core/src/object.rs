//! The contract every box implements.

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::any::Any;
use core::fmt;
use core::num::NonZeroU32;
use core::ops::Deref;

use crate::PortKind;
use crate::host::Raw as _;
use crate::math::ramp::bounded_ratio;
use crate::math::{Constructor, Shown};
use crate::output::silent_blocks;
use crate::{BLOCK_SIZE, Binary32, Binary64, Block, Sample, SampleRate, flush};

/// A capability a box needs from the host platform.
///
/// More will come (`#[non_exhaustive]`): a match outside this crate needs a wildcard arm.
///
/// ```compile_fail,E0004
/// fn output(capability: audio_core::Capability) -> bool {
///     match capability {
///         audio_core::Capability::AudioOutput => true,
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Capability {
    /// Sends audio to the host output (speakers, plugin output). The plan sums the
    /// inlets of such boxes into the engine output channels.
    AudioOutput,
}

/// Description of an inlet or an outlet.
///
/// Its texts are borrowed for a built-in box type (`Cow::Borrowed`, in a `const`) and owned
/// for one loaded at run time ([`ObjectSpec::loaded`]).
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "a port of the box contract, built by literal in every box crate: a new field is a new minor version of the contract, which every box crate must revisit"
)]
pub struct PortSpec {
    /// Short name.
    pub name: Cow<'static, str>,
    /// What flows through the port.
    pub description: Cow<'static, str>,
    /// What it carries: an audio signal, or events.
    pub kind: PortKind,
}

/// Description of a parameter: its range and default value.
///
/// Its values are binary64 floats, the precision of the values a box receives
/// (`spec/engine-design.md`, decision 10), which box code never reads: they are private, and
/// only the engine and a host (through [`crate::host::ParamBounds`]) read them, so that a box
/// reaches a raw float through no parameter. A box receives its parameter values as
/// [`Binary64`], from the plan. Reading one outside the engine but through `host` does not
/// compile:
///
/// ```compile_fail,E0616
/// fn default(param: &audio_core::ParamSpec) -> f64 {
///     param.default_value
/// }
/// ```
///
/// The same function through `host` compiles, so the field's privacy is the only error
/// above:
///
/// ```
/// use audio_core::host::ParamBounds;
///
/// fn default(param: &audio_core::ParamSpec) -> f64 {
///     param.default_value()
/// }
/// ```
#[derive(Debug, Clone, Copy)]
pub struct ParamSpec {
    /// Name used in patches.
    pub(crate) name: &'static str,
    /// What the parameter controls.
    pub(crate) description: &'static str,
    /// Value used when the patch does not set it.
    pub(crate) default_value: f64,
    /// Lowest accepted value.
    pub(crate) minimum: f64,
    /// Highest accepted value.
    pub(crate) maximum: f64,
    /// How it takes a message change.
    pub(crate) kind: ParamKind,
}

/// Two parameter specifications are equal only when every field is, a float by its bits, so
/// that two equal specifications render the same bits (a zero's sign included, which a
/// product carries to the samples). It compares its floats by their bits
/// (`float_equality_gate` of xtask).
impl PartialEq for ParamSpec {
    fn eq(&self, other: &Self) -> bool {
        let key = |spec: &Self| {
            (
                spec.name,
                spec.description,
                [spec.default_value, spec.minimum, spec.maximum].map(f64::to_bits),
                spec.kind,
            )
        };
        key(self) == key(other)
    }
}

/// How a parameter takes a message change (`spec/engine-design.md`, decision 5).
///
/// A continuous parameter ramps along its curve, a stepped or a trigger one changes at its
/// frame ("Smoothing"). Checked with its parameter's range ([`ParamSpec::of_kind`]). A
/// module's description gives it as a code, 0 to 2, any other refused as unknown: no code is
/// reserved for a later kind until #12 step 49.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParamKind {
    /// Ramps on a message change, along `curve`, over `ramp` microseconds, a whole number
    /// of frames ([`crate::ramp_frames`]); a ramp of 0 changes at its frame.
    Continuous {
        /// The shape of its ramps.
        curve: Curve,
        /// The duration of its ramps, in microseconds, at most
        /// [`crate::MAX_RAMP_MICROSECONDS`].
        ramp: u64,
    },
    /// Changes at its frame, never ramps.
    Stepped,
    /// Changes at its frame, never ramps: an event, such as a gate or a reset.
    Trigger,
}

impl ParamKind {
    /// Continuous, linear, over `ramp` microseconds.
    #[must_use]
    pub const fn linear(ramp: u64) -> Self {
        Self::Continuous {
            curve: Curve::Linear,
            ramp,
        }
    }

    /// Continuous, exponential, over `ramp` microseconds, through `floor` to or from zero
    /// when it has one.
    #[must_use]
    pub const fn exponential(ramp: u64, floor: Option<f64>) -> Self {
        Self::Continuous {
            curve: Curve::Exponential { floor },
            ramp,
        }
    }
}

/// The shape of a continuous parameter's ramps ([`crate::Ramp`]). Two curves are equal when
/// their floors have the same bits, so that a curve equals itself whatever its floor.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum Curve {
    /// Even steps in the parameter's own unit ([`crate::Ramp::linear`]).
    Linear,
    /// A constant ratio per frame, so that a sweep is even in pitch or in decibels
    /// ([`crate::Ramp::exponential`]): for frequency-like and gain-like parameters.
    Exponential {
        /// The magnitude a ramp to or from zero runs through, at least 2^-126 and at most
        /// the range's largest magnitude; without one, a ramp with a zero end is linear.
        floor: Option<f64>,
    },
}

impl PartialEq for Curve {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Linear, Self::Linear) => true,
            (Self::Exponential { floor }, Self::Exponential { floor: other }) => {
                floor.map(f64::to_bits) == other.map(f64::to_bits)
            }
            _ => false,
        }
    }
}

impl Eq for Curve {}

impl ParamSpec {
    /// The parameter `name`, described by `description`, of default value
    /// `default_value`, accepting `minimum` to `maximum` (inclusive).
    ///
    /// A `const fn`, so that a static spec is checked when it is compiled: [`crate::param!`]
    /// evaluates it in a `const` block, where a refused spec does not compile. A spec built
    /// at run time (a box type loaded then) gets the `Result`. The rule is the one a box
    /// type's description is read by (`host::Description`), one function for both, so that a box
    /// type passes it whoever wrote it.
    ///
    /// # Errors
    ///
    /// Returns a [`ParamSpecError`] naming the first rule of these the range breaks
    /// ([`RangeRule`]), the minimum's before the maximum's: [`RangeRule::NotFinite`] unless
    /// `minimum` and `maximum` are finite, [`RangeRule::Unreachable`] if either is below
    /// 2^-126 in magnitude but not zero (a value there is a zero once flushed, so no value
    /// would reach such a bound, and every comparison with the range is of numbers at least
    /// 2^-126 in magnitude or zeros, which no floating-point mode of a host changes),
    /// [`RangeRule::Reversed`] unless `minimum` is at most `maximum`, [`RangeRule::Width`]
    /// unless the range's width, `maximum` less `minimum`, is finite (a ramp across the
    /// range computes it), and [`RangeRule::Default`] unless `default_value`, flushed as a
    /// plan flushes it (below 2^-126 in magnitude, a zero of its sign), is within them, so
    /// that every parameter of every box type has a finite range holding its default, as a
    /// plan, the box laws and the fingerprint battery give it.
    pub const fn new(
        name: &'static str,
        description: &'static str,
        default_value: f64,
        minimum: f64,
        maximum: f64,
    ) -> Result<Self, ParamSpecError> {
        Self::validated(name, description, default_value, minimum, maximum)
    }

    /// The parameter `name`, as [`ParamSpec::new`] builds it, of kind `kind`.
    ///
    /// # Errors
    ///
    /// As [`ParamSpec::new`], then, for its kind: [`RangeRule::Ramp`] for a ramp longer
    /// than [`crate::MAX_RAMP_MICROSECONDS`], then, for an exponential curve,
    /// [`RangeRule::Floor`] for a floor that is not finite, below 2^-126 or above the
    /// range's largest magnitude, and [`RangeRule::Ratio`] when the ratio of the range's
    /// largest magnitude to its least non-zero one, or to the floor, is above 2^1021.
    pub const fn of_kind(
        name: &'static str,
        description: &'static str,
        default_value: f64,
        minimum: f64,
        maximum: f64,
        kind: ParamKind,
    ) -> Result<Self, ParamSpecError> {
        let rule = match range_rule(default_value, minimum, maximum) {
            Ok(()) => kind_rule(kind, minimum, maximum),
            refused => refused,
        };
        match rule {
            Ok(()) => Ok(Self {
                name,
                description,
                default_value,
                minimum,
                maximum,
                kind,
            }),
            Err(rule) => Err(ParamSpecError { name, rule }),
        }
    }

    /// [`ParamSpec::new`]'s body, a function of its own so that mutation testing reaches it:
    /// cargo-mutants never mutates a function named `new`.
    ///
    /// # Errors
    ///
    /// As [`ParamSpec::new`].
    const fn validated(
        name: &'static str,
        description: &'static str,
        default_value: f64,
        minimum: f64,
        maximum: f64,
    ) -> Result<Self, ParamSpecError> {
        Self::of_kind(
            name,
            description,
            default_value,
            minimum,
            maximum,
            ParamKind::linear(0),
        )
    }

    /// Its name, used in patches.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// What it controls.
    #[must_use]
    pub const fn description(&self) -> &'static str {
        self.description
    }

    /// How it takes a message change.
    #[must_use]
    pub const fn kind(&self) -> ParamKind {
        self.kind
    }

    /// Whether `value`, flushed as a plan flushes it (below 2^-126 in magnitude, a zero of
    /// its sign, decided from its bits), is within range. Always `false` for NaN.
    #[must_use]
    pub const fn accepts(&self, value: f64) -> bool {
        within(value, self.minimum, self.maximum).is_some()
    }

    /// `picked` if this parameter's range accepts it ([`ParamSpec::accepts`]), else the
    /// default, which no range refuses, flushed as a plan flushes a value: the one rule of
    /// [`ParamValues::within`] and [`DrivenValues::within`].
    const fn kept(&self, picked: f64) -> Binary64 {
        match within(picked, self.minimum, self.maximum) {
            Some(value) => value,
            None => Binary64::new(self.default_value).as_parameter(),
        }
    }

    /// `value` flushed as a plan flushes it, if it is then within range: the one rule of
    /// [`ParamValues::of`], [`DrivenValues::of`] and a plan's reading of a patch's values,
    /// each flushed once.
    pub(crate) fn checked(&self, value: Binary64) -> Option<Binary64> {
        within(value.raw(), self.minimum, self.maximum)
    }

    /// `value`, finite, clamped to the range, then flushed as a plan flushes a value: a
    /// value given while the engine runs, at the parameter's boundary (decision 5 of
    /// `spec/engine-design.md`, "Input domain"), and each frame of a ramp between two values
    /// of the range, which a rounding may carry an ulp past its end. A clamped value is a
    /// bound, which [`ParamSpec::new`] keeps of a magnitude a flush keeps, or a value
    /// between them.
    pub(crate) const fn clamped(&self, value: f64) -> Binary64 {
        let held = if value < self.minimum {
            self.minimum
        } else if value > self.maximum {
            self.maximum
        } else {
            value
        };
        Binary64::new(flush::parameter(held))
    }
}

/// `value` flushed as a plan flushes it (below 2^-126 in magnitude, a zero of its sign), if
/// it is then within `minimum` to `maximum`: the one comparison of a value with a range, of
/// every check of a value ([`ParamSpec::accepts`], [`ParamSpec::kept`],
/// [`ParamSpec::checked`]) and of a default ([`range_rule`]).
const fn within(value: f64, minimum: f64, maximum: f64) -> Option<Binary64> {
    let flushed = flush::parameter(value);
    if minimum <= flushed && flushed <= maximum {
        Some(Binary64::new(flushed))
    } else {
        None
    }
}

/// The text `held` holds, borrowed or owned, as a `const fn` reads it.
#[expect(
    clippy::ptr_arg,
    reason = "a `const fn` cannot dereference a `Cow` (`Deref` is not const): it matches its variants, so it takes the `Cow` itself"
)]
const fn text<'held>(held: &'held Cow<'static, str>) -> &'held str {
    match held {
        Cow::Borrowed(text) => text,
        Cow::Owned(text) => text.as_str(),
    }
}

/// The list `held` holds, borrowed or owned, as a `const fn` reads it.
#[expect(
    clippy::ptr_arg,
    reason = "a `const fn` cannot dereference a `Cow` (`Deref` is not const): it matches its variants, so it takes the `Cow` itself"
)]
const fn list<'held, T: Clone>(held: &'held Cow<'static, [T]>) -> &'held [T] {
    match held {
        Cow::Borrowed(list) => list,
        Cow::Owned(list) => list.as_slice(),
    }
}

/// A bound of a parameter's range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Bound {
    /// The least value of the range.
    Minimum,
    /// The greatest value of the range.
    Maximum,
}

/// The rule of a parameter's range a range breaks.
///
/// The one rule of every box type's ranges ([`ParamSpec::new`],
/// [`crate::host::Fault::Range`]), each with one text, which the compile error of
/// [`crate::param!`], [`ParamSpecError`]'s display and a module's refusal share
/// ([`RangeRule::reason`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RangeRule {
    /// This bound is not finite.
    NotFinite(Bound),
    /// This bound is below 2^-126 in magnitude but not zero: no value reaches it once
    /// flushed.
    Unreachable(Bound),
    /// The minimum is above the maximum.
    Reversed,
    /// The width, the maximum less the minimum, is not finite in binary64.
    Width,
    /// The default, flushed, is not within the range: outside it, or not a number.
    Default,
    /// A continuous parameter's ramp is longer than [`crate::MAX_RAMP_MICROSECONDS`].
    Ramp,
    /// An exponential curve's floor is not finite, is below 2^-126 or is above the range's
    /// largest magnitude.
    Floor,
    /// The ratio of an exponential curve's largest magnitude in range to its least non-zero
    /// one, or to its floor, is above 2^1021: a ramp would take the logarithm of a ratio
    /// beyond the bounds every host answers alike.
    Ratio,
}

impl RangeRule {
    /// Why the range is refused, in words, of a parameter: "its minimum is not finite".
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::NotFinite(Bound::Minimum) => "its minimum is not finite",
            Self::NotFinite(Bound::Maximum) => "its maximum is not finite",
            Self::Unreachable(Bound::Minimum) => {
                "its minimum is below 2^-126 in magnitude but not zero: no value reaches it"
            }
            Self::Unreachable(Bound::Maximum) => {
                "its maximum is below 2^-126 in magnitude but not zero: no value reaches it"
            }
            Self::Reversed => "its minimum is above its maximum",
            Self::Width => "its width, its maximum less its minimum, is not finite in binary64",
            Self::Default => "its default, flushed, is not within its range",
            Self::Ramp => "its ramp is longer than the longest, MAX_RAMP_MICROSECONDS",
            Self::Floor => {
                "its floor is not finite, is below 2^-126 or is above its largest magnitude"
            }
            Self::Ratio => {
                "the ratio of its largest magnitude to its least, or to its floor, is above 2^1021"
            }
        }
    }
}

/// The one rule of a parameter's range, for every box type, built in ([`ParamSpec::new`])
/// or described by a module (`spec/box-contract.md`): `minimum` and `maximum` finite,
/// neither below 2^-126 in magnitude but zero (no value reaches such a bound once flushed),
/// in order as IEEE 754 compares numbers, a zero of either sign equal to the other; the
/// width, `maximum` less `minimum`, finite (a ramp across the range computes it);
/// `default_value`, flushed as a plan flushes it, within them. Decided by the faults in
/// that order (the minimum's before the maximum's), so that a range refused for two reasons
/// names the first.
///
/// No floating-point mode of a host changes the answer: the bounds are compared once they
/// are known to be zeros or at least 2^-126 in magnitude, which no mode flushes, and the
/// width is decided in integers ([`infinite_width`]).
pub(crate) const fn range_rule(
    default_value: f64,
    minimum: f64,
    maximum: f64,
) -> Result<(), RangeRule> {
    if !minimum.is_finite() {
        return Err(RangeRule::NotFinite(Bound::Minimum));
    }
    if !maximum.is_finite() {
        return Err(RangeRule::NotFinite(Bound::Maximum));
    }
    if !reachable(minimum) {
        return Err(RangeRule::Unreachable(Bound::Minimum));
    }
    if !reachable(maximum) {
        return Err(RangeRule::Unreachable(Bound::Maximum));
    }
    if minimum > maximum {
        return Err(RangeRule::Reversed);
    }
    if infinite_width(minimum, maximum) {
        return Err(RangeRule::Width);
    }
    if within(default_value, minimum, maximum).is_some() {
        Ok(())
    } else {
        Err(RangeRule::Default)
    }
}

/// The rule of a parameter's kind, given a range the range rule accepts: a continuous
/// parameter's ramp at most [`crate::MAX_RAMP_MICROSECONDS`]; an exponential curve's floor
/// finite, at least 2^-126 and at most the range's largest magnitude `L`; and `L` over the
/// least non-zero magnitude in range (2^-126 when the range reaches zero, a flushed value
/// being zero below it), and over the floor, at most 2^1021, so that no ramp between two
/// values in range, or between one and the floor, is refused ([`crate::RampError::Ratio`]):
/// every ratio of two such magnitudes is at most one of those, and its reciprocal at least
/// 2^-1021, both normal. Every value compared is zero or at least 2^-126 in magnitude, and
/// the bound is checked without a quotient (`math::ramp::bounded_ratio`), which no
/// floating-point mode of a host changes.
pub(crate) const fn kind_rule(
    kind: ParamKind,
    minimum: f64,
    maximum: f64,
) -> Result<(), RangeRule> {
    let ParamKind::Continuous { curve, ramp } = kind else {
        return Ok(());
    };
    if ramp > crate::ramp::MAX_RAMP_MICROSECONDS {
        return Err(RangeRule::Ramp);
    }
    let Curve::Exponential { floor } = curve else {
        return Ok(());
    };
    // Each bound's magnitude is held to the rule, the largest among them, so that no choice
    // between two equal magnitudes is made, which no test could tell apart.
    let (low, high) = (minimum.abs(), maximum.abs());
    // The least non-zero magnitude: 2^-126 when the range reaches zero; else the bound
    // nearer zero, the minimum of a positive range, the maximum of a negative one.
    let least = if minimum <= 0.0_f64 && 0.0_f64 <= maximum {
        flush::SMALLEST_NORMAL_32
    } else if minimum.is_sign_negative() {
        high
    } else {
        low
    };
    if let Some(floor) = floor {
        if !(floor.is_finite()
            && flush::SMALLEST_NORMAL_32 <= floor
            && (floor <= low || floor <= high))
        {
            return Err(RangeRule::Floor);
        }
        if !(bounded_ratio(low, floor) && bounded_ratio(high, floor)) {
            return Err(RangeRule::Ratio);
        }
    }
    if bounded_ratio(low, least) && bounded_ratio(high, least) {
        Ok(())
    } else {
        Err(RangeRule::Ratio)
    }
}

/// Whether the width of a finite range in order, `maximum` less `minimum`, is infinite in
/// binary64 rounded to nearest, ties to even, whatever the rounding of the host.
///
/// It is exactly when the width is at least 2^1024 - 2^970, halfway from the largest binary64
/// to 2^1024, whose tie goes to the even 2^1024. Only bounds of opposite signs reach it, one
/// of them at least 2^1023 in magnitude, so a multiple of 2^971 ([`units`] holds it exactly);
/// what is left to reach is then a multiple of 2^970, which the other reaches exactly when
/// its whole units do.
const fn infinite_width(minimum: f64, maximum: f64) -> bool {
    minimum.is_sign_negative() != maximum.is_sign_negative()
        && units(minimum).saturating_add(units(maximum)) >= HALFWAY
}

/// 2^1024 - 2^970 in units of 2^970 ([`units`]).
const HALFWAY: u64 = (1 << 54) - 1;

/// The whole units of 2^970 in the magnitude of `bound`, a finite binary64: below 2^54.
///
/// A normal number is its 53-bit significand times 2^(exponent - 1075), so its units are the
/// significand shifted by exponent - 2045: left by 1 at the largest exponent, 2046, else
/// right. A subnormal number, whose significand the leading bit added here misstates, is
/// shifted out whole, as every number below 2^970.
const fn units(bound: f64) -> u64 {
    let bits = bound.to_bits();
    let [high, low, ..] = bits.to_be_bytes();
    let exponent = u32::from_be_bytes([0, 0, high & 0x7f, low]).wrapping_shr(4);
    let significand = (bits & ((1 << 52) - 1)).saturating_add(1 << 52);
    match exponent {
        2046 => significand.wrapping_shl(1),
        smaller => significand.unbounded_shr(2045_u32.saturating_sub(smaller)),
    }
}

/// Whether a value can be `bound` once flushed: a zero, or at least 2^-126 in magnitude,
/// which [`flush::parameter`] leaves as they are, told from bits the optimizer cannot turn
/// into a float comparison ([`flush::kept_as_parameter`]).
const fn reachable(bound: f64) -> bool {
    flush::kept_as_parameter(bound)
}

/// A [`ParamSpec`] checked when the program is compiled.
///
/// [`ParamSpec::new`] evaluated in a `const` block, so that a parameter whose range is not
/// finite, or whose default lies outside it, does not compile, the compiler's error saying
/// which rule it breaks ([`ParamSpecError`]). The way to write the parameters of a static box
/// type:
///
/// ```
/// static FREQUENCY: audio_core::ParamSpec =
///     audio_core::param!("frequency", "in hertz", 440.0, 0.0, 20_000.0);
/// ```
///
/// Five arguments give a continuous, linear parameter without a ramp
/// ([`ParamSpec::new`]); a sixth gives its kind ([`ParamSpec::of_kind`]), which is checked
/// too:
///
/// ```
/// use audio_core::ParamKind;
///
/// static CUTOFF: audio_core::ParamSpec = audio_core::param!(
///     "cutoff",
///     "in hertz",
///     1_000.0,
///     20.0,
///     20_000.0,
///     ParamKind::exponential(20_000, None),
/// );
/// ```
///
/// A floor above the range's largest magnitude does not compile:
///
/// ```compile_fail,E0080
/// use audio_core::ParamKind;
///
/// static HIGH: audio_core::ParamSpec =
///     audio_core::param!("gain", "", 0.5, 0.0, 1.0, ParamKind::exponential(0, Some(2.0)));
/// ```
///
/// A default above the maximum, below the minimum, not a number, or below 2^-126 in
/// magnitude where the range starts above zero (flushed, it is zero), does not compile:
///
/// ```compile_fail,E0080
/// static LOUD: audio_core::ParamSpec = audio_core::param!("gain", "", 1.5, 0.0, 1.0);
/// ```
///
/// ```compile_fail,E0080
/// static LOW: audio_core::ParamSpec = audio_core::param!("gain", "", -0.5, 0.0, 1.0);
/// ```
///
/// ```compile_fail,E0080
/// static NAN: audio_core::ParamSpec = audio_core::param!("gain", "", f64::NAN, 0.0, 1.0);
/// ```
///
/// ```compile_fail,E0080
/// static TINY: audio_core::ParamSpec =
///     audio_core::param!("t", "", 1e-40, 1.1754943508222875e-38, 1.0);
/// ```
///
/// Nor does a range that is not finite, one whose minimum is above its maximum, or one with
/// a bound below 2^-126 in magnitude but zero, which no value reaches (flushed, a value
/// there is zero):
///
/// ```compile_fail,E0080
/// static SUBNORMAL: audio_core::ParamSpec = audio_core::param!("t", "", 0.5, 1e-40, 1.0);
/// ```
///
/// The same range from zero compiles, so its subnormal minimum is the only error above:
///
/// ```
/// static ZERO: audio_core::ParamSpec = audio_core::param!("t", "", 0.5, 0.0, 1.0);
/// ```
///
/// ```compile_fail,E0080
/// static OPEN: audio_core::ParamSpec =
///     audio_core::param!("gain", "", 0.5, 0.0, f64::INFINITY);
/// ```
///
/// Nor does a range whose width, its maximum less its minimum, is not finite in binary64,
/// which a ramp across it would compute:
///
/// ```compile_fail,E0080
/// static WIDE: audio_core::ParamSpec =
///     audio_core::param!("gain", "", 0.0, -1.0e308, 1.0e308);
/// ```
///
/// ```compile_fail,E0080
/// static EMPTY: audio_core::ParamSpec = audio_core::param!("gain", "", 0.5, 1.0, 0.0);
/// ```
#[macro_export]
macro_rules! param {
    ($name:expr, $description:expr, $default_value:expr, $minimum:expr, $maximum:expr $(,)?) => {
        const {
            match $crate::ParamSpec::new($name, $description, $default_value, $minimum, $maximum) {
                ::core::result::Result::Ok(spec) => spec,
                ::core::result::Result::Err(refused) => ::core::panic!("{}", refused.reason()),
            }
        }
    };
    (
        $name:expr,
        $description:expr,
        $default_value:expr,
        $minimum:expr,
        $maximum:expr,
        $kind:expr $(,)?
    ) => {
        const {
            match $crate::ParamSpec::of_kind(
                $name,
                $description,
                $default_value,
                $minimum,
                $maximum,
                $kind,
            ) {
                ::core::result::Result::Ok(spec) => spec,
                ::core::result::Result::Err(refused) => ::core::panic!("{}", refused.reason()),
            }
        }
    };
}

/// The parameter values of a box instance, owned, with the box type they were checked
/// against: one per entry of its [`ObjectSpec::params`], in its order, each within its
/// parameter's range.
///
/// In binary64 whatever the precision of the render (`spec/engine-design.md`, decision 10),
/// and never below 2^-126 in magnitude but zero: such a value is a zero of its sign
/// (decisions 5 and 11), the flush a plan applies to a patch's parameters. Outside the
/// engine, only [`ParamValues::of`], [`ParamValues::within`] and [`ParamValues::defaults`]
/// build one, from the box type's spec, which it keeps ([`ParamValues::spec`]): an instance
/// is created from the values alone ([`Dispatch::create`]), of the box type they were
/// checked against, and given only values of its own box type afterwards
/// ([`BoxInstance::receive`], [`Typed`]), so a box can rely on all of it, as [`Values`] and
/// [`Driving`] hand it, whoever created it (the plan, the box laws, the fingerprint battery
/// or a host), as long as an instance is tied to the box type that created it (the
/// precondition of [`Typed::new`]). No unchecked constructor is public:
///
/// ```compile_fail,E0599
/// let _values = audio_core::ParamValues::new([audio_core::Binary64::new(1e9)]);
/// ```
///
/// Laid out in C order with the spec first: the layout measured cheapest to load a plan
/// with, and the smallest module (`spec/benchmarks.md`, "Measured design choices", "A box's
/// parameters, with their box type"); the order of its fields changes no value.
#[derive(Debug, Clone)]
#[repr(C)]
pub struct ParamValues {
    /// The box type the values were checked against.
    spec: Spec,
    /// The values, one per parameter of `spec`, in order.
    values: Vec<Binary64>,
}

/// Why a parameter is refused ([`ParamSpec::new`]): the rule of its range it breaks, the one
/// rule of every box type's ranges, as a module's description names its refusals
/// ([`crate::host::Fault::Range`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParamSpecError {
    /// The parameter.
    name: &'static str,
    /// The rule its range breaks.
    rule: RangeRule,
}

impl ParamSpecError {
    /// Why the parameter is refused, in words, without its name ([`RangeRule::reason`]).
    #[must_use]
    pub const fn reason(self) -> &'static str {
        self.rule.reason()
    }

    /// The parameter refused.
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.name
    }

    /// The rule its range breaks.
    #[must_use]
    pub const fn rule(self) -> RangeRule {
        self.rule
    }
}

impl fmt::Display for ParamSpecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "parameter \"{}\": {}", self.name(), self.reason())
    }
}

/// An error of its own, with no cause: a host passes it on as any other.
impl core::error::Error for ParamSpecError {}

/// Why parameter values are not those of a box type: values given one per parameter
/// ([`ParamValues::of`]), or blocks of values given one per parameter
/// ([`DrivenValues::of`]).
///
/// Each carries the box type refused ([`Spec`], a clone of its `Arc` made only when values
/// are refused), so that the names it shows are those of the box type's own spec, borrowed or
/// owned ([`ParamError::kind`], [`ParamError::parameter`]). Two are equal when they are of the
/// same box type, the same `Arc` ([`Typed`]), and equal in every other field.
///
/// A number is written as Rust's `Debug` writes it, the shortest form that reads back
/// exactly, with an exponent past 16 digits, as a module's description writes its refusals.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum ParamError {
    /// Not one value per parameter of the box type ([`ParamValues::of`]).
    Count {
        /// The box type.
        spec: Spec,
        /// How many parameters it has.
        expected: usize,
        /// How many values were given.
        given: usize,
    },
    /// Not one block of values per parameter of the box type ([`DrivenValues::of`]).
    Blocks {
        /// The box type.
        spec: Spec,
        /// How many parameters it has.
        expected: usize,
        /// How many blocks were given.
        given: usize,
    },
    /// A value its parameter's range does not hold once flushed, or not a number
    /// ([`ParamValues::of`]).
    OutOfRange {
        /// The box type.
        spec: Spec,
        /// The place of the parameter among the box type's, from 0.
        param: usize,
        /// The bits of the binary64 value refused, as it was given.
        bits: u64,
        /// The bits of the parameter's lowest accepted value.
        minimum: u64,
        /// The bits of the parameter's highest accepted value.
        maximum: u64,
    },
    /// A value of a block its parameter's range does not hold once flushed, or not a number
    /// ([`DrivenValues::of`]): the first, in the order of the parameters, then of the frames.
    DrivenOutOfRange {
        /// The box type.
        spec: Spec,
        /// The place of the parameter among the box type's, from 0.
        param: usize,
        /// The frame of the block, from 0.
        frame: usize,
        /// The bits of the binary64 value refused, as it was given.
        bits: u64,
        /// The bits of the parameter's lowest accepted value.
        minimum: u64,
        /// The bits of the parameter's highest accepted value.
        maximum: u64,
    },
}

impl ParamError {
    /// The box type whose values are refused.
    #[must_use]
    pub const fn spec(&self) -> &Spec {
        match self {
            Self::Count { spec, .. }
            | Self::Blocks { spec, .. }
            | Self::OutOfRange { spec, .. }
            | Self::DrivenOutOfRange { spec, .. } => spec,
        }
    }

    /// The name of the box type whose values are refused.
    #[must_use]
    pub fn kind(&self) -> &str {
        self.spec().name()
    }

    /// The name of the parameter whose value is refused, for a value out of its range; none
    /// for a count refused, and for a place the box type has no parameter at, which no
    /// refusal of [`ParamValues::of`] or [`DrivenValues::of`] holds.
    #[must_use]
    pub fn parameter(&self) -> Option<&str> {
        match self {
            Self::Count { .. } | Self::Blocks { .. } => None,
            Self::OutOfRange { spec, param, .. } | Self::DrivenOutOfRange { spec, param, .. } => {
                spec.params().get(*param).map(ParamSpec::name)
            }
        }
    }

    /// Every field but the box type, in one tuple per variant, as [`PartialEq`] compares them.
    const fn fields(&self) -> (u8, [usize; 3], [u64; 3]) {
        match *self {
            Self::Count {
                expected, given, ..
            } => (0, [expected, given, 0], [0; 3]),
            Self::Blocks {
                expected, given, ..
            } => (1, [expected, given, 0], [0; 3]),
            Self::OutOfRange {
                param,
                bits,
                minimum,
                maximum,
                ..
            } => (2, [param, 0, 0], [bits, minimum, maximum]),
            Self::DrivenOutOfRange {
                param,
                frame,
                bits,
                minimum,
                maximum,
                ..
            } => (3, [param, frame, 0], [bits, minimum, maximum]),
        }
    }
}

/// The same box type, the same `Arc` ([`Typed`]), the same variant and every other field
/// equal.
impl PartialEq for ParamError {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(self.spec(), other.spec()) && self.fields() == other.fields()
    }
}

impl fmt::Display for ParamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = self.kind();
        let name = self.parameter().unwrap_or_default();
        match *self {
            Self::Count {
                expected, given, ..
            } => write!(
                f,
                "box type \"{kind}\" takes {expected} parameter value(s), not {given}"
            ),
            Self::Blocks {
                expected, given, ..
            } => write!(
                f,
                "box type \"{kind}\" takes {expected} block(s) of values, one per parameter, not {given}"
            ),
            Self::OutOfRange {
                bits,
                minimum,
                maximum,
                ..
            } => write!(
                f,
                "parameter \"{name}\" of box type \"{kind}\": {} is not within [{}, {}]",
                Shown(bits),
                Shown(minimum),
                Shown(maximum)
            ),
            Self::DrivenOutOfRange {
                frame,
                bits,
                minimum,
                maximum,
                ..
            } => write!(
                f,
                "parameter \"{name}\" of box type \"{kind}\", frame {frame}: {} is not within [{}, {}]",
                Shown(bits),
                Shown(minimum),
                Shown(maximum)
            ),
        }
    }
}

/// An error of its own, with no cause: a host passes it on as any other.
impl core::error::Error for ParamError {}

impl ParamValues {
    /// The parameter values `values` of the box type `spec`: one per parameter, in order,
    /// each nonzero one below 2^-126 in magnitude made a zero of its sign, then checked
    /// against its parameter's range ([`ParamSpec::accepts`], as a plan checks a patch's
    /// value); every other value keeps its bits.
    ///
    /// # Errors
    ///
    /// Returns [`ParamError::Count`] unless there is one value per parameter, and
    /// [`ParamError::OutOfRange`] for the first value its range does not hold, or NaN, as
    /// it was given.
    pub fn of(spec: &Spec, values: &[Binary64]) -> Result<Self, ParamError> {
        if values.len() != spec.params.len() {
            return Err(ParamError::Count {
                spec: Arc::clone(spec),
                expected: spec.params.len(),
                given: values.len(),
            });
        }
        values
            .iter()
            .zip(spec.params())
            .enumerate()
            .map(|(index, (&value, param))| {
                param.checked(value).ok_or_else(|| ParamError::OutOfRange {
                    spec: Arc::clone(spec),
                    param: index,
                    bits: value.raw().to_bits(),
                    minimum: param.minimum.to_bits(),
                    maximum: param.maximum.to_bits(),
                })
            })
            .collect::<Result<_, _>>()
            .map(|values| Self {
                spec: Arc::clone(spec),
                values,
            })
    }

    /// The default values of the box type `spec`, each flushed as a plan flushes it: within
    /// its range, as [`ParamSpec::new`] checks.
    #[must_use]
    pub fn defaults(spec: &Spec) -> Self {
        Self {
            spec: Arc::clone(spec),
            values: spec
                .params
                .iter()
                .map(|param| Binary64::new(param.default_value).as_parameter())
                .collect(),
        }
    }

    /// The parameter values of the box type `spec` that `pick` picks, called once per
    /// parameter, in order: each value its parameter's range accepts
    /// ([`ParamSpec::accepts`]), else the parameter's default, which no range refuses, each
    /// flushed as a plan flushes it. So that a caller trying values of every range (the box
    /// laws, the fingerprint battery) is given values of the box type whatever it picks,
    /// with no error to handle: a value picked outside a range, or not a number, is its
    /// default, tried anyway. That is a rule of the callers trying values, not the
    /// engine's: a plan refuses a patch's value outside its range, and a value given while
    /// the engine runs is clamped or held (decision 5 of `spec/engine-design.md`, #12 step
    /// 15).
    #[must_use]
    pub fn within(spec: &Spec, mut pick: impl FnMut(&ParamSpec) -> f64) -> Self {
        Self {
            spec: Arc::clone(spec),
            values: spec
                .params
                .iter()
                .map(|param| param.kept(pick(param)))
                .collect(),
        }
    }

    /// The parameter values `values` of the box type `spec`, which the plan has checked
    /// against their ranges and flushed as [`ParamValues::of`] would: taken as they are, so
    /// that a patch's parameters are read with no second flush (the plan tests check what a
    /// box is given).
    pub(crate) fn flushed(spec: &Spec, values: Vec<Binary64>) -> Self {
        Self {
            spec: Arc::clone(spec),
            values,
        }
    }

    /// The box type the values were checked against, whose instance they create.
    #[must_use]
    pub const fn spec(&self) -> &Spec {
        &self.spec
    }

    /// The values, in order.
    pub(crate) fn values(&self) -> &[Binary64] {
        &self.values
    }

    /// The values, to be changed in place by a plan, each to a value of its parameter's
    /// range, flushed ([`ParamSpec::clamped`]), so that they keep their promise.
    pub(crate) fn values_mut(&mut self) -> &mut [Binary64] {
        &mut self.values
    }

    /// The values, borrowed, as a box is created with them and given them afterwards
    /// ([`Params::array`]).
    #[must_use]
    pub fn params(&self) -> Params<'_> {
        Params(&self.values)
    }
}

/// The values that drive the parameters of a box type over one block.
///
/// A block of values per parameter, frame `f` of the `k`-th the value of the `k`-th
/// parameter at frame `f`, each within its parameter's range, never below 2^-126 in
/// magnitude but zero.
///
/// What [`BoxInstance::run_driven`] takes, so that a box's driven body receives only values
/// of its box type's ranges ([`Driven::process_driven`]): outside the engine, only
/// [`DrivenValues::of`] and [`DrivenValues::within`] build one, from the box type's spec,
/// which it keeps, and an instance refuses those of another box type ([`Typed`]). No
/// unchecked constructor is public:
///
/// ```compile_fail,E0599
/// let _values = audio_core::DrivenValues::<64>::new(vec![[audio_core::Binary64::new(1e9); 64]]);
/// ```
///
/// Built off the audio thread: [`DrivenValues::of`] takes the blocks it is given, allocating
/// nothing more, and an instance is given it by reference; [`DrivenValues::refill`] writes
/// the next values in the same blocks, without the heap.
#[derive(Debug, Clone)]
pub struct DrivenValues<const N: usize = BLOCK_SIZE> {
    /// The box type the values were checked against.
    spec: Spec,
    /// A block of values per parameter of `spec`, in order.
    blocks: Vec<Block<Binary64, N>>,
}

impl<const N: usize> DrivenValues<N> {
    /// The values `blocks` driving the parameters of the box type `spec`: one block per
    /// parameter, in order, each value below 2^-126 in magnitude made a zero of its sign,
    /// then checked against its parameter's range ([`ParamSpec::accepts`], as
    /// [`ParamValues::of`] checks a value); every other value keeps its bits.
    ///
    /// # Errors
    ///
    /// Returns [`ParamError::Blocks`] unless there is one block per parameter, and
    /// [`ParamError::DrivenOutOfRange`] for the first value its range does not hold, or NaN,
    /// as it was given, with its frame, in the order of the parameters, then of the frames.
    pub fn of(spec: &Spec, mut blocks: Vec<Block<Binary64, N>>) -> Result<Self, ParamError> {
        if blocks.len() != spec.params.len() {
            return Err(ParamError::Blocks {
                spec: Arc::clone(spec),
                expected: spec.params.len(),
                given: blocks.len(),
            });
        }
        for (index, (block, param)) in blocks.iter_mut().zip(spec.params()).enumerate() {
            for (frame, value) in block.iter_mut().enumerate() {
                *value = param
                    .checked(*value)
                    .ok_or_else(|| ParamError::DrivenOutOfRange {
                        spec: Arc::clone(spec),
                        param: index,
                        frame,
                        bits: value.raw().to_bits(),
                        minimum: param.minimum.to_bits(),
                        maximum: param.maximum.to_bits(),
                    })?;
            }
        }
        Ok(Self {
            spec: Arc::clone(spec),
            blocks,
        })
    }

    /// The values of the box type `spec` that `pick` picks, called with each parameter's
    /// place and the parameter, then each frame, parameter by parameter in order, frame by
    /// frame within each: as [`ParamValues::within`] takes a value, the value if its
    /// parameter's range accepts it, else the parameter's default, each flushed. So that a
    /// caller trying values of every range (the box laws) drives a box with values of its
    /// box type whatever it picks, with no error to handle; a rule of those callers, not the
    /// engine's, as [`ParamValues::within`] says. Made on the heap, at any engine block: an
    /// array of the largest would not fit a thread's stack; [`DrivenValues::refill`] then
    /// writes the next block's values in the same blocks.
    #[must_use]
    pub fn within(spec: &Spec, pick: impl FnMut(usize, &ParamSpec, usize) -> f64) -> Self {
        let mut values = Self::scratch(spec, spec.params.len());
        values.refill(pick);
        values
    }

    /// Writes in its blocks the values of its box type that `pick` picks, as
    /// [`DrivenValues::within`] makes them, the same calls in the same order giving the same
    /// bits, without the heap: so that whoever drives an instance block after block outside a
    /// plan (a host, a module, a test) makes its blocks once, at any engine block, then
    /// refills them.
    pub fn refill(&mut self, mut pick: impl FnMut(usize, &ParamSpec, usize) -> f64) {
        for (index, (block, param)) in self.blocks.iter_mut().zip(self.spec.params()).enumerate() {
            for (frame, value) in block.iter_mut().enumerate() {
                *value = param.kept(pick(index, param, frame));
            }
        }
    }

    /// The box type the values were checked against.
    #[must_use]
    pub const fn spec(&self) -> &Spec {
        &self.spec
    }

    /// A plan's driven scratch: `blocks` silent blocks, as many as the largest parameter
    /// count of its box types, `spec` one of them. Reserved when the plan is built, so that
    /// driving a box never allocates; one per plan, its instances running one after another
    /// on one thread (one per worker when processing goes parallel, #12 step 33).
    pub(crate) fn scratch(spec: &Spec, blocks: usize) -> Self {
        Self {
            spec: Arc::clone(spec),
            blocks: silent_blocks::<Binary64, N>(blocks),
        }
    }

    /// The scratch's first blocks, one per parameter of the box type `spec`, which it then
    /// drives: the plan writes in each block values of its parameter's range, flushed
    /// ([`ParamSpec::clamped`]), so that they keep their promise. None beyond the scratch's
    /// blocks, which the plan sizes for its largest box type. The spec is cloned only when
    /// it changes: an atomic count, never an allocation, and never the last reference, which
    /// the box's own values hold.
    pub(crate) fn lend(&mut self, spec: &Spec) -> &mut [Block<Binary64, N>] {
        if !Arc::ptr_eq(&self.spec, spec) {
            self.spec = Arc::clone(spec);
        }
        let blocks = &mut self.blocks;
        let count = spec.params.len().min(blocks.len());
        blocks.get_mut(..count).unwrap_or_default()
    }

    /// The blocks that drive the box type's parameters: one per parameter, the scratch's
    /// first ones when a plan lends it ([`DrivenValues::lend`]).
    fn driving(&self) -> &[Block<Binary64, N>] {
        self.blocks
            .get(..self.spec.params.len())
            .unwrap_or_default()
    }
}

/// The parameter values of a box, borrowed from [`ParamValues`]: those it is created with,
/// and those it is given afterwards ([`BoxInstance::receive`]).
///
/// They keep its promise: one per parameter of the box type, in order, each within its
/// range, in binary64, none below 2^-126 in magnitude but zero. Passed by value, as cheap
/// as a slice (two words: a reference to the owned values made loading a plan dearer,
/// `spec/benchmarks.md`), and read as one.
#[derive(Debug, Clone, Copy)]
pub struct Params<'values>(&'values [Binary64]);

impl Params<'_> {
    /// The values as [`Values`] of `K`, one per parameter of a box type of `K`, which the engine
    /// hands a box ([`Create`], [`Typed`]) for it to take apart by pattern
    /// (`let [frequency] = values.get();`); none when there are not `K`. The values of a box
    /// type are as many as its parameters ([`ParamValues`]), so it is never none where `K` is
    /// that number, as [`Create`] requires of a box type.
    #[must_use]
    pub fn array<const K: usize>(self) -> Option<Values<K>> {
        self.0.try_into().ok().map(Values)
    }
}

/// The values of a box type's `K` parameters as a box receives them ([`Create::create`],
/// [`Driven::set`]).
///
/// One per parameter, in order, each within its range, in binary64, none below 2^-126 in
/// magnitude but zero, as a [`ParamValues`] checked them. Only audio-core builds one, from
/// the values of a [`ParamValues`] ([`Params::array`]), so that no array a caller wrote
/// reaches a box:
///
/// ```compile_fail,E0603
/// let _values = audio_core::Values::<1>([audio_core::Binary64::new(2.0)]);
/// ```
///
/// nor does a box take one in its place:
///
/// ```compile_fail,E0308
/// use audio_core::{Binary64, Create, SampleRate};
///
/// fn give<T: Create<1>>(rate: SampleRate) {
///     let _instance = T::create::<f32, 64>(rate, [Binary64::new(2.0)]);
/// }
/// ```
///
/// It has the layout of the array it holds (`repr(transparent)`) and is given by value, as the
/// array was.
#[repr(transparent)]
#[derive(Debug, Clone, Copy)]
pub struct Values<const K: usize>(pub(crate) [Binary64; K]);

impl<const K: usize> Values<K> {
    /// The values, for a box to take apart by pattern (`let [frequency] = values.get();`).
    #[must_use]
    pub const fn get(self) -> [Binary64; K] {
        self.0
    }
}

/// The values driving a box type's `K` parameters through a block of `N` frames as a box
/// receives them ([`Driven::process_driven`]).
///
/// One block per parameter, in order, each value as [`Values`] holds one, as a
/// [`DrivenValues`] checked them. Only audio-core builds one, from the blocks of a
/// [`DrivenValues`] ([`BoxInstance::run_driven`]), so that no block a caller wrote reaches a
/// box:
///
/// ```compile_fail,E0423
/// let blocks = [[audio_core::Binary64::new(2.0); 64]];
/// let _driving = audio_core::Driving::<64, 1>(&blocks);
/// ```
///
/// It has the layout of the reference it holds (`repr(transparent)`), one pointer, and is given
/// by value, as the reference was.
#[repr(transparent)]
#[derive(Debug, Clone, Copy)]
pub struct Driving<'values, const N: usize, const K: usize>(&'values [Block<Binary64, N>; K]);

impl<'values, const N: usize, const K: usize> Driving<'values, N, K> {
    /// The blocks, for a box to take apart by pattern (`let [frequencies] = driving.blocks();`).
    #[must_use]
    pub const fn blocks(self) -> &'values [Block<Binary64, N>; K] {
        self.0
    }
}

impl Deref for Params<'_> {
    type Target = [Binary64];

    /// The values, in order.
    fn deref(&self) -> &[Binary64] {
        self.0
    }
}

/// A box type's parameters and its way of creating its instances, written once for every
/// precision: the plan calls [`Create::create`] with the [`Sample`] type of the render.
///
/// Both belong to one implementation, for `K` parameters: a spec takes its parameters and
/// its factory from the same one ([`ObjectSpec::new`], [`ObjectSpec::loaded`]), so that a box
/// is created only from
/// values checked against its own parameters, and receives exactly as many: a box taking
/// its values apart names each, with no value to invent for a missing one:
///
/// ```
/// use audio_core::{
///     Binary64, Block, BoxMode, Create, Driven, Driving, Object, ParamSpec, Sample, SampleRate,
///     Values,
/// };
///
/// #[derive(Debug)]
/// struct Gain(Binary64);
///
/// impl<S: Sample, const N: usize> Object<S, N> for Gain {
///     fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
/// }
///
/// impl<S: Sample, const N: usize> Driven<S, N, 1> for Gain {
///     fn set(&mut self, values: Values<1>) {
///         let [gain] = values.get();
///         self.0 = gain;
///     }
///
///     fn process_driven(
///         &mut self,
///         _inputs: &[Block<S, N>],
///         _outputs: &mut [Block<S, N>],
///         driving: Driving<'_, N, 1>,
///     ) {
///     let [_gains] = driving.blocks();
///     }
/// }
///
/// impl Create<1> for Gain {
///     const BOX_MODE: BoxMode = BoxMode::LiveCapable;
///     const PARAMS: &'static [ParamSpec; 1] =
///         &[audio_core::param!("gain", "how loud", 0.5, 0.0, 1.0)];
///
///     fn create<S: Sample, const N: usize>(
///         _rate: SampleRate,
///         values: Values<1>,
///     ) -> impl Driven<S, N, 1> + 'static {
///         let [gain] = values.get();
///         Self(gain)
///     }
/// }
/// ```
///
/// The same box taking a second value it has no parameter for does not compile, nor one
/// taking none, nor one describing two parameters and taking one:
///
/// ```compile_fail,E0527
/// # use audio_core::{
/// #     Binary64, Block, BoxMode, Create, Driven, Driving, Object, ParamSpec, Sample, SampleRate,
/// #     Values,
/// # };
/// # #[derive(Debug)]
/// # struct Gain(Binary64);
/// # impl<S: Sample, const N: usize> Object<S, N> for Gain {
/// #     fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
/// # }
/// # impl<S: Sample, const N: usize> Driven<S, N, 1> for Gain {
/// #     fn set(&mut self, values: Values<1>) {
/// #         let [gain] = values.get();
/// #         self.0 = gain;
/// #     }
/// #     fn process_driven(
/// #         &mut self,
/// #         _inputs: &[Block<S, N>],
/// #         _outputs: &mut [Block<S, N>],
/// #         driving: Driving<'_, N, 1>,
/// #     ) {
/// #     let [_gains] = driving.blocks();
/// #     }
/// # }
/// impl Create<1> for Gain {
///     const BOX_MODE: BoxMode = BoxMode::LiveCapable;
///     const PARAMS: &'static [ParamSpec; 1] =
///         &[audio_core::param!("gain", "how loud", 0.5, 0.0, 1.0)];
///
///     fn create<S: Sample, const N: usize>(
///         _rate: SampleRate,
///         values: Values<1>,
///     ) -> impl Driven<S, N, 1> + 'static {
///         let [gain, _pan] = values.get();
///         Self(gain)
///     }
/// }
/// ```
///
/// ```compile_fail,E0053
/// # use audio_core::{
/// #     Binary64, Block, BoxMode, Create, Driven, Driving, Object, ParamSpec, Sample, SampleRate,
/// #     Values,
/// # };
/// # #[derive(Debug)]
/// # struct Gain(Binary64);
/// # impl<S: Sample, const N: usize> Object<S, N> for Gain {
/// #     fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
/// # }
/// # impl<S: Sample, const N: usize> Driven<S, N, 1> for Gain {
/// #     fn set(&mut self, values: Values<1>) {
/// #         let [gain] = values.get();
/// #         self.0 = gain;
/// #     }
/// #     fn process_driven(
/// #         &mut self,
/// #         _inputs: &[Block<S, N>],
/// #         _outputs: &mut [Block<S, N>],
/// #         driving: Driving<'_, N, 1>,
/// #     ) {
/// #     let [_gains] = driving.blocks();
/// #     }
/// # }
/// impl Create<1> for Gain {
///     const BOX_MODE: BoxMode = BoxMode::LiveCapable;
///     const PARAMS: &'static [ParamSpec; 1] =
///         &[audio_core::param!("gain", "how loud", 0.5, 0.0, 1.0)];
///
///     fn create<S: Sample, const N: usize>(
///         _rate: SampleRate,
///         _: Values<0>,
///     ) -> impl Driven<S, N, 1> + 'static {
///         Self(Binary64::new(0.5))
///     }
/// }
/// ```
///
/// ```compile_fail,E0308
/// # use audio_core::{
/// #     Binary64, Block, BoxMode, Create, Driven, Driving, Object, ParamSpec, Sample, SampleRate,
/// #     Values,
/// # };
/// # #[derive(Debug)]
/// # struct Gain(Binary64);
/// # impl<S: Sample, const N: usize> Object<S, N> for Gain {
/// #     fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
/// # }
/// # impl<S: Sample, const N: usize> Driven<S, N, 1> for Gain {
/// #     fn set(&mut self, values: Values<1>) {
/// #         let [gain] = values.get();
/// #         self.0 = gain;
/// #     }
/// #     fn process_driven(
/// #         &mut self,
/// #         _inputs: &[Block<S, N>],
/// #         _outputs: &mut [Block<S, N>],
/// #         driving: Driving<'_, N, 1>,
/// #     ) {
/// #     let [_gains] = driving.blocks();
/// #     }
/// # }
/// impl Create<1> for Gain {
///     const BOX_MODE: BoxMode = BoxMode::LiveCapable;
///     const PARAMS: &'static [ParamSpec; 1] = &[
///         audio_core::param!("gain", "how loud", 0.5, 0.0, 1.0),
///         audio_core::param!("pan", "where", 0.0, -1.0, 1.0),
///     ];
///
///     fn create<S: Sample, const N: usize>(
///         _rate: SampleRate,
///         values: Values<1>,
///     ) -> impl Driven<S, N, 1> + 'static {
///         let [gain] = values.get();
///         Self(gain)
///     }
/// }
/// ```
///
/// A box with a parameter and no body for the blocks where it is driven ([`Driven`]) does
/// not compile either:
///
/// ```compile_fail,E0277
/// use audio_core::{
///     Binary64, Block, BoxMode, Create, Driven, Driving, Object, ParamSpec, Sample, SampleRate,
///     Values,
/// };
///
/// #[derive(Debug)]
/// struct Gain(Binary64);
///
/// impl<S: Sample, const N: usize> Object<S, N> for Gain {
///     fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
/// }
///
/// impl Create<1> for Gain {
///     const BOX_MODE: BoxMode = BoxMode::LiveCapable;
///     const PARAMS: &'static [ParamSpec; 1] =
///         &[audio_core::param!("gain", "how loud", 0.5, 0.0, 1.0)];
///
///     fn create<S: Sample, const N: usize>(
///         _rate: SampleRate,
///         values: Values<1>,
///     ) -> impl Driven<S, N, 1> + 'static {
///         let [gain] = values.get();
///         Self(gain)
///     }
/// }
/// ```
pub trait Create<const K: usize> {
    /// The parameters of the box type, in order: those of every spec built from this
    /// implementation, against which every value [`Create::create`] receives was checked.
    const PARAMS: &'static [ParamSpec; K];

    /// The execution modes the box type may run in (`spec/engine-design.md`, decision 20):
    /// every box type states it, with no default.
    const BOX_MODE: crate::BoxMode;

    /// The most events an instance sends, across its event outlets, for each event it
    /// receives (`spec/engine-design.md`, decision 25), which bounds an event cascade's work
    /// and the queues a plan preallocates for it: none by default, a box type that sends
    /// none declaring nothing.
    const EVENTS_PER_EVENT: u16 = 0;

    /// The most events an instance sends of its own at one frame, across its event outlets,
    /// beside those it sends for events it receives (decision 25; a delay of events declares
    /// the events it holds, so that a feedback loop through it has a finite bound, decision
    /// 4): none by default.
    const EVENTS_PER_FRAME: u16 = 0;

    /// Creates an instance computing in `S` in blocks of `N` frames, from a sample rate and
    /// its parameter values.
    ///
    /// The values come as [`Values`], which only audio-core builds: one per parameter of
    /// [`Create::PARAMS`], in order, each within its range, in binary64, none below 2^-126 in
    /// magnitude but zero. The engine calls it only through the box type's [`Factory`], from
    /// values checked against a spec of this type ([`Dispatch::create`]), whose parameters are
    /// this type's by construction ([`ObjectSpec::new`], [`ObjectSpec::loaded`]).
    fn create<S: Sample, const N: usize>(
        rate: SampleRate,
        params: Values<K>,
    ) -> impl Driven<S, N, K> + 'static;
}

/// The instance of the box type `T` from as many values as it has parameters, the one
/// constructor a [`Factory`] holds of it per precision and engine block, tied to the box
/// type `values` were checked against ([`Typed`]); none from another number of values,
/// which no [`ParamValues`] of that box type holds.
fn created<T: Create<K>, const K: usize, S: Sample, const N: usize>(
    rate: SampleRate,
    values: &ParamValues,
) -> Option<Box<dyn BoxInstance<S, N>>> {
    let params = values.params().array::<K>()?;
    Some(Box::new(Typed::<_, K>::new(
        &values.spec,
        T::create::<S, N>(rate, params),
    )))
}

/// Creates the instances of a box type, in either precision: built only from one generic
/// [`Create::create`], so that a box type cannot behave differently by precision but
/// through the [`Sample`] it is given.
///
/// How it picks the constructor of a precision is the engine's own: [`Dispatch::create`],
/// from values that carry their box type, is the one way to create an instance, and
/// neither the factory's own creation, which takes values without their box type, nor the
/// per-precision constructor, nor its type, is public:
///
/// ```compile_fail,E0624
/// use audio_core::{Binary64, Factory, BoxInstance, ParamValues, SampleRate};
///
/// fn create(
///     factory: &Factory,
///     rate: SampleRate,
///     values: &ParamValues,
/// ) -> Option<Box<dyn BoxInstance<Binary64>>> {
///     factory.create(rate, values)
/// }
/// ```
///
/// ```compile_fail,E0599
/// use audio_core::{Binary64, Factory, Sample};
///
/// fn pick(factory: &Factory) {
///     let _constructor = Binary64::constructor(factory);
/// }
/// ```
///
/// ```compile_fail,E0432
/// use audio_core::Constructor;
/// ```
///
/// Nor is its constructor, so a factory exists only inside the spec of its box type, with
/// that type's parameters ([`ObjectSpec::new`], [`ObjectSpec::loaded`]), and is neither
/// cloned nor copied out of it:
///
/// ```compile_fail,E0624
/// use audio_core::{
///     Binary64, Block, Create, Driven, Factory, Object, ParamSpec, Sample, SampleRate, Values,
/// };
///
/// #[derive(Debug)]
/// struct Silent;
///
/// impl<S: Sample, const N: usize> Object<S, N> for Silent {
///     fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
/// }
///
/// impl Create<0> for Silent {
///     const BOX_MODE: audio_core::BoxMode = audio_core::BoxMode::LiveCapable;
///     const PARAMS: &'static [ParamSpec; 0] = &[];
///
///     fn create<S: Sample, const N: usize>(
///         _rate: SampleRate,
///         _: Values<0>,
///     ) -> impl Driven<S, N, 0> + 'static {
///         Self
///     }
/// }
///
/// fn factory() -> Factory {
///     Factory::new::<Silent, 0>()
/// }
/// ```
///
/// (The same box type builds its spec, the control: [`ObjectSpec`]'s examples.)
#[derive(Debug)]
pub struct Factory {
    /// Creates an instance, for each precision and each engine block of
    /// [`crate::ENGINE_BLOCKS`].
    pub(crate) constructors: Constructors,
}

/// One constructor per precision and engine block of [`crate::ENGINE_BLOCKS`], each the
/// box type's one generic [`Create::create`], through [`created`] (`binary64_64`: binary64,
/// blocks of 64).
macro_rules! constructors {
    ($($binary64:ident, $binary32:ident, $frames:literal;)*) => {
        /// The constructors of a [`Factory`]: one per precision and engine block offered.
        #[derive(Debug)]
        pub(crate) struct Constructors {
            $(
                #[doc = concat!("Binary64 instances in blocks of ", $frames, " frames, if built.")]
                pub(crate) $binary64: Option<Constructor<Binary64, $frames>>,
                #[doc = concat!("Binary32 instances in blocks of ", $frames, " frames, if built.")]
                pub(crate) $binary32: Option<Constructor<Binary32, $frames>>,
            )*
        }

        impl Constructors {
            /// Those of the box type `T`, for the engine blocks this build holds
            /// ([`crate::NAMED_ENGINE_BLOCK`]): none of another size is compiled.
            const fn of<T: Create<K>, const K: usize>() -> Self {
                Self {
                    $(
                        $binary64: crate::block::held::<Constructor<Binary64, $frames>>(
                            crate::block::holds(crate::NAMED_ENGINE_BLOCK, $frames),
                            created::<T, K, Binary64, $frames>,
                        ),
                        $binary32: crate::block::held::<Constructor<Binary32, $frames>>(
                            crate::block::holds(crate::NAMED_ENGINE_BLOCK, $frames),
                            created::<T, K, Binary32, $frames>,
                        ),
                    )*
                }
            }

            /// The constructor computing in `S` in blocks of `N` frames, if this build holds
            /// it: found by its type among them all, so that any sample type and engine block
            /// may ask, an engine block of none of them finding none. A plan's build asks it
            /// once per box created through its virtual table, never its processing
            /// (`spec/engine-design.md`, decision 33).
            fn find<S: Sample, const N: usize>(&self) -> Option<Constructor<S, N>> {
                let all: &[&dyn Any] = &[$(&self.$binary64, &self.$binary32),*];
                all.iter()
                    .find_map(|held| held.downcast_ref::<Option<Constructor<S, N>>>())
                    .copied()
                    .flatten()
            }
        }

        /// The engine blocks a build of the patcher offers (`spec/engine-design.md`,
        /// decision 2), in frames, ascending: those the constructors of every factory cover,
        /// written once, where they are made.
        ///
        /// The web engine ships one module per size, the desktop patcher holds them all. An
        /// exported native target compiles the size it is exported with, any from 1 to
        /// [`crate::MAX_ENGINE_BLOCK`]: the engine's own box types (`audio_boxes::BuiltIn`)
        /// run at any of them, while a box type created through its virtual table exists
        /// only at the sizes of this list the build holds ([`crate::NAMED_ENGINE_BLOCK`]),
        /// and is refused at any other ([`crate::CoreError::Unbuilt`]).
        pub const ENGINE_BLOCKS: [usize; [$({
            let frames: usize = $frames;
            frames
        }),*]
            .len()] = [$({
            let frames: usize = $frames;
            frames
        }),*];
    };
}

constructors! {
    binary64_16, binary32_16, 16;
    binary64_32, binary32_32, 32;
    binary64_64, binary32_64, 64;
    binary64_128, binary32_128, 128;
    binary64_256, binary32_256, 256;
    binary64_512, binary32_512, 512;
    binary64_1024, binary32_1024, 1024;
}

impl Factory {
    /// The factory of the box type `T`: crate-private, so that it is built only by the spec
    /// of `T` ([`ObjectSpec::new`], [`ObjectSpec::loaded`]), with `T`'s parameters.
    #[must_use]
    pub(crate) const fn new<T: Create<K>, const K: usize>() -> Self {
        Self::made::<T, K>()
    }

    /// [`Factory::new`]'s body, a function of its own so that mutation testing reaches it:
    /// cargo-mutants never mutates a function named `new`.
    const fn made<T: Create<K>, const K: usize>() -> Self {
        Self {
            constructors: Constructors::of::<T, K>(),
        }
    }

    /// Creates an instance computing in `S` in blocks of `N` frames, at `rate`, with
    /// `values` as [`Create::create`] receives them, tied to their box type ([`Typed`]);
    /// none when this build does not hold that engine block ([`crate::NAMED_ENGINE_BLOCK`]),
    /// or when `values` are not as many as its box type's parameters, which the values of its
    /// own box type always are, by construction ([`ParamValues`]). Crate-private, since
    /// `values` may be of another box type than this factory's; [`Dispatch::create`] takes
    /// the factory of the box type the values carry, so the engine never meets the second
    /// cause.
    #[must_use]
    pub(crate) fn create<S: Sample, const N: usize>(
        &self,
        rate: SampleRate,
        values: &ParamValues,
    ) -> Option<Box<dyn BoxInstance<S, N>>> {
        self.constructors
            .find::<S, N>()
            .and_then(|constructor| constructor(rate, values))
    }
}

/// The version of the engine's render rules (`spec/engine-design.md`, decision 29).
///
/// The render rules are the bits of a render that no box type owns (the plan's sums and
/// their order, when events take effect, flush points, the output stage, delivery). Any
/// change of them that can change a bit of a render takes a new one; version 1 is the
/// rules of the reduction order (decision 28), version 2 adds delivery as a flush point
/// (decision 11), version 3 the output stage (decision 12: a non-finite sample replaced by
/// zero, and the true-peak limiter of a protected stage). The conformance references
/// record it, and bless refuses a changed reference under the same one.
pub const RENDER_RULES_VERSION: u32 = 3;

/// The version of a box type's algorithm (`spec/engine-design.md`, decision 29).
///
/// Any change of a box type that can change a bit of its output takes a new one, and the
/// conformance references record the version of every box type they were blessed with,
/// with its fingerprint: `audio-cli check` refuses a new version without new references,
/// and bits changed at a recorded version where its fingerprint or a reference sees them;
/// `audio-cli bless` refuses to record either.
///
/// Versions count from 1 ([`AlgorithmVersion::FIRST`]); a box type declares its version in
/// its [`ObjectSpec`], so a box type without one does not compile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AlgorithmVersion(NonZeroU32);

impl AlgorithmVersion {
    /// Version 1, the first algorithm of a box type.
    pub const FIRST: Self = Self(NonZeroU32::MIN);

    /// The version after this one, the only way to write a version above the first: a box
    /// type whose bits change declares `AlgorithmVersion::FIRST.next()`, in a `const`. The
    /// largest version stays the largest, never wrapping to an earlier one.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    /// Its number, from 1.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0.get()
    }

    /// The version numbered `number`, if it is one: none for 0, versions counting from 1.
    pub(crate) const fn of(number: u32) -> Option<Self> {
        match NonZeroU32::new(number) {
            Some(version) => Some(Self(version)),
            None => None,
        }
    }
}

impl fmt::Display for AlgorithmVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Description of a box type: everything the editor, the AI assistant, the documentation and
/// the plan builder need to know about it.
///
/// Its texts and lists are borrowed for a built-in box type, a `const` ([`ObjectSpec::new`]),
/// and owned for one loaded at run time ([`ObjectSpec::loaded`]).
///
/// Built only by [`ObjectSpec::new`] and [`ObjectSpec::loaded`], from the type implementing
/// [`Create`], which gives
/// both its parameters and its factory: no spec pairs a factory with parameters other
/// than its own type's, so a box is created only from values checked against its own
/// parameters. A spec is neither cloned nor copied: it is held shared ([`Spec`]). A box type
/// whose creation and parameters are written once:
///
/// ```
/// use audio_core::{
///     AlgorithmVersion, Binary64, Block, Create, Driven, Object, ObjectSpec, ParamSpec, Sample,
///     SampleRate, Values,
/// };
///
/// #[derive(Debug)]
/// struct Silent;
///
/// impl<S: Sample, const N: usize> Object<S, N> for Silent {
///     fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
/// }
///
/// impl Create<0> for Silent {
///     const BOX_MODE: audio_core::BoxMode = audio_core::BoxMode::LiveCapable;
///     const PARAMS: &'static [ParamSpec; 0] = &[];
///
///     fn create<S: Sample, const N: usize>(
///         _rate: SampleRate,
///         _: Values<0>,
///     ) -> impl Driven<S, N, 0> + 'static {
///         Self
///     }
/// }
///
/// fn copy() -> ObjectSpec {
///     ObjectSpec::new::<Silent, 0>("copy~", "silence", &[], &[], &[], AlgorithmVersion::FIRST)
/// }
/// ```
///
/// Its fields are private, so another box type's parameters cannot be paired with its
/// factory: outside audio-core none is read, nor set:
///
/// ```compile_fail,E0616
/// fn params(spec: &audio_core::ObjectSpec) -> &'static [audio_core::ParamSpec] {
///     spec.params
/// }
/// ```
///
/// A box type is the [`Spec`] its values and instances share ([`Typed`]): one `Arc` of its
/// spec, cloned to each of them, the spec released with the last. Two `Arc`s of equal content
/// are two box types, so an engine makes each box type's `Arc` once and keeps it:
///
/// ```
/// use audio_core::{AlgorithmVersion, ObjectSpec, ParamValues, Spec};
/// # use audio_core::{Block, BoxMode, Create, Driven, Object, ParamSpec, Sample, SampleRate, Values};
/// # #[derive(Debug)]
/// # struct Silent;
/// # impl<S: Sample, const N: usize> Object<S, N> for Silent {
/// #     fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
/// # }
/// # impl Create<0> for Silent {
/// #     const BOX_MODE: BoxMode = BoxMode::LiveCapable;
/// #     const PARAMS: &'static [ParamSpec; 0] = &[];
/// #     fn create<S: Sample, const N: usize>(_: SampleRate, _: Values<0>) -> impl Driven<S, N, 0> {
/// #         Self
/// #     }
/// # }
///
/// const SILENT: ObjectSpec =
///     ObjectSpec::new::<Silent, 0>("silent~", "silence", &[], &[], &[], AlgorithmVersion::FIRST);
///
/// let kept = Spec::new(SILENT);
/// let twin = Spec::new(SILENT);
/// assert!(Spec::ptr_eq(ParamValues::defaults(&kept).spec(), &kept), "the values' box type");
/// assert!(!Spec::ptr_eq(&kept, &twin), "another box type, of equal content");
/// ```
#[derive(Debug)]
pub struct ObjectSpec {
    /// Name used in patches, for example `osc~`: borrowed for a built-in box type, owned for
    /// one loaded at run time, as every text and list below.
    name: Cow<'static, str>,
    /// What the box does.
    description: Cow<'static, str>,
    /// Inlets, in order.
    inlets: Cow<'static, [PortSpec]>,
    /// Outlets, in order.
    outlets: Cow<'static, [PortSpec]>,
    /// Parameters, in order: those of the type its factory creates ([`Create::PARAMS`]),
    /// whose texts are its own, `'static`, whichever constructor built the spec.
    params: &'static [ParamSpec],
    /// The execution modes the box type may run in ([`Create::BOX_MODE`]).
    mode: crate::BoxMode,
    /// The most events an instance sends for each one it receives
    /// ([`Create::EVENTS_PER_EVENT`]).
    events_per_event: u16,
    /// The most events an instance sends of its own at one frame
    /// ([`Create::EVENTS_PER_FRAME`]).
    events_per_frame: u16,
    /// Capabilities the box needs from the host platform.
    capabilities: Cow<'static, [Capability]>,
    /// Creates its instances, in either precision.
    create: Factory,
    /// The version of its algorithm (decision 29): a new one for any change that can
    /// change a bit of its output.
    algorithm_version: AlgorithmVersion,
}

/// A box type's spec as the engine holds it: shared, released with its last user.
///
/// The `Arc` is the box type ([`ObjectSpec`]): values and instances carry a clone of the one
/// they were made with, and are told apart by it ([`Typed`]).
pub type Spec = Arc<ObjectSpec>;

impl ObjectSpec {
    /// The box type `name`, described by `description`, with the ports `inlets` and
    /// `outlets`, the `capabilities` it needs and the version of its algorithm
    /// `algorithm_version`, whose parameters and instances are those of `T`
    /// ([`Create::PARAMS`], [`Create::create`]).
    ///
    /// A `const fn`, so that a box type's spec is a `const`, checked when it is compiled, and
    /// made a [`Spec`] where an engine registers it. Its description, by the rules of a
    /// module's (`spec/box-contract.md`, section 4: texts that show, names that are unique and
    /// hold no character a message escapes), is checked by the box laws
    /// (`audio_testkit::check_description`): this constructor checks nothing more than its
    /// types do, so that no spec it builds is refused, at compile time or at run time.
    #[must_use]
    pub const fn new<T: Create<K>, const K: usize>(
        name: &'static str,
        description: &'static str,
        inlets: &'static [PortSpec],
        outlets: &'static [PortSpec],
        capabilities: &'static [Capability],
        algorithm_version: AlgorithmVersion,
    ) -> Self {
        Self::made::<T, K>(
            name,
            description,
            inlets,
            outlets,
            capabilities,
            algorithm_version,
        )
    }

    /// [`ObjectSpec::new`]'s body, a function of its own so that mutation testing reaches it:
    /// cargo-mutants never mutates a function named `new`.
    const fn made<T: Create<K>, const K: usize>(
        name: &'static str,
        description: &'static str,
        inlets: &'static [PortSpec],
        outlets: &'static [PortSpec],
        capabilities: &'static [Capability],
        algorithm_version: AlgorithmVersion,
    ) -> Self {
        Self {
            name: Cow::Borrowed(name),
            description: Cow::Borrowed(description),
            inlets: Cow::Borrowed(inlets),
            outlets: Cow::Borrowed(outlets),
            params: T::PARAMS,
            mode: T::BOX_MODE,
            events_per_event: T::EVENTS_PER_EVENT,
            events_per_frame: T::EVENTS_PER_FRAME,
            capabilities: Cow::Borrowed(capabilities),
            create: Factory::new::<T, K>(),
            algorithm_version,
        }
    }

    /// The box type `name` as [`ObjectSpec::new`] builds it, from the same pieces owned,
    /// made at run time: the spec of a box type whose description is read then, its texts
    /// and lists held by the spec and released with it (the last user of its [`Spec`]), its
    /// parameters and instances those of `T` ([`Create::PARAMS`], [`Create::create`]).
    ///
    /// It checks what [`ObjectSpec::new`] checks, nothing more than its types do, so that it
    /// returns its spec as `new` does, refusing none: its description is checked by the box
    /// laws as a built-in box type's is (`audio_testkit::check_description`), and a store of
    /// an engine refuses a name another of its box types has ([`crate::Store::load`]).
    #[must_use]
    pub const fn loaded<T: Create<K>, const K: usize>(
        name: String,
        description: String,
        inlets: Vec<PortSpec>,
        outlets: Vec<PortSpec>,
        capabilities: Vec<Capability>,
        algorithm_version: AlgorithmVersion,
    ) -> Self {
        Self {
            name: Cow::Owned(name),
            description: Cow::Owned(description),
            inlets: Cow::Owned(inlets),
            outlets: Cow::Owned(outlets),
            params: T::PARAMS,
            mode: T::BOX_MODE,
            events_per_event: T::EVENTS_PER_EVENT,
            events_per_frame: T::EVENTS_PER_FRAME,
            capabilities: Cow::Owned(capabilities),
            create: Factory::new::<T, K>(),
            algorithm_version,
        }
    }

    /// Name used in patches, for example `osc~`.
    #[must_use]
    pub const fn name(&self) -> &str {
        text(&self.name)
    }

    /// The execution modes the box type may run in, as it declares them ([`Create::BOX_MODE`]).
    #[must_use]
    pub const fn mode(&self) -> crate::BoxMode {
        self.mode
    }

    /// The most events an instance sends, across its event outlets, for each event it
    /// receives, as its type declares it ([`Create::EVENTS_PER_EVENT`]).
    #[must_use]
    pub const fn events_per_event(&self) -> u16 {
        self.events_per_event
    }

    /// The most events an instance sends of its own at one frame, as its type declares it
    /// ([`Create::EVENTS_PER_FRAME`]).
    #[must_use]
    pub const fn events_per_frame(&self) -> u16 {
        self.events_per_frame
    }

    /// What the box does.
    #[must_use]
    pub const fn description(&self) -> &str {
        text(&self.description)
    }

    /// Inlets, in order.
    #[must_use]
    pub const fn inlets(&self) -> &[PortSpec] {
        list(&self.inlets)
    }

    /// Outlets, in order.
    #[must_use]
    pub const fn outlets(&self) -> &[PortSpec] {
        list(&self.outlets)
    }

    /// How many of its inlets carry a signal: the blocks its bodies are given, one per signal
    /// inlet in inlet order, an event inlet having none (`spec/engine-design.md`, decision 25).
    #[must_use]
    pub fn signal_inlets(&self) -> usize {
        signals_before(self.inlets(), usize::MAX)
    }

    /// How many of its outlets carry a signal: the blocks its bodies write, one per signal
    /// outlet in outlet order, an event outlet having none (decision 25).
    #[must_use]
    pub fn signal_outlets(&self) -> usize {
        signals_before(self.outlets(), usize::MAX)
    }

    /// Parameters, in order: those of the type that creates its instances.
    #[must_use]
    pub const fn params(&self) -> &[ParamSpec] {
        self.params
    }

    /// Capabilities the box needs from the host platform.
    #[must_use]
    pub const fn capabilities(&self) -> &[Capability] {
        list(&self.capabilities)
    }

    /// The version of its algorithm (decision 29): a new one for any change that can
    /// change a bit of its output.
    #[must_use]
    pub const fn algorithm_version(&self) -> AlgorithmVersion {
        self.algorithm_version
    }
}

/// A box instance, processing audio one block of `N` frames at a time (the engine block,
/// [`BLOCK_SIZE`] by default), in the samples `S` of its render.
///
/// A box type of the library is written as its parts ([`crate::Split`]), which
/// [`crate::Parts`] turns into this trait's box; the examples here implement it directly,
/// as a test's fake box does.
pub trait Object<S: Sample, const N: usize = BLOCK_SIZE>: Send + fmt::Debug {
    /// Processes one block.
    ///
    /// `inputs` holds one block per signal inlet and `outputs` one block per signal outlet,
    /// in the order declared by the box's [`ObjectSpec`]: an event port has no block
    /// ([`ObjectSpec::signal_inlets`]). Must not allocate or free memory, lock or block.
    ///
    /// A box writes every sample of every outlet at every block: what `outputs` holds on
    /// entry is unspecified (`spec/engine-design.md`, decision 25), so that no box's bits
    /// depend on how the engine keeps its buffers; a box that needs its last output keeps it
    /// as its own state. The box laws give the outputs two different values on entry and
    /// require the same bits, and a NaN on entry through a long run of silence, which an
    /// output left unwritten keeps (`audio_testkit::check_laws`).
    fn process(&mut self, inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]);

    /// Processes one block as [`Object::process`] does, given the events `received` in the
    /// block, in delivery order, and sending its own through `outbox`, which checks each
    /// (`spec/engine-design.md`, decision 25, "Events in a box's bodies").
    ///
    /// By default, the events are ignored and the block is [`Object::process`]'s: a box with
    /// event ports writes this body, and [`Driven::process_driven_events`], which must agree
    /// with it.
    fn process_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[crate::Arrival],
        outbox: &mut crate::Outbox<'_, N>,
    ) {
        let _: (&[crate::Arrival], &mut crate::Outbox<'_, N>) = (received, outbox);
        self.process(inputs, outputs);
    }
}

/// A boxed instance processes as the instance it holds, its events included.
impl<S: Sample, const N: usize, T: Object<S, N> + ?Sized> Object<S, N> for Box<T> {
    fn process(&mut self, inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        (**self).process(inputs, outputs);
    }

    fn process_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[crate::Arrival],
        outbox: &mut crate::Outbox<'_, N>,
    ) {
        (**self).process_events(inputs, outputs, received, outbox);
    }
}

/// What a box with `K` parameters writes beside [`Object::process`]: its second body, for the
/// blocks where a parameter changes, and a way to take new values between two blocks.
///
/// [`Object::process`] renders the blocks where every parameter keeps one value; a block where
/// one changes is rendered by [`Driven::process_driven`], which is given every parameter as a
/// block of values, one per frame. The two must agree: a render does not
/// depend on which body rendered a block (`audio_testkit::check_driven_laws`, over every box
/// type of a registry). [`Create::create`] returns an instance of it, so a box with
/// parameters and no second body does not compile; a box without parameters writes nothing,
/// being driven by none.
///
/// The arithmetic of a frame is best written once, as a private function both bodies call,
/// so that they cannot differ in it.
///
/// A box type of the library writes its driven body as its parts' ([`crate::SplitDriven`]),
/// which [`crate::Parts`] turns into this trait's; implemented directly, it is a test's fake box.
pub trait Driven<S: Sample, const N: usize, const K: usize>: Object<S, N> {
    /// Gives the parameters the values `params`, from the next frame on, the state of the box
    /// being otherwise what it was: a box derives from them what it needs, as at its creation.
    /// Called between two blocks; must not allocate or free memory, lock or block.
    ///
    /// After a driven block whose last values stay, it is called before the next
    /// [`Object::process`], so a box need not remember the values it was driven by: by the
    /// driven laws (`audio_testkit::check_driven_laws`), and by a plan
    /// ([`crate::Plan::process_changes`]).
    fn set(&mut self, params: Values<K>);

    /// Processes one block as [`Object::process`] does, frame `f` of it with the values
    /// `params.blocks()[..][f]`, as if [`Driven::set`] had given them before that frame: under
    /// the same rules (every sample of every outlet written, no heap, no lock).
    ///
    /// Each value is within its parameter's range, finite, none below 2^-126 in magnitude
    /// but zero: an instance takes them as [`Driving`], which only audio-core builds, from a
    /// [`DrivenValues`] that checks them ([`BoxInstance::run_driven`]; a plan calls it for a
    /// block where a value changes, [`crate::Plan::process_changes`]).
    fn process_driven(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        params: Driving<'_, N, K>,
    );

    /// Processes one block as [`Driven::process_driven`] does, given its events as
    /// [`Object::process_events`] is: by default, the events are ignored and the block is
    /// [`Driven::process_driven`]'s.
    fn process_driven_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        params: Driving<'_, N, K>,
        received: &[crate::Arrival],
        outbox: &mut crate::Outbox<'_, N>,
    ) {
        let _: (&[crate::Arrival], &mut crate::Outbox<'_, N>) = (received, outbox);
        self.process_driven(inputs, outputs, params);
    }
}

/// A box without parameters has none to be driven by: it renders every block by
/// [`Object::process`], and has nothing to write.
impl<S: Sample, const N: usize, T: Object<S, N>> Driven<S, N, 0> for T {
    fn set(&mut self, _: Values<0>) {}

    fn process_driven(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        _: Driving<'_, N, 0>,
    ) {
        self.process(inputs, outputs);
    }

    fn process_driven_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        _: Driving<'_, N, 0>,
        received: &[crate::Arrival],
        outbox: &mut crate::Outbox<'_, N>,
    ) {
        self.process_events(inputs, outputs, received, outbox);
    }
}

/// A box instance as the engine holds it, its box type's number of parameters forgotten.
///
/// The parameters come as the values a plan checked, which carry their box type, and an
/// instance takes only those of its own. A plan hands each instance only values of its own box
/// type, as many as its parameters; an instance that refuses them breaks its contract, and the
/// plan reports nothing of it, as it reports nothing of the arrivals an instance ignores.
pub trait BoxInstance<S: Sample, const N: usize = BLOCK_SIZE>: Object<S, N> {
    /// Gives the parameters the values `values` ([`Driven::set`]); false, with nothing done,
    /// when they were checked against another box type than the instance's, whose ranges
    /// may refuse them ([`ParamValues::spec`]), or when they are not as many as the
    /// instance's parameters (a [`Typed`] whose `K` is not its box type's, which no factory
    /// builds).
    #[must_use]
    fn receive(&mut self, values: &ParamValues) -> bool;

    /// Processes one block where a parameter changes ([`Driven::process_driven`]); false,
    /// with nothing written, when `values` were checked against another box type than the
    /// instance's ([`DrivenValues::spec`]), or when its blocks are not as many as the
    /// instance's parameters (a [`Typed`] whose `K` is not its box type's, which no factory
    /// builds).
    #[must_use]
    fn run_driven(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &DrivenValues<N>,
    ) -> bool;

    /// Processes one block where a parameter changes, given its events
    /// ([`Driven::process_driven_events`]); false, with nothing written, as
    /// [`BoxInstance::run_driven`].
    ///
    /// By default, the events are ignored and the block is [`BoxInstance::run_driven`]'s, as
    /// a box's own bodies do by default, so that no instance type written before events
    /// breaks; [`Typed`] gives them to its box.
    #[must_use]
    fn run_driven_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &DrivenValues<N>,
        received: &[crate::Arrival],
        outbox: &mut crate::Outbox<'_, N>,
    ) -> bool {
        let _: (&[crate::Arrival], &mut crate::Outbox<'_, N>) = (received, outbox);
        self.run_driven(inputs, outputs, values)
    }
}

/// How many of `ports` before the port `index` carry a signal: the place of that port's block
/// among the blocks a body is given or writes, when it carries a signal (decision 25).
pub(crate) fn signals_before(ports: &[PortSpec], index: usize) -> usize {
    ports
        .iter()
        .take(index)
        .filter(|port| port.kind == PortKind::Signal)
        .count()
}

/// An instance of `K` parameters of the type `I`, tied to its box type ([`BoxInstance`]).
///
/// It hands the box only values checked against that box type, and answers `false` to any
/// other, at each call.
///
/// The box type is told by the `Arc` of its spec ([`Spec`]), as a plan holds it: values carry
/// a clone of the one they were checked against, so the values a plan checked against the
/// spec it created a box from are taken, and those of another `Arc`, of equal content or not,
/// are refused, as many as they may be. One pointer compared per call, once per block at most,
/// which left every box's count the same (`spec/benchmarks.md`, "Measured design choices",
/// "A box's values tied to its box type").
#[derive(Debug)]
pub struct Typed<I, const K: usize> {
    /// The box type of the instance.
    box_type: BoxType,
    /// The instance.
    instance: I,
}

impl<I, const K: usize> Typed<I, K> {
    /// `instance`, an instance of the box type `spec` created from values checked against
    /// it, as the engine holds it.
    ///
    /// The instance must be one `spec`'s factory creates ([`Dispatch::create`]), from values
    /// checked against `spec`: nothing ties the two types here, and an instance of another box
    /// type would be given `spec`'s values. It is the precondition of the engine's one path, a
    /// factory ([`Factory`]) and the built-in box types (`audio_boxes::BuiltIn`, each held by
    /// its test that a registry's box type is created and called directly), and of any other
    /// caller, which its review holds.
    ///
    /// `K` is that box type's number of parameters, as [`Create`] gives it. Every box has a
    /// body for none ([`Driven`]), so a `K` of 0 compiles for a box with parameters, an
    /// instance that takes no values of its own box type: the driven laws refuse it.
    #[must_use]
    pub fn new(spec: &Spec, instance: I) -> Self {
        Self::made(spec, instance)
    }

    /// [`Typed::new`]'s body, a function of its own so that mutation testing reaches it:
    /// cargo-mutants never mutates a function named `new`.
    fn made(spec: &Spec, instance: I) -> Self {
        Self {
            box_type: BoxType(Arc::clone(spec)),
            instance,
        }
    }

    /// Whether `spec` is the instance's box type.
    #[inline]
    fn takes(&self, spec: &Spec) -> bool {
        Arc::ptr_eq(spec, &self.box_type.0)
    }
}

/// A box type, shown by its name: its spec's other fields, which a derived form would show,
/// would put the formatting of every one of them in a module that shows none
/// (`spec/benchmarks.md`, "Measured design choices", "A box's values tied to its box
/// type", where its bytes are dated).
struct BoxType(Spec);

impl fmt::Debug for BoxType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.0.name(), formatter)
    }
}

impl<S: Sample, const N: usize, I: Object<S, N>, const K: usize> Object<S, N> for Typed<I, K> {
    #[inline]
    fn process(&mut self, inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        self.instance.process(inputs, outputs);
    }

    #[inline]
    fn process_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[crate::Arrival],
        outbox: &mut crate::Outbox<'_, N>,
    ) {
        self.instance
            .process_events(inputs, outputs, received, outbox);
    }
}

impl<S: Sample, const N: usize, I: Driven<S, N, K>, const K: usize> BoxInstance<S, N>
    for Typed<I, K>
{
    #[inline]
    fn receive(&mut self, values: &ParamValues) -> bool {
        match values.params().array::<K>() {
            Some(params) if self.takes(&values.spec) => {
                Driven::<S, N, K>::set(&mut self.instance, params);
                true
            }
            _ => false,
        }
    }

    #[inline]
    fn run_driven(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &DrivenValues<N>,
    ) -> bool {
        match <&[Block<Binary64, N>; K]>::try_from(values.driving()) {
            Ok(blocks) if self.takes(&values.spec) => {
                Driven::<S, N, K>::process_driven(
                    &mut self.instance,
                    inputs,
                    outputs,
                    Driving(blocks),
                );
                true
            }
            _ => false,
        }
    }

    #[inline]
    fn run_driven_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &DrivenValues<N>,
        received: &[crate::Arrival],
        outbox: &mut crate::Outbox<'_, N>,
    ) -> bool {
        match <&[Block<Binary64, N>; K]>::try_from(values.driving()) {
            Ok(blocks) if self.takes(&values.spec) => {
                Driven::<S, N, K>::process_driven_events(
                    &mut self.instance,
                    inputs,
                    outputs,
                    Driving(blocks),
                    received,
                    outbox,
                );
                true
            }
            _ => false,
        }
    }
}

/// A boxed instance is given its parameters as the instance it holds.
impl<S: Sample, const N: usize, T: BoxInstance<S, N> + ?Sized> BoxInstance<S, N> for Box<T> {
    fn receive(&mut self, values: &ParamValues) -> bool {
        (**self).receive(values)
    }

    fn run_driven(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &DrivenValues<N>,
    ) -> bool {
        (**self).run_driven(inputs, outputs, values)
    }

    fn run_driven_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &DrivenValues<N>,
        received: &[crate::Arrival],
        outbox: &mut crate::Outbox<'_, N>,
    ) -> bool {
        (**self).run_driven_events(inputs, outputs, values, received, outbox)
    }
}

/// What the instance type of a plan implements: how the plan holds the instances of its
/// boxes and calls them, each created from its box type.
///
/// An instance is created from its parameter values alone, which carry the box type they
/// were checked against, so that no caller can give a box type the values of another:
///
/// ```compile_fail,E0061
/// use audio_core::{Binary64, Dispatch, BoxInstance, ParamValues, SampleRate, Spec};
///
/// fn create(
///     spec: &Spec,
///     rate: SampleRate,
///     values: &ParamValues,
/// ) -> Option<Box<dyn BoxInstance<Binary64>>> {
///     <Box<dyn BoxInstance<Binary64>> as Dispatch<Binary64>>::create(spec, rate, values.params())
/// }
/// ```
///
/// The same function from the values alone compiles, so the separate spec is the only
/// error above:
///
/// ```
/// use audio_core::{Binary64, Dispatch, BoxInstance, ParamValues, SampleRate};
///
/// fn create(rate: SampleRate, values: &ParamValues) -> Option<Box<dyn BoxInstance<Binary64>>> {
///     <Box<dyn BoxInstance<Binary64>> as Dispatch<Binary64>>::create(rate, values)
/// }
/// ```
pub trait Dispatch<S: Sample, const N: usize = BLOCK_SIZE>: BoxInstance<S, N> + Sized {
    /// The instance at `rate` of the box type `values` were checked against
    /// ([`ParamValues::spec`]), created with them as [`Create::create`] receives them; none
    /// when this instance type cannot create that box type in blocks of `N` frames in this
    /// build (a box type through its virtual table, in a build naming another engine block,
    /// [`crate::NAMED_ENGINE_BLOCK`]).
    fn create(rate: SampleRate, values: &ParamValues) -> Option<Self>;
}

/// Every box type through its factory, each instance called through its virtual table, at
/// any engine block: an instance at the sizes of [`crate::ENGINE_BLOCKS`] the build holds,
/// those a factory holds a constructor for, none at any other. Outside 1 to
/// [`crate::MAX_ENGINE_BLOCK`] frames (decision 2), it does not compile, 0 and one more
/// alike:
///
/// ```compile_fail,E0080
/// use audio_core::{Binary64, Dispatch, BoxInstance};
/// let create: fn(_, &_) -> Option<_> = <Box<dyn BoxInstance<Binary64, 0>> as Dispatch<Binary64, 0>>::create;
/// let _ = std::hint::black_box(create);
/// ```
///
/// ```compile_fail,E0080
/// use audio_core::{Binary64, Dispatch, BoxInstance};
/// let create: fn(_, &_) -> Option<_> = <Box<dyn BoxInstance<Binary64, 1_048_577>> as Dispatch<Binary64, 1_048_577>>::create;
/// let _ = std::hint::black_box(create);
/// ```
impl<S: Sample, const N: usize> Dispatch<S, N> for Box<dyn BoxInstance<S, N>> {
    fn create(rate: SampleRate, values: &ParamValues) -> Option<Self> {
        crate::block::engine_block::<N>();
        values.spec.create.create(rate, values)
    }
}

#[cfg(test)]
#[path = "object_tests.rs"]
mod tests;
