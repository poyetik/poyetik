//! The exact CPU reference renderer: a sequence of images, one after the other.

use crate::{
    Image, ImageIndex, ImageRange, Instant, RenderContext, TemporalSupport, VisualBox, VisualError,
};

/// Renders the images of `range` at `context`'s rate, in order, each at its instant into
/// `image`, and hands each one to `each` with its index before rendering the next.
///
/// The reference every other renderer is measured against: exact, deterministic, the same
/// bits on every target. It allocates nothing: `image` holds every value.
///
/// # Errors
///
/// [`VisualError::PointUnderOpenShutter`], before any image, when the box renders its instant
/// alone ([`crate::TemporalSupport::Point`]) and the context's shutter is open: the blur asked
/// for would be dropped unsaid.
pub fn render_sequence(
    visual: &mut dyn VisualBox,
    context: &RenderContext,
    range: ImageRange,
    image: &mut Image,
    mut each: impl FnMut(ImageIndex, &Image),
) -> Result<(), VisualError> {
    supported(visual, context)?;
    for index in range.indices() {
        visual.render(Instant::of_image(context.rate(), index), context, image);
        each(index, image);
    }
    Ok(())
}

/// Whether `visual` can render under `context`'s shutter: a function of its own, not generic,
/// so that its one decision is one code whatever [`render_sequence`] hands the images to.
///
/// # Errors
///
/// As [`render_sequence`]: [`VisualError::PointUnderOpenShutter`].
fn supported(visual: &dyn VisualBox, context: &RenderContext) -> Result<(), VisualError> {
    let shutter = context.shutter();
    // Every temporal support named, none by a wildcard: a support added later is decided here,
    // not let through.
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

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;
