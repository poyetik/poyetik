//! Tests of the view: setting a square up, rendering it and hashing its images.

#![forbid(unsafe_code)]

// The view allocates nothing but its image (through visual-core); its tests do.
extern crate alloc;

use alloc::format;
use alloc::string::ToString;
use alloc::vec;
use alloc::vec::Vec;

use visual_boxes::{BoxError, Square};
use visual_core::{
    DisplayImage, Holding, Image, ImageIndex, ImageRange, ImageRate, ImageSize, Instant,
    RenderContext, Seconds, VisualBox, VisualError,
};
use visual_hash::{ImageHasher, hash_sequence};
use visual_testkit::heap_operations_during;

use super::{SetupError, ShaderKind, View, image_index, shader};
use crate::{Shown, ShownLog};

/// The square every test sets up: 7 × 5 images at 24000/1001 images per second, a side
/// of 0.6 of the height, a sweep every 1.001 s.
fn set_up(view: &mut View) -> bool {
    view.setup(7, 5, (24_000, 1001), 39_322, (1001, 1000))
        .is_ok()
}

/// Renders image `index` of `square` driven at `rate`: at its instant, in the rate's live
/// context, as a view renders it.
fn render_at(square: &mut Square, rate: ImageRate, index: ImageIndex, image: &mut Image) {
    square.render(
        Instant::of_image(rate, index),
        &RenderContext::live(rate),
        image,
    );
}

/// The same square built directly, and an image of its size.
fn direct() -> (Square, Image, ImageRate) {
    let rate = ImageRate::new(24_000, 1001).expect("a valid rate");
    let cycle = Seconds::new(1001, 1000).expect("a valid cycle");
    let square = Square::new(39_322, cycle).expect("a valid square");
    (
        square,
        Image::try_new(ImageSize::new(7, 5).expect("a valid size")).expect("room for the image"),
        rate,
    )
}

#[test]
fn joins_the_two_halves_of_an_image_index() {
    for (low, high, index) in [
        (0, 0, 0),
        (1, 0, 1),
        (0, 1, 1 << 32_u32),
        (0x89AB_CDEF, 0x0123_4567, 0x0123_4567_89AB_CDEF),
        (u32::MAX, 0, u64::from(u32::MAX)),
        (0, u32::MAX, u64::MAX - u64::from(u32::MAX)),
        (u32::MAX, u32::MAX, u64::MAX),
    ] {
        assert_eq!(image_index(low, high), index, "{low:#x} and {high:#x}");
    }
}

#[test]
fn shows_nothing_until_a_square_is_set_up() {
    let mut view = View::default();
    assert_eq!(view.render_len(), 0, "no values");
    assert_eq!(view.display_len(), 0, "no bytes");
    assert!(view.render(3).is_empty(), "no image");
    assert!(view.display(3).is_empty(), "no image to display");
    assert_eq!(view.hash(0, 2), None, "no hash, not a placeholder");
}

#[test]
fn renders_the_square_it_was_given() {
    let mut view = View::new();
    assert!(set_up(&mut view), "valid values");
    assert_eq!(view.render_len(), 7 * 5 * 4, "four values per pixel");
    let (mut square, mut image, _) = direct();
    for index in [0, 1, 23, u64::from(u32::MAX) + 5, u64::MAX] {
        render_at(&mut square, direct().2, ImageIndex(index), &mut image);
        let expected: Vec<u32> = image.values().iter().map(|value| value.to_bits()).collect();
        let shown: Vec<u32> = view
            .render(index)
            .iter()
            .map(|value| value.to_bits())
            .collect();
        assert_eq!(shown, expected, "image {index}, bit for bit");
    }
}

/// Image `index` of `square` rendered into `image`, then encoded for display.
fn displayed(square: &mut Square, rate: ImageRate, image: &mut Image, index: u64) -> Vec<u8> {
    render_at(square, rate, ImageIndex(index), image);
    let mut display = DisplayImage::try_new(image.size()).expect("room for the image");
    display.encode(image).expect("the same size");
    display.bytes().to_vec()
}

#[test]
fn displays_the_square_it_was_given() {
    let mut view = View::new();
    assert!(set_up(&mut view), "valid values");
    assert_eq!(view.display_len(), 7 * 5 * 4, "four bytes per pixel");
    let (mut square, mut image, _) = direct();
    for index in [0, 1, 23, u64::from(u32::MAX) + 5, u64::MAX] {
        assert_eq!(
            view.display(index),
            displayed(&mut square, direct().2, &mut image, index),
            "image {index}"
        );
    }
    // Rendering after displaying gives the linear-light image of the same index.
    render_at(&mut square, direct().2, ImageIndex(23), &mut image);
    let _: usize = view.display(23).len();
    let shown: Vec<u32> = view
        .render(23)
        .iter()
        .map(|value| value.to_bits())
        .collect();
    let expected: Vec<u32> = image.values().iter().map(|value| value.to_bits()).collect();
    assert_eq!(shown, expected, "the image, bit for bit");
}

