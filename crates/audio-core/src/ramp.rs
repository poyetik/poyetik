//! Ramps of a parameter's message changes (`spec/engine-design.md`, decision 5;
//! `spec/measurements.md`, "Ramps").
//!
//! A message change to a continuous parameter ramps over a whole number of frames and lands
//! exactly on its target at its last frame. Every frame is computed from its index alone,
//! never from the frame before, so that a ramp gives the same bits however the host splits
//! time and whatever the engine block.

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

use core::fmt;

use crate::SampleRate;
use crate::flush;
use crate::math::ramp::{
    exact, exponential, frames as nearest_frames, held, linear, log_ratio, ordered,
    width as width_of,
};

/// The most frames a ramp lasts, 2^50 (93 years at 384 kHz): up to it, every frame of a
/// linear ramp lies between its two ends (`spec/measurements.md`, "Ramps", step 2).
pub const MAX_RAMP_FRAMES: u64 = 1 << 50;

/// The longest ramp a parameter declares, in microseconds.
///
/// The longest that lasts at most [`MAX_RAMP_FRAMES`] at the highest sample rate,
/// [`SampleRate::MAX`], so that [`ramp_frames`] never refuses a declared ramp at any rate.
pub const MAX_RAMP_MICROSECONDS: u64 = 2_932_031_007_402_667;

/// The bits of a binary64 value but its sign: all zero for a zero of either sign, so that
/// equal ends, whose width is a zero, are told apart from the bits alone.
const MAGNITUDE: u64 = 0x7fff_ffff_ffff_ffff;

/// Why a ramp is refused.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RampError {
    /// A ramp of no frame: a change without a ramp is no ramp.
    NoFrames,
    /// A ramp of more frames than [`MAX_RAMP_FRAMES`], the count it would have.
    TooLong(u64),
    /// An end is not finite.
    NotFinite,
    /// The width, the target less the start, is not finite.
    Width,
    /// A floor that is not a finite binary64 of at least 2^-126.
    Floor,
    /// The ratio of an exponential ramp's ends, or of an end and its floor, is not from
    /// 2^-1021 to 2^1021 in magnitude, the bounds within which every host computes it alike
    /// (`spec/engine-design.md`, decision 11).
    Ratio,
}

impl fmt::Display for RampError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFrames => f.write_str("a ramp has no frame"),
            Self::TooLong(frames) => write!(
                f,
                "a ramp of {frames} frames is longer than the longest, {MAX_RAMP_FRAMES} frames"
            ),
            Self::NotFinite => f.write_str("an end of a ramp is not finite"),
            Self::Width => f.write_str("a ramp's width, its target less its start, is not finite"),
            Self::Floor => f.write_str("a ramp's floor is not a finite number of at least 2^-126"),
            Self::Ratio => f.write_str(
                "the ratio of an exponential ramp's ends, or of an end and its floor, is not from 2^-1021 to 2^1021 in magnitude",
            ),
        }
    }
}

impl core::error::Error for RampError {}

/// How the frames between a ramp's ends are computed.
#[derive(Debug, Clone, Copy)]
enum Shape {
    /// `start + width · (k / length)`; every frame before the last the start when the
    /// width is a zero, so that no frame between two zeros of one sign takes the other sign.
    Linear {
        /// The target less the start, finite.
        width: f64,
        /// The ramp's frames as a binary64, exactly.
        length: f64,
    },
    /// `base · exp(log_ratio · ((k − offset) / length))`, clamped to `[low, high]`, and
    /// `end` itself at `k − offset = span`, so that a ramp to zero reaches its floor exactly.
    Exponential {
        /// The value at frame `offset`.
        base: f64,
        /// The value at frame `offset + span`.
        end: f64,
        /// The frames from `base` to `end`.
        span: u64,
        /// `ln(end / base)`, finite.
        log_ratio: f64,
        /// The frames from `base` to its end, as a binary64, exactly.
        length: f64,
        /// 1 for a ramp from zero, whose frame 1 is its floor; 0 otherwise.
        offset: u64,
        /// The lower of `base` and its end.
        low: f64,
        /// The higher of `base` and its end.
        high: f64,
    },
}

