//! The exact CPU reference renderer: a sequence of images, one after the other.

use core::ops::ControlFlow;

use crate::{Image, ImageIndex, ImageRange, ImageRate, RenderContext, VisualBox, VisualError};

/// Renders the images of `range` in `context`, in order, each handed to `each` with its index.
///
/// Each image is rendered at its instant into `image` and handed before the next is rendered;
/// `each` stops the sequence by breaking, after which nothing more is rendered.
///
/// The reference every other renderer is measured against: exact, deterministic, the same
/// bits on every target. It allocates nothing: `image` holds every value.
///
/// Returns how the sequence ended: `each`'s first break, or [`ControlFlow::Continue`] after the
/// last image.
///
/// # Errors
///
/// What `context` does not admit ([`RenderContext::admits`]), before any image:
/// [`VisualError::PointUnderOpenShutter`] when the box renders its instant alone
/// ([`crate::TemporalSupport::Point`]) and the context's shutter is open, the blur asked for
/// being dropped unsaid otherwise.
pub fn render_sequence<B>(
    visual: &mut dyn VisualBox,
    context: &RenderContext,
    range: ImageRange,
    image: &mut Image,
    each: impl FnMut(ImageIndex, &Image) -> ControlFlow<B>,
) -> Result<ControlFlow<B>, VisualError> {
    context.admits(visual)?;
    Ok(sequence(visual, context, range, image, each))
}

/// [`render_sequence`] in the live context of `rate`, which admits every box: it cannot refuse.
///
/// The live context ([`RenderContext::live`]) has its shutter closed, so a caller that only
/// renders live needs no error to handle. The same images, the same instants and the same end
/// as [`render_sequence`] in that context.
pub fn render_live_sequence<B>(
    visual: &mut dyn VisualBox,
    rate: ImageRate,
    range: ImageRange,
    image: &mut Image,
    each: impl FnMut(ImageIndex, &Image) -> ControlFlow<B>,
) -> ControlFlow<B> {
    sequence(visual, &RenderContext::live(rate), range, image, each)
}

/// The loop both entries share, in a context already admitted: each image of `range` rendered
/// at its instant in `context`, then handed to `each`, until `each` breaks.
fn sequence<B>(
    visual: &mut dyn VisualBox,
    context: &RenderContext,
    range: ImageRange,
    image: &mut Image,
    mut each: impl FnMut(ImageIndex, &Image) -> ControlFlow<B>,
) -> ControlFlow<B> {
    for index in range.indices() {
        visual.render(context.instant_of(index), context, image);
        if let ControlFlow::Break(stop) = each(index, image) {
            return ControlFlow::Break(stop);
        }
    }
    ControlFlow::Continue(())
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;