#[test]
fn hashes_the_images_it_renders() {
    let mut view = View::new();
    assert!(set_up(&mut view), "valid values");
    let (mut square, mut image, rate) = direct();
    for (first, count) in [(0, 0), (0, 1), (24, 30), (u64::from(u32::MAX), 3)] {
        let range = ImageRange::new(ImageIndex(first), count).expect("a valid range");
        let expected = hash_sequence(&mut square, &RenderContext::live(rate), range, &mut image)
            .expect("a closed shutter");
        assert_eq!(
            view.hash(first, count),
            Some(&expected.bytes()),
            "{count} images from {first}"
        );
    }
    let mut one = ImageHasher::new(rate, image.size(), image.encoding());
    render_at(&mut square, direct().2, ImageIndex(9), &mut image);
    one.add(&image).expect("same size");
    assert_eq!(
        view.hash(9, 1),
        Some(&one.finish().bytes()),
        "as adding the image"
    );
}

#[test]
fn renders_displays_and_hashes_across_the_visual_matrix() {
    // Every rate, size and index of the shared matrix, through the view as through the
    // library.
    let cycle = Seconds::new(1001, 1000).expect("a valid cycle");
    let mut view = View::new();
    for rate in visual_testkit::matrix::image_rates() {
        for size in visual_testkit::matrix::image_sizes() {
            assert_eq!(
                view.setup(
                    size.width(),
                    size.height(),
                    (rate.numerator(), rate.denominator()),
                    39_322,
                    (1001, 1000)
                ),
                Ok(()),
                "{rate:?} {size:?}"
            );
            let mut square = Square::new(39_322, cycle).expect("a valid square");
            let mut image = Image::try_new(size).expect("room for the image");
            for index in visual_testkit::matrix::image_indices() {
                render_at(&mut square, rate, index, &mut image);
                let expected: Vec<u32> =
                    image.values().iter().map(|value| value.to_bits()).collect();
                let shown: Vec<u32> = view
                    .render(index.0)
                    .iter()
                    .map(|value| value.to_bits())
                    .collect();
                assert_eq!(shown, expected, "{rate:?} {size:?} image {index:?}");
                assert_eq!(
                    view.display(index.0),
                    displayed(&mut square, rate, &mut image, index.0),
                    "{rate:?} {size:?} image {index:?} for display"
                );
                let range = ImageRange::new(index, 1).expect("one image");
                assert_eq!(
                    view.hash(index.0, 1),
                    Some(
                        &hash_sequence(&mut square, &RenderContext::live(rate), range, &mut image)
                            .expect("a closed shutter")
                            .bytes()
                    ),
                    "{rate:?} {size:?} image {index:?}"
                );
            }
        }
    }
}

#[test]
fn refuses_images_past_the_largest_index() {
    let mut view = View::new();
    assert!(set_up(&mut view), "valid values");
    for (first, count) in [(u64::MAX, 2), (u64::MAX - 3, 5)] {
        assert_eq!(view.hash(first, count), None, "{count} images from {first}");
    }
    let (mut square, mut image, rate) = direct();
    for (first, count) in [(u64::MAX, 1), (u64::MAX - 4, 5)] {
        let range = ImageRange::new(ImageIndex(first), count).expect("a valid range");
        let expected = hash_sequence(&mut square, &RenderContext::live(rate), range, &mut image)
            .expect("a closed shutter");
        assert_eq!(
            view.hash(first, count),
            Some(&expected.bytes()),
            "{count} images from {first}: up to the last"
        );
    }
}

