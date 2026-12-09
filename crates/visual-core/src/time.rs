//! Exact time for rendering: the instant a box renders, the shutter an image integrates over, the
//! render context that carries an output's rate and shutter, and a box's temporal support
//! (`spec/visual-design.md`, section 11).

use core::cmp::Ordering;
use core::num::NonZeroU32;

use crate::{ImageIndex, ImageRate, VisualError};

/// Greatest common divisor of two wide numbers, by Euclid's algorithm.
pub(crate) const fn gcd_wide(mut first: u128, mut second: u128) -> u128 {
    // `checked_rem` is `None` exactly when `second` is 0, which ends the algorithm.
    while let Some(rest) = first.checked_rem(second) {
        first = second;
        second = rest;
    }
    first
}

/// An instant: `numerator / denominator` seconds, an exact, reduced, non-negative fraction, its
/// numerator below 2⁹⁶ and its denominator a nonzero 32-bit number.
///
/// Why these bounds: image `n` of a rate `p / q` is `n × q / p`, so with `n` up to 2⁶⁴ − 1 and
/// `q` up to 2³² − 1 every image of every rate is an instant; and a box's arithmetic on an instant
/// (the square's, a remainder of `numerator × b` over `denominator × a` for a cycle of `a / b`
/// seconds) stays exact in 128-bit integers. An instant reaches at least (2⁹⁶ − 1) / (2³² − 1)
/// seconds, just over 2⁶⁴ seconds, about 5.85 × 10¹¹ years.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Instant {
    /// Seconds, times `denominator`: below 2⁹⁶.
    numerator: u128,
    /// The divisor.
    denominator: NonZeroU32,
}

impl Instant {
    /// The first instant: 0 seconds.
    pub const ZERO: Self = Self {
        numerator: 0,
        denominator: NonZeroU32::MIN,
    };

    /// The numerators an instant accepts are below this bound, 2⁹⁶.
    pub const NUMERATOR_BOUND: u128 = 1 << 96;

    /// Creates the instant `numerator / denominator` seconds.
    ///
    /// # Errors
    ///
    /// Returns [`VisualError::InvalidInstant`] unless the fraction is reduced, its denominator
    /// nonzero and its numerator below [`Instant::NUMERATOR_BOUND`].
    pub fn new(numerator: u128, denominator: u32) -> Result<Self, VisualError> {
        Self::checked(numerator, denominator)
    }

    /// [`Instant::new`]'s check, a function of its own so that mutation testing reaches it:
    /// cargo-mutants never mutates a function named `new`.
    ///
    /// # Errors
    ///
    /// As [`Instant::new`].
    fn checked(numerator: u128, denominator: u32) -> Result<Self, VisualError> {
        match NonZeroU32::new(denominator) {
            Some(bottom)
                if numerator < Self::NUMERATOR_BOUND
                    && gcd_wide(numerator, u128::from(denominator)) == 1 =>
            {
                Ok(Self {
                    numerator,
                    denominator: bottom,
                })
            }
            _ => Err(VisualError::InvalidInstant {
                numerator,
                denominator,
            }),
        }
    }

    /// The instant of image `index` at `rate`: `index × denominator / numerator` seconds, exactly,
    /// reduced. Every image of every rate is one: `index` below 2⁶⁴ and the rate's denominator below
    /// 2³² keep the numerator below 2⁹⁶.
    #[must_use]
    pub fn of_image(rate: ImageRate, index: ImageIndex) -> Self {
        let whole = u128::from(index.0).saturating_mul(u128::from(rate.denominator()));
        let period = rate.nonzero_numerator();
        let common = gcd_wide(whole, u128::from(period.get()));
        // `common` divides the rate's numerator, a nonzero `u32`: it is a nonzero `u32` itself,
        // and the quotient is one too.
        let divisor = u32::try_from(common).unwrap_or(1);
        Self {
            numerator: whole.checked_div(common).unwrap_or(whole),
            denominator: period
                .get()
                .checked_div(divisor)
                .and_then(NonZeroU32::new)
                .unwrap_or(period),
        }
    }

    /// Seconds, times [`Instant::denominator`].
    #[must_use]
    pub const fn numerator(self) -> u128 {
        self.numerator
    }