/// A ramp from a start to a target over `1` to [`MAX_RAMP_FRAMES`] frames
/// (`spec/measurements.md`, "Ramps").
///
/// Its ends are flushed as the parameter boundary flushes a value (a magnitude below 2^-126
/// a zero of its sign), so that it begins and ends in the boundary's domain. Its frame 0 is
/// its start, the value before the change, and its last frame its target itself.
///
/// A linear ramp's frame `k` of `n`, between, is `start + (target - start) · (k / n)`, each
/// of the three operations rounded once to the nearest in binary64; when the ends are
/// equal, as IEEE 754 compares them, every frame before the last is the start.
///
/// An exponential ramp between ends of one sign, neither zero, has frame `k`
/// `start · exp(ln(target / start) · (k / n))`, clamped to its ends. With a floor `f`, a ramp
/// to zero runs from its start to `f` (of the start's sign) over its frames `0 … n − 1`,
/// `f` itself at frame `n − 1`,
/// and one from zero mirrors it, from `f` (of the target's sign) at its frame 1 to its target
/// at frame `n`. A ramp with a zero end and no floor, or with ends of opposite signs, is
/// linear.
#[derive(Debug, Clone, Copy)]
pub struct Ramp {
    /// The value before the ramp, flushed: frame 0.
    start: f64,
    /// The value of the last frame, flushed.
    target: f64,
    /// The frames the ramp lasts, `1` to [`MAX_RAMP_FRAMES`].
    frames: u64,
    /// The frames between.
    shape: Shape,
}

/// Two shapes are equal only when of one kind and when every field is, a float by its bits, so
/// that two equal shapes render the same bits (a zero's sign included, which a product
/// carries to the samples). It compares its floats by their bits (`float_equality_gate` of
/// xtask).
impl PartialEq for Shape {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Shape {
    /// Its kind and every field, each float by its bits, the others as they are: what
    /// [`Shape`]'s equality compares.
    const fn key(&self) -> (bool, [u64; 8]) {
        match *self {
            Self::Linear { width, length } => {
                (false, [width.to_bits(), length.to_bits(), 0, 0, 0, 0, 0, 0])
            }
            Self::Exponential {
                base,
                end,
                span,
                log_ratio,
                length,
                offset,
                low,
                high,
            } => (
                true,
                [
                    base.to_bits(),
                    end.to_bits(),
                    span,
                    log_ratio.to_bits(),
                    length.to_bits(),
                    offset,
                    low.to_bits(),
                    high.to_bits(),
                ],
            ),
        }
    }
}

/// Two ramps are equal only when every field is, a float by its bits, so that two equal ramps
/// render the same bits (a zero's sign included, which a product carries to the samples). It
/// compares its floats by their bits (`float_equality_gate` of xtask).
impl PartialEq for Ramp {
    fn eq(&self, other: &Self) -> bool {
        let key = |ramp: &Self| {
            (
                ramp.start.to_bits(),
                ramp.target.to_bits(),
                ramp.frames,
                ramp.shape,
            )
        };
        key(self) == key(other)
    }
}

impl Ramp {
    /// A linear ramp from `start` to `target` over `frames` frames.
    ///
    /// # Errors
    ///
    /// Returns [`RampError::NoFrames`] for no frame, [`RampError::TooLong`] for more than
    /// [`MAX_RAMP_FRAMES`], [`RampError::NotFinite`] unless both ends are finite, and
    /// [`RampError::Width`] unless the target less the start is finite, in that order.
    pub fn linear(start: f64, target: f64, frames: u64) -> Result<Self, RampError> {
        let (start, target) = ends(start, target, frames)?;
        Self::linear_between(start, target, frames)
    }

