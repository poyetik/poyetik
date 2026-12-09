//! Tests of `contract.rs`.

use super::{Trace, VisualBox};
use crate::{Image, ImageRate, ImageSize, Instant, RenderContext, TemporalSupport};

/// A box that keeps the default trace and temporal support.
#[derive(Debug)]
struct Blank;

impl VisualBox for Blank {
    fn render(&mut self, _at: Instant, _context: &RenderContext, output: &mut Image) {
        for row in output.rows_mut() {
            row.fill(0.0);
        }
    }
}

/// A context at 30 images a second, its shutter closed.
fn context() -> RenderContext {
    RenderContext::live(ImageRate::new(30, 1).expect("a valid rate"))
}

#[test]
fn a_box_traces_nothing_unless_it_declares_it() {
    let mut blank = Blank;
    let mut image =
        Image::try_new(ImageSize::new(2, 2).expect("a valid size")).expect("room for the image");
    blank.render(Instant::ZERO, &context(), &mut image);
    let at = Instant::new(1, 10).expect("an instant");
    assert_eq!(
        blank.trace(at, &context(), image.size().point(1, 2).expect("inside")),
        Trace::NotDeclared,
        "default"
    );
}

#[test]
fn a_box_renders_its_instant_alone_unless_it_declares_more() {
    assert_eq!(Blank.temporal_support(), TemporalSupport::Point, "default");
}

#[test]
fn a_point_is_always_inside_its_image() {
    let size = ImageSize::new(3, 2).expect("a valid size");
    let unit = u64::from(crate::SUBPIXELS);
    for (x, y) in [(0, 0), (3 * unit - 1, 2 * unit - 1), (unit, 1)] {
        let point = size.point(x, y).expect("inside");
        assert_eq!(
            (point.x(), point.y(), point.size()),
            (x, y, size),
            "({x}, {y})"
        );
    }
    for (x, y) in [
        (3 * unit, 0),
        (0, 2 * unit),
        (u64::MAX, u64::MAX),
        (3 * unit, 2 * unit),
    ] {
        assert_eq!(size.point(x, y), None, "({x}, {y}): outside");
    }
    let widest = ImageSize::new(ImageSize::MAX_SIDE, 1).expect("a valid size");
    assert!(
        widest
            .point(u64::from(ImageSize::MAX_SIDE) * unit - 1, unit - 1)
            .is_some(),
        "the last subpixel of the widest row"
    );
}
