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
use crate::math::ramp::{exact, frames as nearest_frames, linear, width as width_of};

/// The most frames a ramp lasts, 2^50 (93 years at 384 kHz): up to it, every frame of a
/// linear ramp lies between its two ends (`spec/measurements.md`, "Ramps", step 2).
pub const MAX_RAMP_FRAMES: u64 = 1 << 50;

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
        }
    }
}

impl core::error::Error for RampError {}

/// A linear ramp from a start to a target over `1` to [`MAX_RAMP_FRAMES`] frames.
///
/// Its ends are flushed as the parameter boundary flushes a value (a magnitude below 2^-126
/// a zero of its sign), so that it begins and ends in the boundary's domain. Frame `k` of
/// `n`, before the last, is `start + (target - start) · (k / n)`, each of the three
/// operations rounded once to the nearest in binary64; the last frame is the target itself.
/// When the ends are equal, as IEEE 754 compares them, every frame before the last is the
/// start, so that no frame between two zeros of one sign takes the other sign.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ramp {
    /// The value before the ramp, flushed.
    start: f64,
    /// The target less the start, finite.
    width: f64,
    /// The value of the last frame, flushed.
    target: f64,
    /// The frames the ramp lasts, `1` to [`MAX_RAMP_FRAMES`].
    frames: u64,
    /// `frames` as a binary64, exactly.
    length: f64,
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
        if frames == 0 {
            return Err(RampError::NoFrames);
        }
        if frames > MAX_RAMP_FRAMES {
            return Err(RampError::TooLong(frames));
        }
        if !(start.is_finite() && target.is_finite()) {
            return Err(RampError::NotFinite);
        }
        let start = flush::parameter(start);
        let target = flush::parameter(target);
        let width = width_of(start, target);
        if !width.is_finite() {
            return Err(RampError::Width);
        }
        Ok(Self {
            start,
            width,
            target,
            frames,
            length: exact(frames),
        })
    }

    /// The value at frame `frame` of the ramp: its start at frame 0 (the frame before the
    /// ramp), its target from its last frame on.
    #[must_use]
    pub fn value(&self, frame: u64) -> f64 {
        if frame >= self.frames {
            self.target
        } else if frame == 0 || self.width.to_bits() & MAGNITUDE == 0 {
            self.start
        } else {
            linear(self.start, self.width, frame, self.length)
        }
    }

    /// The frames the ramp lasts.
    #[must_use]
    pub const fn frames(&self) -> u64 {
        self.frames
    }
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