#[test]
fn refuses_each_invalid_value_with_its_reason_and_keeps_its_square() {
    let mut view = View::new();
    assert_eq!(view.message(), "", "no message before a setup");
    assert!(set_up(&mut view), "valid values");
    let before: Vec<u32> = view.render(4).iter().map(|value| value.to_bits()).collect();
    let before_display = view.display(4).to_vec();
    let size = |width, height| SetupError::Size(VisualError::InvalidImageSize { width, height });
    let rate = |numerator, denominator| {
        SetupError::Rate(VisualError::InvalidImageRate {
            numerator,
            denominator,
        })
    };
    let cycle = |numerator, denominator| {
        SetupError::Cycle(VisualError::InvalidSeconds {
            numerator,
            denominator,
        })
    };
    for (width, height, images, side, sweep, refused) in [
        (0, 5, (24_000, 1001), 39_322, (1001, 1000), size(0, 5)),
        (7, 0, (24_000, 1001), 39_322, (1001, 1000), size(7, 0)),
        (
            16_384,
            2049,
            (24_000, 1001),
            39_322,
            (1001, 1000),
            SetupError::Size(VisualError::ImageTooLarge {
                width: 16_384,
                height: 2049,
            }),
        ),
        (7, 5, (0, 1), 39_322, (1001, 1000), rate(0, 1)),
        (7, 5, (24_000, 0), 39_322, (1001, 1000), rate(24_000, 0)),
        (
            7,
            5,
            (24_000, 1001),
            65_537,
            (1001, 1000),
            SetupError::Side(BoxError::InvalidSide(65_537)),
        ),
        (7, 5, (24_000, 1001), 39_322, (0, 1), cycle(0, 1)),
        (7, 5, (24_000, 1001), 39_322, (1, 0), cycle(1, 0)),
    ] {
        assert_eq!(
            view.setup(width, height, images, side, sweep),
            Err(refused),
            "{refused}"
        );
        assert_eq!(
            view.message(),
            refused.to_string(),
            "{refused}: its message"
        );
        let after: Vec<u32> = view.render(4).iter().map(|value| value.to_bits()).collect();
        assert_eq!(after, before, "{refused}: the square kept");
        assert_eq!(
            view.display(4),
            before_display,
            "{refused}: its display kept"
        );
    }
    assert_eq!(
        view.setup(3, 2, (60, 1), 65_536, (1, 2)),
        Ok(()),
        "another square"
    );
    assert_eq!(
        view.message(),
        "",
        "no message after a setup that succeeded"
    );
    assert_eq!(view.render_len(), 3 * 2 * 4, "replaced");
    assert_eq!(view.display_len(), 3 * 2 * 4, "its display replaced");
}

#[test]
fn says_its_errors_naming_the_argument_refused() {
    let size = VisualError::InvalidImageSize {
        width: 0,
        height: 1,
    };
    let rate = VisualError::InvalidImageRate {
        numerator: 2,
        denominator: 4,
    };
    let cycle = VisualError::InvalidSeconds {
        numerator: 0,
        denominator: 1,
    };
    let refused_side = BoxError::InvalidSide(65_537);
    for (error, field, source) in [
        (SetupError::Size(size), "width and height", size.to_string()),
        (SetupError::Rate(rate), "rate", rate.to_string()),
        (SetupError::Cycle(cycle), "cycle", cycle.to_string()),
        (
            SetupError::Side(refused_side),
            "side",
            refused_side.to_string(),
        ),
    ] {
        assert_eq!(
            error.to_string(),
            format!("{field}: {source}"),
            "the argument refused, then why"
        );
        assert_eq!(
            core::error::Error::source(&error).map(ToString::to_string),
            Some(source),
            "its source"
        );
    }
}

#[test]
fn renders_displays_and_hashes_without_the_heap() {
    let mut view = View::new();
    assert!(set_up(&mut view), "valid values");
    let ((), rendering) = heap_operations_during(|| {
        let _: usize = view.render(77).len();
    })
    .expect("the counting allocator is installed");
    assert_eq!(rendering, 0, "rendering an image");
    let ((), displaying) = heap_operations_during(|| {
        let _: usize = view.display(78).len();
    })
    .expect("the counting allocator is installed");
    assert_eq!(displaying, 0, "displaying an image");
    let ((), hashing) = heap_operations_during(|| {
        let _: bool = view.hash(5, 4).is_some();
    })
    .expect("the counting allocator is installed");
    assert_eq!(hashing, 0, "hashing a sequence");
}

#[test]
fn refuses_a_square_without_the_heap_and_keeps_every_message_whole() {
    // A refusal allocating its message would pin the heap between two images, so that the
    // next large image could not reuse the space of the last one (the module's memory then
    // grew to two images); the message lives in the view itself.
    let mut view = View::new();
    for (width, height, rate, side, cycle) in [
        (u32::MAX, u32::MAX, (60, 1), 1, (1, 1)),
        (16_384, 2049, (60, 1), 1, (1, 1)),
        (1, 1, (u32::MAX, 1), 1, (1, 1)),
        (1, 1, (60, 1), u32::MAX, (1, 1)),
        (1, 1, (60, 1), 1, (u32::MAX - 1, u32::MAX - 1)),
        (1, 1, (u32::MAX, u32::MAX), 1, (1, 1)),
    ] {
        let expected = View::new()
            .setup(width, height, rate, side, cycle)
            .expect_err("refused")
            .to_string();
        let (refused, count) =
            heap_operations_during(|| view.setup(width, height, rate, side, cycle).is_err())
                .expect("the counting allocator is installed");
        assert_eq!(
            (refused, count, view.message()),
            (true, 0, expected.as_str()),
            "{expected}"
        );
    }
}