    /// An exponential ramp from `start` to `target` over `frames` frames, through `floor`
    /// to or from zero when it has one.
    ///
    /// # Errors
    ///
    /// Returns [`RampError::NoFrames`], [`RampError::TooLong`] and [`RampError::NotFinite`]
    /// as [`Ramp::linear`] does, then [`RampError::Floor`] for a floor that is not finite or
    /// is below 2^-126, then [`RampError::Ratio`] when the ratio its logarithm takes is not
    /// from 2^-1021 to 2^1021 in magnitude, or [`RampError::Width`] where the ramp is linear.
    pub fn exponential(
        start: f64,
        target: f64,
        frames: u64,
        floor: Option<f64>,
    ) -> Result<Self, RampError> {
        let (start, target) = ends(start, target, frames)?;
        let floor = match floor {
            Some(floor) if floor.is_finite() && floor >= flush::SMALLEST_NORMAL_32 => Some(floor),
            Some(_) => return Err(RampError::Floor),
            None => None,
        };
        let zero = |value: f64| value.to_bits() & MAGNITUDE == 0;
        let one_sign = start.is_sign_negative() == target.is_sign_negative();
        let before_last = frames.saturating_sub(1);
        let between = |base: f64, end: f64, offset: u64, span: u64| {
            let log_ratio = log_ratio(base, end).ok_or(RampError::Ratio)?;
            let (low, high) = ordered(base, end);
            Ok(Self {
                start,
                target,
                frames,
                shape: Shape::Exponential {
                    base,
                    end,
                    span,
                    log_ratio,
                    length: exact(span),
                    offset,
                    low,
                    high,
                },
            })
        };
        match (zero(start), zero(target), floor) {
            (false, false, _) if one_sign => between(start, target, 0, frames),
            // To zero: from the start to the floor over frames 0 … n − 1, zero at frame n.
            (false, true, Some(floor)) => between(start, floor.copysign(start), 0, before_last),
            // From zero: zero at frame 0, the floor at frame 1, the target at frame n.
            (true, false, Some(floor)) => between(floor.copysign(target), target, 1, before_last),
            _ => Self::linear_between(start, target, frames),
        }
    }

    /// The linear ramp between ends already checked and flushed.
    fn linear_between(start: f64, target: f64, frames: u64) -> Result<Self, RampError> {
        let width = width_of(start, target);
        if !width.is_finite() {
            return Err(RampError::Width);
        }
        Ok(Self {
            start,
            target,
            frames,
            shape: Shape::Linear {
                width,
                length: exact(frames),
            },
        })
    }

    /// The value at frame `frame` of the ramp: its start at frame 0 (the frame before the
    /// ramp), its target from its last frame on.
    #[must_use]
    pub fn value(&self, frame: u64) -> f64 {
        if frame >= self.frames {
            return self.target;
        }
        if frame == 0 {
            return self.start;
        }
        match self.shape {
            Shape::Linear { width, length } => {
                if width.to_bits() & MAGNITUDE == 0 {
                    self.start
                } else {
                    linear(self.start, width, frame, length)
                }
            }
            Shape::Exponential {
                base,
                end,
                span,
                log_ratio,
                length,
                offset,
                low,
                high,
            } => {
                let index = frame.saturating_sub(offset);
                if index == span {
                    return end;
                }
                held(exponential(base, log_ratio, index, length), low, high)
            }
        }
    }

    /// The frames the ramp lasts.
    #[must_use]
    pub const fn frames(&self) -> u64 {
        self.frames
    }
}

/// A ramp's ends, flushed, once its frames and ends are checked: [`RampError::NoFrames`]
/// for no frame, [`RampError::TooLong`] for more than [`MAX_RAMP_FRAMES`],
/// [`RampError::NotFinite`] unless both ends are finite, in that order.
const fn ends(start: f64, target: f64, frames: u64) -> Result<(f64, f64), RampError> {
    if frames == 0 {
        return Err(RampError::NoFrames);
    }
    if frames > MAX_RAMP_FRAMES {
        return Err(RampError::TooLong(frames));
    }
    if !(start.is_finite() && target.is_finite()) {
        return Err(RampError::NotFinite);
    }
    Ok((flush::parameter(start), flush::parameter(target)))
}

/// The frames a ramp of `microseconds` lasts at `rate`.
///
/// `round(µs · rate / 10^6)`, a tie rounded away from zero, in exact integers, at least one
/// for a positive duration; none for none, a change without a ramp
/// (`spec/engine-design.md`, decision 5).
///
/// # Errors
///
/// Returns [`RampError::TooLong`] with the count when it exceeds [`MAX_RAMP_FRAMES`].
pub fn ramp_frames(microseconds: u64, rate: SampleRate) -> Result<u64, RampError> {
    if microseconds == 0 {
        return Ok(0);
    }
    let frames = u64::try_from(nearest_frames(microseconds, rate.hz()))
        .unwrap_or(u64::MAX)
        .max(1);
    if frames > MAX_RAMP_FRAMES {
        Err(RampError::TooLong(frames))
    } else {
        Ok(frames)
    }
}

#[cfg(test)]
#[path = "ramp_tests.rs"]
mod tests;
