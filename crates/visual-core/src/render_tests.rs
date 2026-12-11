//! Tests of `render.rs`.

extern crate alloc;

use alloc::vec::Vec;
use core::convert::Infallible;
use core::ops::ControlFlow;

use super::{render_live_sequence, render_sequence};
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
                ControlFlow::<Infallible>::Continue(())
            },
        );
        assert_eq!(rendered, Ok(ControlFlow::Continue(())), "rendered");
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
            ControlFlow::<Infallible>::Continue(())
        },
    );
    assert_eq!(rendered, Ok(ControlFlow::Continue(())), "rendered");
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
            ControlFlow::<Infallible>::Continue(())
        },
    );
    assert_eq!(rendered, Ok(ControlFlow::Continue(())), "rendered");
    assert_eq!(
        seen,
        [u64::MAX - 1, u64::MAX],
        "each index once, the last included"
    );
}

#[test]
fn refuses_what_its_context_does_not_admit_before_any_image() {
    // The context's own admission (`RenderContext::admits`), the one check every entry that
    // takes a context runs: a box that renders its instant alone under an open shutter.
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
            |_, _| {
                seen = seen.saturating_add(1);
                ControlFlow::<Infallible>::Continue(())
            },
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

#[test]
fn stops_at_the_first_break_and_renders_nothing_after_it() {
    // One closure, so one instantiation, that both continues and breaks: images 0 and 1 go on,
    // image 2 stops the sequence with its index; images 3 and 4 are never rendered, so the image
    // still holds image 2's instant.
    let mut image =
        Image::try_new(ImageSize::new(1, 1).expect("a valid size")).expect("room for the image");
    let mut seen = Vec::new();
    let rendered = render_sequence(
        &mut Counter,
        &per_second(),
        ImageRange::new(ImageIndex(0), 5).expect("a valid range"),
        &mut image,
        |index, _| {
            seen.push(index.0);
            if index.0 == 2 {
                ControlFlow::Break(index)
            } else {
                ControlFlow::Continue(())
            }
        },
    );
    assert_eq!(rendered, Ok(ControlFlow::Break(ImageIndex(2))), "its break");
    assert_eq!(seen, [0, 1, 2], "each image up to the break, none after");
    assert_eq!(
        image.values().first().map(|value| value.to_bits()),
        Some(2.0_f32.to_bits()),
        "the last image rendered is image 2"
    );
}

/// The indices handed and both terms of each image's instant, as [`Counter`] writes them, for
/// the sequence `render` gives, and how it ended.
type Handed = (Vec<(u64, Option<(u32, u32)>)>, ControlFlow<u64>);

/// What a sequence hands, read from [`Counter`]'s images: stops after `stop` images.
fn handed(
    stop: usize,
    render: impl FnOnce(&mut dyn FnMut(ImageIndex, &Image) -> ControlFlow<u64>) -> ControlFlow<u64>,
) -> Handed {
    let mut seen = Vec::new();
    let ended = render(&mut |index, rendered| {
        let terms = rendered.values();
        seen.push((
            index.0,
            terms
                .first()
                .zip(terms.get(1))
                .map(|(top, bottom)| (top.to_bits(), bottom.to_bits())),
        ));
        if seen.len() == stop {
            ControlFlow::Break(index.0)
        } else {
            ControlFlow::Continue(())
        }
    });
    (seen, ended)
}

#[test]
fn a_live_sequence_renders_as_the_checked_one_in_the_live_context() {
    // Every rate and index of the matrix, two images from each index that has a next one, one
    // from the last; each sequence also stopped after its first image: the same images, the same
    // instants and the same end as the checked sequence in the rate's live context, which admits
    // every box (`RenderContext::admits`).
    let mut image =
        Image::try_new(ImageSize::new(1, 1).expect("a valid size")).expect("room for the image");
    let mut compared = 0_u32;
    for &(top, bottom) in &visual_testkit::matrix::IMAGE_RATES {
        let rate = ImageRate::new(top, bottom).expect("a valid rate");
        for &first in &visual_testkit::matrix::IMAGE_INDICES {
            let count = if first == u64::MAX { 1 } else { 2 };
            let range = ImageRange::new(ImageIndex(first), count).expect("a valid range");
            for stop in [1, 3] {
                let live = handed(stop, |each| {
                    render_live_sequence(&mut Counter, rate, range, &mut image, each)
                });
                let checked = handed(stop, |each| {
                    render_sequence(
                        &mut Counter,
                        &RenderContext::live(rate),
                        range,
                        &mut image,
                        each,
                    )
                    .expect("a closed shutter admits every box")
                });
                assert_eq!(live, checked, "from {first} at {top}/{bottom}, stop {stop}");
                assert_eq!(
                    live.1,
                    if stop == 1 {
                        ControlFlow::Break(first)
                    } else {
                        ControlFlow::Continue(())
                    },
                    "its end"
                );
                compared += 1;
            }
        }
    }
    assert_eq!(compared, 7 * 6 * 2, "every rate and index of the matrix");
}