#[test]
fn keeps_a_message_whole_or_refuses_what_does_not_fit() {
    use core::fmt::Write as _;
    let mut message = super::Message::EMPTY;
    assert_eq!(message.text(), "", "empty");
    assert_eq!(message.write_str("refused"), Ok(()), "a piece that fits");
    let written = "refused".len();
    // From a message already written to: a piece one byte too long refused, the message
    // kept; then one that fills it exactly taken; then an empty piece on the full message.
    let rest = super::MESSAGE_BYTES - written;
    assert_eq!(
        message.write_str(&"x".repeat(rest + 1)),
        Err(core::fmt::Error),
        "one byte too many after a piece"
    );
    assert_eq!(message.text(), "refused", "what was written is kept");
    assert_eq!(
        message.write_str(&"x".repeat(rest)),
        Ok(()),
        "a piece that fills it exactly"
    );
    let filled = format!("refused{}", "x".repeat(rest));
    assert_eq!(message.text(), filled, "all of it");
    assert_eq!(
        message.write_str(""),
        Ok(()),
        "an empty piece on a full message"
    );
    assert_eq!(message.text(), filled, "unchanged");
    assert_eq!(
        message.write_str("x"),
        Err(core::fmt::Error),
        "a byte on a full message"
    );
    assert_eq!(message.text(), filled, "still unchanged");
    // From an empty message: the most it holds taken, one byte more refused.
    let long = "x".repeat(super::MESSAGE_BYTES);
    let mut full = super::Message::EMPTY;
    assert_eq!(
        full.write_str(&format!("{long}x")),
        Err(core::fmt::Error),
        "one byte too many"
    );
    assert_eq!(full.text(), "", "nothing written");
    assert_eq!(full.write_str(&long), Ok(()), "exactly the most it holds");
    assert_eq!(full.text().len(), super::MESSAGE_BYTES, "all of it");
}

#[test]
fn places_the_square_as_it_renders_it() {
    let mut view = View::new();
    assert_eq!(view.placement(3), None, "no square, no placement");
    assert!(set_up(&mut view), "valid values");
    let (square, image, _) = direct();
    for index in [0, 1, 23, u64::from(u32::MAX) + 5, u64::MAX] {
        let placed = square.placement(
            Instant::of_image(direct().2, ImageIndex(index)),
            image.size(),
        );
        assert_eq!(
            view.placement(index),
            Some(&[placed.left(), placed.right(), placed.top(), placed.bottom()]),
            "image {index}"
        );
    }
    let ((), placing) = heap_operations_during(|| {
        let _: bool = view.placement(9).is_some();
    })
    .expect("the counting allocator is installed");
    assert_eq!(placing, 0, "placing without the heap");
}

#[test]
fn gives_each_shader_of_the_library_by_its_kind() {
    assert_eq!(shader(0), visual_boxes::SQUARE_WGSL, "the square's");
    assert_eq!(
        shader(1),
        visual_core::DISPLAY_WGSL,
        "the display encoding's"
    );
    for kind in [2, 3, u32::MAX] {
        assert_eq!(shader(kind), "", "kind {kind}: none");
        assert_eq!(ShaderKind::from_code(kind), None, "code {kind}: none");
    }
    assert_eq!(ShaderKind::from_code(0), Some(ShaderKind::Square));
    assert_eq!(ShaderKind::from_code(1), Some(ShaderKind::Display));
    assert_eq!(ShaderKind::Square.source(), visual_boxes::SQUARE_WGSL);
    assert_eq!(ShaderKind::Display.source(), visual_core::DISPLAY_WGSL);
}

/// An allocation that refuses every size, as a memory that holds nothing more would.
fn no_memory(
    _square: Square,
    _rate: ImageRate,
    size: ImageSize,
) -> Result<super::Prepared, VisualError> {
    Err(VisualError::OutOfMemory {
        width: size.width(),
        height: size.height(),
        of: Holding::Image,
    })
}

/// An allocation that holds sizes up to 3 × 2 pixels (six) and refuses any larger, the
/// display encoding's memory the one short, as a memory that holds the previous square
/// again but not the next would.
fn six_pixels(
    square: Square,
    rate: ImageRate,
    size: ImageSize,
) -> Result<super::Prepared, VisualError> {
    if size.pixels() > 6 {
        return Err(VisualError::OutOfMemory {
            width: size.width(),
            height: size.height(),
            of: Holding::DisplayEncoding,
        });
    }
    super::Prepared::try_new(square, rate, size)
}

