//! Exact time for rendering: the instant a box renders, the shutter an image integrates over, the
//! render context that carries an output's rate and shutter, and a box's temporal support
//! (`spec/visual-design.md`, section 11).

use core::cmp::Ordering;
use core::num::{NonZeroU32, NonZeroU64};

use crate::rate::gcd;
use crate::{ImageIndex, ImageRate, VisualBox, VisualError};

/// Greatest common divisor of two wide numbers, by Euclid's algorithm: an instant's reduction,
/// whose numerator is wider than 32 bits ([`gcd`] is the 32-bit one).
const fn gcd_wide(mut first: u128, mut second: u128) -> u128 {
    // `checked_rem` is `None` exactly when `second` is 0, which ends the algorithm.
    while let Some(rest) = first.checked_rem(second) {
        first = second;
        second = rest;
    }
    first
}

/// An instant: `numerator / denominator` seconds, an exact, reduced, non-negative fraction, its
/// numerator below 2⁹⁶ ([`Instant::NUMERATOR_BOUND`]) and its denominator a nonzero 32-bit number.
///
/// Why these bounds: image `n` of a rate `p / q` is `n × q / p`, so with `n` up to 2⁶⁴ − 1 and
/// `q` up to 2³² − 1 every image of every rate is an instant; and a box's arithmetic on an instant
/// (the square's, a remainder of `numerator × b` over `denominator × a` for a cycle of `a / b`
/// seconds) stays exact in 128-bit integers. The largest instant is
/// [`Instant::NUMERATOR_BOUND`] − 1 seconds, over 1; at any denominator, every reduced fraction
/// of seconds up to 2⁶⁴ + 2³² + 1 seconds, ([`Instant::NUMERATOR_BOUND`] − 1) / (2³² − 1), is an
/// instant (computed by `the_reach_common_to_every_denominator_is_computed_from_the_bounds`).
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
        // Image `n` of a rate `p / q` is `n × q / p`. The rate is reduced, so `q` shares no
        // divisor with `p`, and the common divisor of `n × q` and `p` is that of `n` and `p`,
        // that is of `n mod p` and `p`: a 64-bit remainder and 32-bit steps, never the 128-bit
        // reduction of `n × q`, which costs a WebAssembly module a software division per step.
        let period = rate.nonzero_numerator();
        let within = index.0 % NonZeroU64::from(period);
        // Below the rate's numerator, a `u32`: the fallback is never taken.
        let common = gcd(u32::try_from(within).unwrap_or(0), period.get());
        // The divisor of a nonzero `period`: nonzero, the fallback never taken.
        let common = NonZeroU32::new(common).unwrap_or(period);
        let reduced = index.0 / NonZeroU64::from(common);
        Self {
            // Below 2⁶⁴ × 2³²: never saturates.
            numerator: u128::from(reduced).saturating_mul(u128::from(rate.denominator())),
            // `common` divides `period`: the quotient is a nonzero `u32`, the fallback never
            // taken.
            denominator: NonZeroU32::new(period.get() / common).unwrap_or(period),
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

// A power of two, so that its exponent, which `VisualError::InvalidInstant`'s message writes,
// is the bound itself.
const _: () = assert!(
    Instant::NUMERATOR_BOUND.is_power_of_two(),
    "the bound on an instant's numerator is a power of two"
);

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

    /// Half open (film's 180°): the editing and offline preset `spec/visual-design.md` decides
    /// (section 11), which no tool applies yet: every render is closed until an output exposes
    /// the shutter (#35 step 30), and a box that renders its instant alone refuses it.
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
    pub const fn new(numerator: u32, denominator: u32) -> Result<Self, VisualError> {
        Self::checked(numerator, denominator)
    }

    /// [`Shutter::new`]'s check, a function of its own so that mutation testing reaches it.
    ///
    /// # Errors
    ///
    /// As [`Shutter::new`].
    const fn checked(numerator: u32, denominator: u32) -> Result<Self, VisualError> {
        match NonZeroU32::new(denominator) {
            Some(bottom) if numerator <= denominator && gcd(numerator, denominator) == 1 => {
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
        Self::of(rate, shutter)
    }

    /// [`RenderContext::new`]'s body, a function of its own so that mutation testing reaches
    /// it: cargo-mutants never mutates a function named `new`.
    const fn of(rate: ImageRate, shutter: Shutter) -> Self {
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

    /// The instant of image `index` in this context.
    ///
    /// Image `index` of its rate ([`Instant::of_image`]), whatever its shutter. The one place an
    /// image's instant is paired with the context it renders in, so that no caller derives it
    /// from another context's rate.
    #[must_use]
    pub fn instant_of(self, index: ImageIndex) -> Instant {
        Instant::of_image(self.rate, index)
    }

    /// Whether this context admits `visual`, the one check of every entry that renders in it.
    ///
    /// Every entry that renders in a context it is given runs it before any image
    /// ([`crate::render_sequence`], `visual_hash::hash_sequence`, a GPU renderer), so that each
    /// refuses alike (`spec/visual-design.md`, section 11). The box's own [`VisualBox::render`],
    /// which those entries call, does not check: it reads of the context only what its temporal
    /// support declares. A live context (its shutter closed, [`RenderContext::live`]) admits
    /// every box, so an entry that renders only in one cannot refuse
    /// ([`crate::render_live_sequence`]).
    ///
    /// Not generic, so that its one decision is one code whatever entry runs it.
    ///
    /// # Errors
    ///
    /// [`VisualError::PointUnderOpenShutter`] when `visual` renders its instant alone
    /// ([`TemporalSupport::Point`]) and the shutter is open: the blur asked for would be dropped
    /// unsaid.
    pub fn admits(self, visual: &dyn VisualBox) -> Result<(), VisualError> {
        let shutter = self.shutter;
        // Every temporal support named, none by a wildcard: a support added later is decided
        // here, not let through.
        match visual.temporal_support() {
            TemporalSupport::Point => {
                if shutter.is_closed() {
                    Ok(())
                } else {
                    Err(VisualError::PointUnderOpenShutter {
                        numerator: shutter.numerator(),
                        denominator: shutter.denominator(),
                    })
                }
            }
        }
    }
}

/// How a box integrates over a shutter that is not closed (`spec/visual-design.md`, section 11).
///
/// No `Default`: a box's default support is stated once, by [`crate::VisualBox::temporal_support`].
///
/// A closed set: a support added later must break every match, so that each renderer, law and
/// registry decides it rather than letting it through a wildcard. A match outside this crate
/// names every support and needs no wildcard:
///
/// ```
/// use visual_core::TemporalSupport;
///
/// // Every support named, none by a wildcard.
/// fn renders_its_instant_alone(support: TemporalSupport) -> bool {
///     match support {
///         TemporalSupport::Point => true,
///     }
/// }
/// assert!(renders_its_instant_alone(TemporalSupport::Point));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "the closed set of temporal supports (spec/visual-design.md, sections 11 and 15): \
              every renderer, law and registry decides each one, so a new support must break \
              every match rather than fall into a wildcard"
)]
pub enum TemporalSupport {
    /// It renders an instant only, reading none of its context, neither the rate nor the shutter
    /// (`spec/visual-design.md`, section 5): every entry that renders in a context refuses it
    /// under an open shutter, with a cause, through [`RenderContext::admits`].
    Point,
}

#[cfg(test)]
#[path = "time_tests.rs"]
mod tests;