    /// The divisor: the instant is [`Instant::numerator`] / this, in seconds.
    #[must_use]
    pub const fn denominator(self) -> u32 {
        self.denominator.get()
    }

    /// [`Instant::denominator`], nonzero by construction: a divisor needing no check.
    #[must_use]
    pub const fn nonzero_denominator(self) -> NonZeroU32 {
        self.denominator
    }
}

impl Ord for Instant {
    fn cmp(&self, other: &Self) -> Ordering {
        // Cross-multiplied: a numerator below 2⁹⁶ times a denominator below 2³² is below 2¹²⁸,
        // so neither product saturates and the comparison is exact.
        let left = self
            .numerator
            .saturating_mul(u128::from(other.denominator.get()));
        let right = other
            .numerator
            .saturating_mul(u128::from(self.denominator.get()));
        left.cmp(&right)
    }
}

impl PartialOrd for Instant {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A shutter: the share of the image period an image integrates over, an exact reduced fraction
/// from 0 (closed: point sampling) to 1 (open over the whole period).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Shutter {
    /// The share, times `denominator`: at most `denominator`.
    numerator: u32,
    /// The divisor.
    denominator: NonZeroU32,
}

impl Shutter {
    /// Closed: an image is the instant alone (point sampling), the default for live work.
    pub const CLOSED: Self = Self {
        numerator: 0,
        denominator: NonZeroU32::MIN,
    };

    /// Half open (film's 180°): the editing and offline preset.
    pub const HALF: Self = Self {
        numerator: 1,
        denominator: NonZeroU32::MIN.saturating_add(1),
    };

    /// Creates the shutter `numerator / denominator` of the image period.
    ///
    /// # Errors
    ///
    /// Returns [`VisualError::InvalidShutter`] unless the fraction is reduced, its denominator
    /// nonzero, and it is at most 1.
    pub fn new(numerator: u32, denominator: u32) -> Result<Self, VisualError> {
        Self::checked(numerator, denominator)
    }

    /// [`Shutter::new`]'s check, a function of its own so that mutation testing reaches it.
    ///
    /// # Errors
    ///
    /// As [`Shutter::new`].
    fn checked(numerator: u32, denominator: u32) -> Result<Self, VisualError> {
        match NonZeroU32::new(denominator) {
            Some(bottom)
                if numerator <= denominator
                    && gcd_wide(u128::from(numerator), u128::from(denominator)) == 1 =>
            {
                Ok(Self {
                    numerator,
                    denominator: bottom,
                })
            }
            _ => Err(VisualError::InvalidShutter {
                numerator,
                denominator,
            }),
        }
    }

    /// The share, times [`Shutter::denominator`].
    #[must_use]
    pub const fn numerator(self) -> u32 {
        self.numerator
    }

    /// The divisor.
    #[must_use]
    pub const fn denominator(self) -> u32 {
        self.denominator.get()
    }

    /// Whether the shutter is closed (0): an image is its instant alone.
    #[must_use]
    pub const fn is_closed(self) -> bool {
        self.numerator == 0
    }
}

/// The context a box renders in: the rate and shutter of the output (or region) that pulls it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RenderContext {
    /// The image rate.
    rate: ImageRate,
    /// The shutter.
    shutter: Shutter,
}

impl RenderContext {
    /// The context of `rate` and `shutter`.
    #[must_use]
    pub const fn new(rate: ImageRate, shutter: Shutter) -> Self {
        Self { rate, shutter }
    }

    /// The context of `rate` for live work: the shutter closed.
    #[must_use]
    pub const fn live(rate: ImageRate) -> Self {
        Self::new(rate, Shutter::CLOSED)
    }

    /// The image rate.
    #[must_use]
    pub const fn rate(self) -> ImageRate {
        self.rate
    }

    /// The shutter.
    #[must_use]
    pub const fn shutter(self) -> Shutter {
        self.shutter
    }
}

/// How a box integrates over a shutter that is not closed (`spec/visual-design.md`, section 11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum TemporalSupport {
    /// It renders an instant only: a context whose shutter is open refuses it, with a cause.
    #[default]
    Point,
}

#[cfg(test)]
#[path = "time_tests.rs"]
mod tests;