/// What a view shows of its square at image 1: its placement, the hash of that image and
/// the bits of its render, to tell a square kept from another.
fn shown_at_one(view: &mut View) -> (Option<[u32; 4]>, Option<[u8; 32]>, Vec<u32>) {
    (
        view.placement(1).copied(),
        view.hash(1, 1).copied(),
        view.render(1).iter().map(|value| value.to_bits()).collect(),
    )
}

#[test]
fn refuses_a_square_its_memory_cannot_hold_and_keeps_the_one_it_had_if_it_can() {
    let mut view = View::new();
    assert_eq!(view.setup(3, 2, (60, 1), 65_536, (1, 2)), Ok(()));
    let before = shown_at_one(&mut view);
    let refused = SetupError::Size(VisualError::OutOfMemory {
        width: 4,
        height: 2,
        of: Holding::DisplayEncoding,
    });
    // Another rate, side and cycle refused: the square kept is the one it had, not the one
    // refused at the size it had.
    assert_eq!(
        view.setup_with(4, 2, (24, 1), 30_000, (3, 4), six_pixels),
        Err(refused)
    );
    assert_eq!(
        (view.message(), view.render_len(), view.display_len()),
        (
            "width and height: the display encoding of image 4x2 does not fit in this machine's memory: 32 bytes are needed",
            3 * 2 * 4,
            3 * 2 * 4
        ),
        "the square it had, set up again in the memory freed"
    );
    let after = shown_at_one(&mut view);
    assert!(
        before.0.is_some() && before.1.is_some() && !before.2.is_empty(),
        "a square shown: {before:?}"
    );
    assert_eq!(after, before, "the same placement, hash and render bits");
}

#[test]
fn holds_no_square_when_its_memory_cannot_even_hold_the_one_it_had() {
    let mut view = View::new();
    assert_eq!(view.setup(3, 2, (60, 1), 65_536, (1, 2)), Ok(()));
    let refused = SetupError::Size(VisualError::OutOfMemory {
        width: 4,
        height: 2,
        of: Holding::Image,
    });
    assert_eq!(
        view.setup_with(4, 2, (60, 1), 65_536, (1, 2), no_memory),
        Err(refused)
    );
    assert_eq!(
        (view.message(), view.render_len(), view.display_len()),
        (
            "width and height: image 4x2 does not fit in this machine's memory: 128 bytes are needed",
            0,
            0
        ),
        "no square"
    );
    assert_eq!((view.render(1).len(), view.display(1).len()), (0, 0));
    assert_eq!(view.placement(1), None);
    assert_eq!(view.hash(1, 1), None);
    // A setup the memory holds sets a square up again.
    assert_eq!(view.setup(3, 2, (60, 1), 65_536, (1, 2)), Ok(()));
    assert_eq!(view.render_len(), 3 * 2 * 4);
}

#[test]
fn refuses_a_first_square_its_memory_cannot_hold_and_holds_none() {
    let mut view = View::new();
    assert_eq!(
        view.setup_with(3, 2, (60, 1), 65_536, (1, 2), no_memory),
        Err(SetupError::Size(VisualError::OutOfMemory {
            width: 3,
            height: 2,
            of: Holding::Image,
        }))
    );
    assert_eq!(
        (view.render_len(), view.message()),
        (
            0,
            "width and height: image 3x2 does not fit in this machine's memory: 96 bytes are needed"
        )
    );
}

/// An allocation refused for `of`, as a memory that cannot hold it would refuse it.
const fn refused(size: ImageSize, of: Holding) -> VisualError {
    VisualError::OutOfMemory {
        width: size.width(),
        height: size.height(),
        of,
    }
}

#[test]
fn sets_up_a_square_only_when_both_its_images_are_allocated() {
    let square = || direct().0;
    let size = ImageSize::new(3, 2).expect("a valid size");
    let no_image = |asked| Err(refused(asked, Holding::Image));
    let no_display = |asked| Err(refused(asked, Holding::DisplayEncoding));
    assert_eq!(
        super::Prepared::try_new_with(square(), direct().2, size, no_image, no_display).map(|_| ()),
        Err(refused(size, Holding::Image)),
        "the image first"
    );
    assert_eq!(
        super::Prepared::try_new_with(square(), direct().2, size, Image::try_new, no_display)
            .map(|_| ()),
        Err(refused(size, Holding::DisplayEncoding)),
        "then its display encoding"
    );
    assert_eq!(
        super::Prepared::try_new_with(
            square(),
            direct().2,
            size,
            Image::try_new,
            DisplayImage::try_new
        )
        .map(|shown| (shown.image.size(), shown.display.size())),
        Ok((size, size)),
        "both, of its size"
    );
}

