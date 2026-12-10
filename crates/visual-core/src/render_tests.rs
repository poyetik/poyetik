//! Tests of `render.rs`.

extern crate alloc;

use alloc::vec::Vec;

use super::render_sequence;
use crate::{
    Image, ImageIndex, ImageRange, ImageRate, ImageSize, Instant, RenderContext, Shutter,
    VisualBox, VisualError,
};

/// Writes its instant's numerator in the first channel of every pixel and its denominator in the
/// others, to show which instant was rendered, both terms of it.
#[derive(Debug)]
struct Counter;

impl VisualBox for Counter {
    fn render(&mut self, at: Instant, _context: &RenderContext, output: &mut Image) {
        let numerator = f32::from(u16::try_from(at.numerator()).unwrap_or(u16::MAX));
        let denominator = f32::from(u16::try_from(at.denominator()).unwrap_or(u16::MAX));
        for row in output.rows_mut() {
            for pixel in row.as_chunks_mut::<{ Image::CHANNELS }>().0 {
                *pixel = [numerator, denominator, denominator, denominator];
            }
        }
    }
}

/// The context of one image a second, its shutter closed: image `n` is the instant `n`.
fn per_second() -> RenderContext {
    RenderContext::live(ImageRate::new(1, 1).expect("a valid rate"))
}

#[test]
fn renders_each_image_at_its_instant_in_order_from_the_first() {
    let mut image =
        Image::try_new(ImageSize::new(2, 1).expect("a valid size")).expect("room for the image");
    let three: Vec<(u64, Option<u32>)> = [5_u16, 6, 7]
        .iter()
        .map(|&index| (u64::from(index), Some(f32::from(index).to_bits())))
        .collect();
    for (count, expected) in [(3, three), (0, Vec::new())] {
        let mut seen = Vec::new();
        let rendered = render_sequence(
            &mut Counter,
            &per_second(),
            ImageRange::new(ImageIndex(5), count).expect("a valid range"),
            &mut image,
            |index, rendered| {
                seen.push((
                    index.0,
                    rendered.values().first().map(|value| value.to_bits()),
                ));
            },
        );
        assert_eq!(rendered, Ok(()), "rendered");
        assert_eq!(
            seen, expected,
            "{count} images from 5, each rendered at its instant before it is handed"
        );
    }
}

#[test]
fn renders_each_image_at_its_rate_s_instant() {
    let mut image =
        Image::try_new(ImageSize::new(1, 1).expect("a valid size")).expect("room for the image");
    let context = RenderContext::live(ImageRate::new(30_000, 1001).expect("a valid rate"));
    let mut seen = Vec::new();
    let rendered = render_sequence(
        &mut Counter,
        &context,
        ImageRange::new(ImageIndex(0), 4).expect("a valid range"),
        &mut image,
        |_, rendered| {
            let terms = rendered.values().get(..2).map(|terms| {
                terms
                    .iter()
                    .map(|value| value.to_bits())
                    .collect::<Vec<u32>>()
            });
            seen.push(terms);
        },
    );
    assert_eq!(rendered, Ok(()), "rendered");
    // Instants 0, 1001/30000, 1001/15000 and 1001/10000, reduced: both terms of each.
    let expected: Vec<Option<Vec<u32>>> = [
        (0_u16, 1_u16),
        (1001, 30_000),
        (1001, 15_000),
        (1001, 10_000),
    ]
    .iter()
    .map(|&(numerator, denominator)| {
        Some(alloc::vec![
            f32::from(numerator).to_bits(),
            f32::from(denominator).to_bits()
        ])
    })
    .collect();
    assert_eq!(seen, expected, "each image's own instant");
}

#[test]
fn renders_the_last_index_once() {
    let mut image =
        Image::try_new(ImageSize::new(1, 1).expect("a valid size")).expect("room for the image");
    let mut seen = Vec::new();
    let rendered = render_sequence(
        &mut Counter,
        &per_second(),
        ImageRange::new(ImageIndex(u64::MAX - 1), 2).expect("a valid range"),
        &mut image,
        |index, _| {
            seen.push(index.0);
        },
    );
    assert_eq!(rendered, Ok(()), "rendered");
    assert_eq!(
        seen,
        [u64::MAX - 1, u64::MAX],
        "each index once, the last included"
    );
}

#[test]
fn an_open_shutter_refuses_a_box_that_renders_its_instant_alone_before_any_image() {
    let mut image =
        Image::try_new(ImageSize::new(2, 1).expect("a valid size")).expect("room for the image");
    // Every open shutter of the matrix, and the smallest open one, 1/(2³² − 1).
    let open = visual_testkit::matrix::shutters()
        .into_iter()
        .filter(|shutter| !shutter.is_closed())
        .map(|shutter| (shutter.numerator(), shutter.denominator()))
        .chain([(1, u32::MAX)]);
    for (numerator, denominator) in open {
        let shutter = Shutter::new(numerator, denominator).expect("a valid shutter");
        let context = RenderContext::new(ImageRate::new(24, 1).expect("a valid rate"), shutter);
        for row in image.rows_mut() {
            row.fill(0.25);
        }
        let mut seen = 0_u32;
        let rendered = render_sequence(
            &mut Counter,
            &context,
            ImageRange::new(ImageIndex(0), 3).expect("a valid range"),
            &mut image,
            |_, _| seen = seen.saturating_add(1),
        );
        assert_eq!(
            rendered,
            Err(VisualError::PointUnderOpenShutter {
                numerator,
                denominator
            }),
            "{numerator}/{denominator}"
        );
        assert_eq!(seen, 0, "no image rendered: {numerator}/{denominator}");
        assert!(
            image
                .values()
                .iter()
                .all(|&value| value.to_bits() == 0.25_f32.to_bits()),
            "the image untouched: {numerator}/{denominator}"
        );
    }
}
