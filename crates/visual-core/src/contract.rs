//! The contract every visual box implements.

use crate::{Image, ImageSize, Instant, RenderContext, TemporalSupport};

/// A point of an image of a given size, in subpixel units from its top left corner, always
/// inside it: built by [`ImageSize::point`] only.
///
/// [`crate::SUBPIXELS`] units per pixel, `x` to the right, `y` down. The pixel `(i, j)` covers
/// `[i × SUBPIXELS, (i + 1) × SUBPIXELS) × [j × SUBPIXELS, (j + 1) × SUBPIXELS)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SubpixelPoint {
    /// The size of the image the point is in.
    pub(crate) size: ImageSize,
    /// From the left edge, below width × `SUBPIXELS`.
    pub(crate) x: u64,
    /// From the top edge, below height × `SUBPIXELS`.
    pub(crate) y: u64,
}

impl SubpixelPoint {
    /// The size of the image the point is in.
    #[must_use]
    pub const fn size(self) -> ImageSize {
        self.size
    }

    /// From the left edge, in subpixel units: below width × [`crate::SUBPIXELS`].
    #[must_use]
    pub const fn x(self) -> u64 {
        self.x
    }

    /// From the top edge, in subpixel units: below height × [`crate::SUBPIXELS`].
    #[must_use]
    pub const fn y(self) -> u64 {
        self.y
    }
}

/// What produced a point of a box's output: the answer of [`VisualBox::trace`], with
/// which a gesture on the output finds what it touched (picking).
///
/// Open (`#[non_exhaustive]`): the answers grow with what boxes draw, and a caller that meets one
/// it does not know can still report it; a match outside this crate needs a wildcard arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Trace {
    /// The box does not declare it: a gesture cannot be traced through this box, and a
    /// caller can report it (the editor's picking, #35 step 15).
    NotDeclared,
    /// Nothing the box draws: the background.
    Background,
    /// A shape the box draws, numbered by the box from 0.
    Shape(u32),
}

/// A visual box: renders one image at a time.
///
/// It renders an instant, in the context of the output that pulls it (its image rate and
/// shutter: `spec/visual-design.md`, section 11). This first version covers boxes with no image
/// input (generators); inputs are #35 step 26 (section 13).
///
/// The context is taken by reference although it is `Copy` today, while an instant is taken by
/// value: the context is the output's, and may come to hold more than a few `Copy` values; a
/// reference lets it do so without changing the signature of any box.
pub trait VisualBox: Send + core::fmt::Debug {
    /// Renders the image at instant `at` into `output`, overwriting every value, in `context`
    /// (the image rate and shutter of the output that pulls it).
    ///
    /// The result depends only on `at`, the box's parameters, the size of `output` and what
    /// of `context` its temporal support declares it reads ([`VisualBox::temporal_support`]):
    /// a [`TemporalSupport::Point`] box reads none of it, neither the rate nor the shutter
    /// (`spec/visual-design.md`, section 5), as `visual-testkit`'s law of temporal support
    /// checks. Any instant can be rendered first (random access), and rendering it twice gives
    /// the same bits: the contract of a stateless box, every box until #35 step 8, a stateful
    /// one being asked only the instants of its grid (`spec/visual-design.md`, section 14).
    /// Must not allocate or free memory, lock or block.
    ///
    /// Every value written is finite, never subnormal and never -0 (0 is written instead,
    /// so that a target flushing subnormals to zero, as GPUs do, cannot change a bit), and
    /// every alpha lies within `[0, 1]`, the colors premultiplied by it
    /// (`spec/visual-design.md`, sections 3 and 4): `visual-testkit`'s law of finite values
    /// checks every box against it.
    fn render(&mut self, at: Instant, context: &RenderContext, output: &mut Image);

    /// What produced `point` of the image at instant `at` in `context`, for an output of the
    /// point's size, reading of `context` only what [`VisualBox::render`] may: the optional
    /// mapping from output points back to what produced them. Exact, computed
    /// on the CPU only when a gesture asks, so it costs nothing otherwise, and needing no
    /// image: only its size, which the point carries. A point is always inside its image
    /// ([`ImageSize::point`]).
    ///
    /// A box that does not implement it answers [`Trace::NotDeclared`].
    fn trace(&self, _at: Instant, _context: &RenderContext, _point: SubpixelPoint) -> Trace {
        Trace::NotDeclared
    }

    /// How the box integrates over an open shutter: [`TemporalSupport::Point`] by default, a box
    /// that renders its instant alone, which every entry that renders in a context refuses under
    /// an open shutter ([`RenderContext::admits`]). This method only declares: it checks nothing,
    /// and [`VisualBox::render`] renders whatever context it is given.
    fn temporal_support(&self) -> TemporalSupport {
        TemporalSupport::Point
    }
}

#[cfg(test)]
#[path = "contract_tests.rs"]
mod tests;