/// The terms of a setup, as [`View::setup`] takes them: width and height, rate, side, cycle.
type Terms = ((u32, u32), (u32, u32), u32, (u32, u32));

/// Sets `view` up with `terms`, whether the setup succeeds.
fn set_up_with(view: &mut View, terms: Terms) -> bool {
    let ((width, height), rate, side, cycle) = terms;
    view.setup(width, height, rate, side, cycle).is_ok()
}

/// Renders image `index` live on `view`, under its current setup, and returns the setup's
/// number and the bits rendered: what a host holds until the image reaches the screen.
fn render_live(view: &mut View, index: u64) -> (u64, Vec<u32>) {
    let setup = view.log().last_setup().number();
    let bits = view
        .render(index)
        .iter()
        .map(|value| value.to_bits())
        .collect();
    (setup, bits)
}

/// Shows each of `indices` live on `view` (rendered, then logged as shown, under the setup
/// current when it was rendered) and returns the bits of each image shown, in order.
fn show_live(view: &mut View, indices: &[u64]) -> Vec<Vec<u32>> {
    indices
        .iter()
        .map(|&index| {
            let (setup, bits) = render_live(view, index);
            view.log_shown(setup, index);
            bits
        })
        .collect()
}

/// Renders every image of `view`'s log offline, each with a fresh square of the terms of its
/// setup, `setups[n - 1]` for setup `n` (rate aside, which the log's context gives), and returns
/// the bits of each, in order; a gap of the log gives no bits, which no image is.
fn replay(view: &View, setups: &[Terms]) -> Vec<Vec<u32>> {
    view.log()
        .images()
        .map(|item| {
            let Shown::Image(shown) = item else {
                return Vec::new();
            };
            let ((width, height), _, side, cycle) = *usize::try_from(shown.setup().number())
                .ok()
                .and_then(|after| after.checked_sub(1))
                .and_then(|slot| setups.get(slot))
                .expect("a setup logged");
            let cycle = Seconds::new(cycle.0, cycle.1).expect("a valid cycle");
            let mut square = Square::new(side, cycle).expect("a valid side");
            let image_size = ImageSize::new(width, height).expect("a valid size");
            let mut image = Image::try_new(image_size).expect("room for the image");
            square.render(shown.at(), &shown.context(), &mut image);
            image.values().iter().map(|value| value.to_bits()).collect()
        })
        .collect()
}

/// What the log of a session must give back, computed from the session alone, not from the
/// log: for each image shown, its setup's number, that setup's live context and the image's
/// instant at that setup's rate.
fn expected_shown(setups: &[Terms], shown: &[(u64, u64)]) -> Vec<Mark> {
    shown
        .iter()
        .map(|&(setup, index)| {
            let (_, (numerator, denominator), _, _) = *usize::try_from(setup)
                .ok()
                .and_then(|after| after.checked_sub(1))
                .and_then(|slot| setups.get(slot))
                .expect("a setup made");
            let rate = ImageRate::new(numerator, denominator).expect("a valid rate");
            Ok((
                setup,
                RenderContext::live(rate),
                Instant::of_image(rate, ImageIndex(index)),
            ))
        })
        .collect()
}

/// An image of a log as its setup's number, its context and its instant, or a gap as its count.
type Mark = Result<(u64, RenderContext, Instant), u64>;

/// Each image of `log` and each gap, in order, as [`Mark`]s, at most `most` of them: a test
/// reads one more than it expects, so that a log that gives too many, or never ends, fails it in
/// a bounded time.
fn triples(log: &ShownLog, most: usize) -> Vec<Mark> {
    log.images()
        .take(most)
        .map(|item| match item {
            Shown::Image(shown) => Ok((shown.setup().number(), shown.context(), shown.at())),
            Shown::Lost(lost) => Err(lost),
        })
        .collect()
}

