//! Errors raised while validating the values the visual library is given.

use alloc::string::String;
use core::fmt;

/// What a refused allocation was to hold ([`VisualError::OutOfMemory`]).
///
/// Open (`#[non_exhaustive]`): each new kind of buffer the library allocates adds one, which must
/// not break a caller that reports the error; a match outside this crate needs a wildcard arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Holding {
    /// An image's values: [`crate::Image::PIXEL_BYTES`] a pixel.
    Image,
    /// An image's encoding for display: [`crate::DisplayImage::PIXEL_BYTES`] a pixel.
    DisplayEncoding,
}

impl Holding {
    /// The bytes holding it takes for an image of `width` × `height` pixels.
    #[must_use]
    pub fn bytes(self, width: u32, height: u32) -> u64 {
        let per_pixel = match self {
            Self::Image => crate::Image::PIXEL_BYTES,
            Self::DisplayEncoding => crate::DisplayImage::PIXEL_BYTES,
        };
        u64::from(width)
            .saturating_mul(u64::from(height))
            .saturating_mul(per_pixel)
    }
}

/// Why a value given to the visual library was rejected.
///
/// Open (`#[non_exhaustive]`): each new value the library checks adds a cause, which must not
/// break a caller that reports errors; a match outside this crate needs a wildcard arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum VisualError {
    /// The image rate is not a reduced fraction within the supported range.
    InvalidImageRate {
        /// Images per `denominator` seconds.
        numerator: u32,
        /// Seconds.
        denominator: u32,
    },
    /// The image size is outside the supported range.
    InvalidImageSize {
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
    },
    /// The image has more pixels than [`crate::ImageSize::MAX_PIXELS`].
    ImageTooLarge {
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
    },
    /// The machine cannot hold an image of this size, or its encoding for display: its
    /// memory is exhausted. The bytes asked for follow from the size and what was to be
    /// held ([`Holding::bytes`]), so that no other count can be given with them.
    OutOfMemory {
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
        /// What the memory was to hold.
        of: Holding,
    },
    /// A run of images ends past image 2⁶⁴ − 1.
    InvalidImageRange {
        /// The first image.
        first: u64,
        /// How many images.
        count: u64,
    },
    /// A display image is not of the size of the image it is to encode.
    DisplaySizeMismatch {
        /// The image's width in pixels.
        width: u32,
        /// The image's height in pixels.
        height: u32,
    },
    /// A duration is not a reduced, nonzero fraction of seconds.
    InvalidSeconds {
        /// Seconds, times `denominator`.
        numerator: u32,
        /// The divisor: the duration is `numerator / denominator` seconds.
        denominator: u32,
    },
    /// An instant is not a reduced fraction of seconds with a nonzero denominator and a numerator
    /// below 2⁹⁶ (`Instant::NUMERATOR_BOUND`).
    InvalidInstant {
        /// Seconds, times `denominator`.
        numerator: u128,
        /// The divisor: the instant is `numerator / denominator` seconds.
        denominator: u32,
    },
    /// A render under an open shutter was asked of a box that renders its instant alone, whose
    /// blur it would drop: refused before any image. The fault does not name the box yet: the
    /// fault log that names it is #35 step 29.
    PointUnderOpenShutter {
        /// The shutter's share of the period, times `denominator`.
        numerator: u32,
        /// The divisor.
        denominator: u32,
    },
    /// A shutter is not a reduced fraction of the image period from 0 to 1.
    InvalidShutter {
        /// The share of the period, times `denominator`.
        numerator: u32,
        /// The divisor.
        denominator: u32,
    },
}

impl fmt::Display for VisualError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidImageRate {
                numerator,
                denominator,
            } => write!(
                f,
                "invalid image rate {numerator}/{denominator}: a reduced fraction from 1 to {} images per second is required",
                crate::ImageRate::MAX_PER_SECOND
            ),
            Self::InvalidImageSize { width, height } => write!(
                f,
                "invalid image size {width}x{height}: each side must be from 1 to {} pixels",
                crate::ImageSize::MAX_SIDE
            ),
            Self::ImageTooLarge { width, height } => write!(
                f,
                "invalid image size {width}x{height}: an image holds at most {} pixels",
                crate::ImageSize::MAX_PIXELS
            ),
            Self::OutOfMemory { width, height, of } => write!(
                f,
                "{}image {width}x{height} does not fit in this machine's memory: {} bytes are needed",
                match of {
                    Holding::Image => "",
                    Holding::DisplayEncoding => "the display encoding of ",
                },
                of.bytes(width, height)
            ),
            Self::InvalidImageRange { first, count } => write!(
                f,
                "invalid image range: {count} images from image {first} pass the largest index, {}",
                u64::MAX
            ),
            Self::DisplaySizeMismatch { width, height } => write!(
                f,
                "the display image is not of the size of the image it encodes, {width}x{height}"
            ),
            Self::InvalidSeconds {
                numerator,
                denominator,
            } => write!(
                f,
                "invalid duration {numerator}/{denominator} s: a reduced, nonzero fraction is required"
            ),
            Self::InvalidInstant {
                numerator,
                denominator,
            } => write!(
                f,
                "invalid instant {}/{denominator} s: the fraction must be reduced, its denominator nonzero and its numerator below 2^{}",
                Wide(numerator),
                // A power of two (`time.rs` guards it at compile time): its exponent is its bound.
                crate::Instant::NUMERATOR_BOUND.trailing_zeros()
            ),
            Self::PointUnderOpenShutter {
                numerator,
                denominator,
            } => write!(
                f,
                "a box that renders its instant alone is refused under the open shutter {numerator}/{denominator}, whose blur it would drop: a closed shutter or a box that integrates over it is required"
            ),
            Self::InvalidShutter {
                numerator,
                denominator,
            } => write!(
                f,
                "invalid shutter {numerator}/{denominator}: a reduced fraction of the image period from 0 to 1 is required"
            ),
        }
    }
}

/// A `u128` written in decimal as its own `Display` writes it under a bare `{}` (it ignores
/// width, fill, alignment and sign, which its one use does not set), from at most three `u64`
/// chunks of 19 digits. Gain: the visual WebAssembly module, which holds 64-bit formatting
/// already, is smaller than with core's 128-bit formatting. Cost: a second decimal writer, held
/// equal to core's by `writes_a_wide_number_as_its_own_formatting_does`. The dated record:
/// `spec/benchmarks.md`, "The square placed at an instant".
struct Wide(u128);

impl fmt::Display for Wide {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        /// 10¹⁹, the largest power of ten below 2⁶⁴: a chunk's digits.
        const CHUNK: u128 = 10_000_000_000_000_000_000;
        // Each chunk is below 10¹⁹, and the highest below 4 (2¹²⁸ − 1 is about 3.4 × 10³⁸):
        // none falls back.
        let chunk = |value: u128| u64::try_from(value % CHUNK).unwrap_or(0);
        let (low, rest) = (chunk(self.0), self.0 / CHUNK);
        let (middle, high) = (chunk(rest), rest / CHUNK);
        match (high, middle) {
            (0, 0) => write!(f, "{low}"),
            (0, _) => write!(f, "{middle}{low:019}"),
            _ => write!(f, "{}{middle:019}{low:019}", chunk(high)),
        }
    }
}

/// Its message says which value was rejected and why.
impl core::error::Error for VisualError {}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;

/// The error's message: what a caller reporting errors as text (the test kit's laws) gets
/// from `?`.
impl From<VisualError> for String {
    fn from(error: VisualError) -> Self {
        alloc::format!("{error}")
    }
}