#[test]
fn replays_a_live_session_from_its_log_bit_for_bit() {
    let mut view = View::new();
    let first: Terms = ((7, 5), (24_000, 1001), 39_322, (1001, 1000));
    let faster: Terms = ((7, 5), (60, 1), 39_322, (1001, 1000));
    let other: Terms = ((9, 4), (60, 1), 1000, (7, 3));
    // Before any setup, an image shown is of no setup the log holds: counted lost.
    view.log_shown(view.log().last_setup().number(), 3);
    assert_eq!(
        (view.log().runs().len(), view.log().lost()),
        (0, 1),
        "no setup, nothing logged"
    );
    assert!(set_up_with(&mut view, first), "valid values");
    // A stretch, a dropped image, a held one, a seek back, the last index.
    let mut live = show_live(&mut view, &[10, 11, 12, 14, 14, 2, u64::MAX]);
    // The held image is the same image, logged once.
    let held = live.remove(4);
    assert_eq!(live.get(3), Some(&held), "a held image, the same bits");
    // The same square at another rate: its images are other instants. Image 15 is rendered
    // before the setup and reaches the screen after it, under the setup that rendered it.
    let (ahead, bits) = render_live(&mut view, 15);
    assert!(set_up_with(&mut view, faster), "valid values");
    view.log_shown(ahead, 15);
    live.push(bits);
    live.extend(show_live(&mut view, &[13, 14, 0]));
    // Another side, size and cycle at the same rate, from the image that follows: a run of
    // its own.
    assert!(set_up_with(&mut view, other), "valid values");
    live.extend(show_live(&mut view, &[1, 2]));
    // A refused setup keeps the square and its setup's number.
    assert_eq!(
        view.setup(0, 4, (60, 1), 1000, (7, 3)),
        Err(SetupError::Size(VisualError::InvalidImageSize {
            width: 0,
            height: 4
        })),
        "no width"
    );
    live.extend(show_live(&mut view, &[3]));
    let runs: Vec<(u64, u64, u64)> = view
        .log()
        .runs()
        .iter()
        .map(|run| (run.setup().number(), run.first().0, run.last().0))
        .collect();
    assert_eq!(
        runs,
        vec![
            (1, 10, 12),
            (1, 14, 14),
            (1, 2, 2),
            (1, u64::MAX, u64::MAX),
            (1, 15, 15),
            (2, 13, 14),
            (2, 0, 0),
            (3, 1, 3)
        ],
        "a run per stretch and per setup, a held image logged once, the image rendered ahead \
         under its own"
    );
    let shown = [
        (1, 10),
        (1, 11),
        (1, 12),
        (1, 14),
        (1, 2),
        (1, u64::MAX),
        (1, 15),
        (2, 13),
        (2, 14),
        (2, 0),
        (3, 1),
        (3, 2),
        (3, 3),
    ];
    let setups = [first, faster, other];
    // The image of no setup, a gap before the first run.
    let mut expected = vec![Err(1)];
    expected.extend(expected_shown(&setups, &shown));
    let most = expected.len().checked_add(1).expect("a short session");
    assert_eq!(
        triples(view.log(), most),
        expected,
        "the gap, then each image's setup, context and instant"
    );
    assert_eq!(view.log().lost(), 1, "only the image of no setup lost");
    let mut again = vec![Vec::new()];
    again.extend(live);
    assert_eq!(
        replay(&view, &setups),
        again,
        "no bits for the gap, then the images shown, again"
    );
}

/// Adds image `index` of `setup`, shown with `bits`, to what a session showed, `shown` and
/// `live`, unless it is held (the image shown last, under the same setup), which a log gives
/// once: the session's own rule, written apart from the log's.
fn shown_once(
    shown: &mut Vec<(u64, u64)>,
    live: &mut Vec<Vec<u32>>,
    image: (u64, u64),
    bits: Vec<u32>,
) {
    if shown.last() != Some(&image) {
        shown.push(image);
        live.push(bits);
    }
}

/// One setup of a drawn session and what it shows: its terms, whether an image of the setup
/// before it is rendered ahead and shown after it (and which), then stretches of consecutive
/// images, each from its start, its length, and how many times its last image is held.
type Segment = (Terms, Option<u64>, Vec<(u64, u64, u64)>);

#[test]
fn replays_any_session_from_its_log_bit_for_bit() {
    use visual_testkit::generate::{rate_terms, seconds_terms, side, small_size, u64_edges};
    use visual_testkit::proptest::collection::vec as drawn_vec;
    use visual_testkit::proptest::option::of;
    // Setups of any small size, rate, side and cycle (a cycle that is no whole number of
    // images, so that no two images of a stretch are the same bits by construction), each
    // showing stretches from any start, the edges of the index range often, with holds.
    let segment = (
        (small_size(), rate_terms(), side(), seconds_terms()),
        of(u64_edges()),
        drawn_vec((u64_edges(), 1_u64..=6, 0_u64..=2), 1..=4),
    );
    let session = drawn_vec(segment, 1..=4);
    let found = visual_testkit::runner::runner(256).run(&session, |segments: Vec<Segment>| {
        let mut view = View::new();
        let mut setups: Vec<Terms> = Vec::new();
        let mut live: Vec<Vec<u32>> = Vec::new();
        let mut shown: Vec<(u64, u64)> = Vec::new();
        for (terms, ahead, stretches) in segments {
            let before = view.log().last_setup().number();
            let rendered_ahead = ahead
                .filter(|_| before > 0)
                .map(|index| (index, render_live(&mut view, index)));
            visual_testkit::proptest::prop_assert!(set_up_with(&mut view, terms), "valid values");
            setups.push(terms);
            if let Some((index, (setup, bits))) = rendered_ahead {
                view.log_shown(setup, index);
                shown_once(&mut shown, &mut live, (setup, index), bits);
            }
            let setup = view.log().last_setup().number();
            for (start, length, holds) in stretches {
                let last = start.saturating_add(length.saturating_sub(1));
                let indices: Vec<u64> = (start..=last).chain((0..holds).map(|_| last)).collect();
                let bits = show_live(&mut view, &indices);
                for (&index, image) in indices.iter().zip(bits) {
                    shown_once(&mut shown, &mut live, (setup, index), image);
                }
            }
        }
        // The log is read first, bounded by the session drawn, so that a log that never ends
        // fails here rather than in the replay.
        let expected = expected_shown(&setups, &shown);
        let most = expected.len().checked_add(1).expect("a short session");
        visual_testkit::proptest::prop_assert_eq!(triples(view.log(), most), expected);
        visual_testkit::proptest::prop_assert_eq!(view.log().lost(), 0);
        visual_testkit::proptest::prop_assert_eq!(replay(&view, &setups), live);
        Ok(())
    });
    assert_eq!(found, Ok(()), "{found:?}");
}

#[test]
fn logs_a_shown_image_without_the_heap_while_it_follows_the_last() {
    let mut view = View::new();
    assert!(set_up(&mut view), "valid values");
    view.log_shown(1, 40);
    let ((), operations) = heap_operations_during(|| {
        for index in 41..=100 {
            view.log_shown(1, index);
        }
    })
    .expect("the counting allocator is installed");
    assert_eq!(operations, 0, "sixty images shown in turn");
}

#[test]
fn logs_a_run_start_on_the_heap_only_without_room() {
    let mut view = View::new();
    assert!(set_up(&mut view), "valid values");
    // Every other image: each starts a run, the first in a log with no room yet.
    let operations: Vec<usize> = (0..64_u64)
        .map(|run| {
            let index = run.checked_mul(2).expect("a small index");
            let ((), operations) = heap_operations_during(|| view.log_shown(1, index))
                .expect("the counting allocator is installed");
            operations
        })
        .collect();
    assert_eq!(
        operations.first(),
        Some(&1),
        "the first run, one reservation"
    );
    let reserved: Vec<&usize> = operations.iter().filter(|&&count| count > 1).collect();
    assert_eq!(
        reserved,
        Vec::<&usize>::new(),
        "at most one reservation a start"
    );
    let grown = operations
        .iter()
        .skip(1)
        .filter(|&&count| count == 1)
        .count();
    let free = operations.iter().filter(|&&count| count == 0).count();
    assert!(
        grown > 0,
        "the log grows when its room is full: {operations:?}"
    );
    assert!(
        free > grown,
        "most runs start in room already reserved: {operations:?}"
    );
    assert_eq!(view.log().runs().len(), 64, "every run logged");
}

#[test]
fn drains_its_log_and_logs_a_steady_drop_without_the_heap() {
    // A used view (it rendered and logged before) drains its log: the runs in order, then
    // every other image at 60 Hz for an hour, drained each second, in the room the first
    // second reserved, so that a host bounds the log's runs through the view alone (the
    // setups' contexts stay, one per setup).
    let mut view = View::new();
    assert!(set_up(&mut view), "valid values");
    assert!(!view.render(3).is_empty(), "a render first");
    for index in [0_u64, 1, 5, 9] {
        view.log_shown(1, index);
    }
    let runs: Vec<(u64, u64, u64)> = view
        .drain_log()
        .map(|run| (run.setup().number(), run.first().0, run.last().0))
        .collect();
    assert_eq!(runs, vec![(1, 0, 1), (1, 5, 5), (1, 9, 9)], "in order");
    assert_eq!(view.log().runs(), &[], "drained");
    let mut index = 10_u64;
    let mut second = |host: &mut View| {
        for _ in 0..60_u32 {
            host.log_shown(1, index);
            index = index.checked_add(2).expect("an hour of images");
        }
        host.drain_log().count()
    };
    assert_eq!(second(&mut view), 60, "the first second's runs");
    let (drained, operations) =
        heap_operations_during(|| (1..3600_u32).map(|_| second(&mut view)).sum::<usize>())
            .expect("the counting allocator is installed");
    assert_eq!(drained, 60 * 3599, "every later second's runs");
    assert_eq!(operations, 0, "logged and drained without the heap");
}
