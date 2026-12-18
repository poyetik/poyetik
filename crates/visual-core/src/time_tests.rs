//! Tests of `time.rs`: instants are exact, reduced and bounded, every image of every rate is one,
//! and they order by value; shutters are exact fractions of [0, 1]; a render context holds its rate
//! and shutter, names the instant of each of its images and admits a box that renders its instant
//! alone only with its shutter closed; a box's temporal support is a point by default.

extern crate alloc;

use alloc::format;
use alloc::string::ToString as _;

use super::{Instant, RenderContext, Shutter, gcd_wide};
use crate::{Image, ImageIndex, ImageRate, VisualBox, VisualError};
use visual_testkit::proptest::prelude::prop_assert_eq;

/// The largest numerator an instant accepts: 2⁹⁶ − 1.
const LARGEST: u128 = (1 << 96) - 1;

#[test]
fn an_instant_is_an_exact_reduced_fraction_of_seconds() {
    for (numerator, denominator) in [
        (0, 1),
        (1, 1),
        (1001, 30_000),
        (7, 3),
        (LARGEST, 1),
        (1, u32::MAX),
    ] {
        let at = Instant::new(numerator, denominator).expect("a valid instant");
        assert_eq!(
            (at.numerator(), at.denominator()),
            (numerator, denominator),
            "{numerator}/{denominator}"
        );
        assert_eq!(
            at.nonzero_denominator().get(),
            denominator,
            "its divisor needs no check"
        );
    }
}

#[test]
fn an_instant_that_is_not_reduced_bounded_or_whole_is_refused() {
    for (numerator, denominator) in [
        (0, 0),
        (1, 0),
        (0, 2),
        (2, 4),
        (3003, 30_000),
        (1_u128 << 96_u32, 1),
        (u128::MAX, 1),
        (LARGEST + 1, 3),
    ] {
        assert_eq!(
            Instant::new(numerator, denominator),
            Err(VisualError::InvalidInstant {
                numerator,
                denominator
            }),
            "{numerator}/{denominator}"
        );
    }
}

#[test]
fn the_reach_common_to_every_denominator_is_computed_from_the_bounds() {
    // `Instant`'s doc: at every denominator, every reduced fraction of seconds up to
    // (`NUMERATOR_BOUND` − 1) / (2³² − 1) is an instant, and that quotient is exact,
    // 2⁶⁴ + 2³² + 1 (2⁹⁶ − 1 = (2³² − 1)(2⁶⁴ + 2³² + 1)), the right side typed apart.
    let largest = Instant::NUMERATOR_BOUND - 1;
    let widest = u128::from(u32::MAX);
    let reach = (1_u128 << 64_u32) + (1_u128 << 32_u32) + 1;
    assert_eq!(largest % widest, 0, "the quotient is exact");
    assert_eq!(largest / widest, reach, "the reach");
    // Its edges: the reach itself is an instant; the largest instant over the widest
    // denominator lies just below it, and the next numerator over it is refused.
    assert!(Instant::new(reach, 1).is_ok(), "the reach, over 1");
    assert!(
        Instant::new(largest - 1, u32::MAX).is_ok(),
        "the largest instant over 2³² − 1"
    );
    assert_eq!(
        Instant::new(largest + 1, u32::MAX),
        Err(VisualError::InvalidInstant {
            numerator: largest + 1,
            denominator: u32::MAX,
        }),
        "past the bound over 2³² − 1"
    );
}

#[test]
fn an_invalid_instant_says_why_on_one_line() {
    let error = Instant::new(2, 4).expect_err("not reduced");
    assert_eq!(
        error.to_string(),
        "invalid instant 2/4 s: the fraction must be reduced, its denominator nonzero and its numerator below 2^96",
        "its line"
    );
}

#[test]
fn zero_is_the_first_instant() {
    assert_eq!(Instant::ZERO, Instant::new(0, 1).expect("zero"), "0/1");
    assert_eq!(
        Instant::of_image(rate(24_000, 1001), ImageIndex(0)),
        Instant::ZERO,
        "image 0 of any rate"
    );
}

/// The rate `numerator / denominator`.
fn rate(numerator: u32, denominator: u32) -> ImageRate {
    ImageRate::new(numerator, denominator).expect("a valid rate")
}

#[test]
fn image_n_is_the_instant_n_times_its_period_exactly() {
    let cases = [
        ((30_000, 1001), 3, (1001, 10_000)),
        ((24, 1), 48, (2, 1)),
        ((1000, 1), 1, (1, 1000)),
        ((60, 1), 7, (7, 60)),
        ((1, 1), u64::MAX, (u128::from(u64::MAX), 1)),
        (
            (u32::MAX, u32::MAX - 1),
            1,
            (u128::from(u32::MAX - 1), u32::MAX),
        ),
    ];
    for ((top, bottom), index, (numerator, denominator)) in cases {
        let at = Instant::of_image(rate(top, bottom), ImageIndex(index));
        assert_eq!(
            (at.numerator(), at.denominator()),
            (numerator, denominator),
            "image {index} at {top}/{bottom}"
        );
    }
}

#[test]
fn every_image_of_every_rate_is_an_instant_the_last_one_included() {
    // The largest numerator of any image: index 2⁶⁴ − 2 at the rate (2³² − 1)/(2³² − 2), the
    // index and the rate's numerator sharing no factor (the last index, 2⁶⁴ − 1, shares
    // 2³² − 1 with it, and reduces to a 64-bit numerator): (2⁶⁴ − 2)(2³² − 2), above 2⁹⁵, over
    // 2³² − 1, computed apart.
    let largest = Instant::of_image(rate(u32::MAX, u32::MAX - 1), ImageIndex(u64::MAX - 1));
    let expected = u128::from(u64::MAX - 1) * u128::from(u32::MAX - 1);
    assert_eq!(
        (largest.numerator(), largest.denominator()),
        (expected, u32::MAX),
        "the largest numerator of an image"
    );
    assert!(expected > 1_u128 << 95_u32, "above 2⁹⁵: {expected}");
    assert_eq!(
        Instant::new(expected, u32::MAX),
        Ok(largest),
        "a valid instant"
    );
    // The last index at the largest rate period, the fastest rate and the slowest.
    for (top, bottom) in [(u32::MAX, u32::MAX - 1), (1000, 1), (1, 1)] {
        let at = Instant::of_image(rate(top, bottom), ImageIndex(u64::MAX));
        assert!(
            at.numerator() <= LARGEST,
            "{top}/{bottom}: {}",
            at.numerator()
        );
        assert_eq!(
            Instant::new(at.numerator(), at.denominator()),
            Ok(at),
            "a valid instant"
        );
    }
}

/// Asserts that image `first` at `rate` is its exact value, reduced and in range, and that it
/// orders against image `second` as the indices do.
fn assert_exact_and_ordered(rate: ImageRate, first: u64, second: u64) {
    let one = Instant::of_image(rate, ImageIndex(first));
    let other = Instant::of_image(rate, ImageIndex(second));
    // The exact value: index × denominator / numerator, compared by cross-multiplication; below
    // 2⁹⁶ × 2³² on each side, so neither product overflows.
    let exact = u128::from(first)
        .checked_mul(u128::from(rate.denominator()))
        .expect("below 2^96");
    assert_eq!(
        one.numerator()
            .checked_mul(u128::from(rate.numerator()))
            .expect("below 2^128"),
        exact
            .checked_mul(u128::from(one.denominator()))
            .expect("below 2^128"),
        "image {first} at {rate:?}"
    );
    assert_eq!(
        gcd_wide(one.numerator(), u128::from(one.denominator())),
        1,
        "image {first} at {rate:?}: reduced"
    );
    assert_eq!(
        one.cmp(&other),
        first.cmp(&second),
        "images {first} and {second} at {rate:?}"
    );
    assert!(one.numerator() <= LARGEST, "image {first} at {rate:?}");
}

#[test]
fn instants_of_any_images_and_rates_are_exact_and_order_by_value() {
    // Every rate the generator draws is valid, so every case is checked; the edges of the
    // indices (0, 1, the largest) come often, and a pair of equal indices among them, so that an
    // order that never answers `Equal` fails.
    use visual_testkit::generate::{rate_terms, u64_edges};
    let mut runner = visual_testkit::runner::runner(512);
    let found = runner.run(
        &(rate_terms(), u64_edges(), u64_edges()),
        |((numerator, denominator), first, second)| {
            let rate = ImageRate::new(numerator, denominator).expect("a valid rate");
            assert_exact_and_ordered(rate, first, second);
            assert_exact_and_ordered(rate, first, first);
            Ok(())
        },
    );
    assert_eq!(
        found.map_err(|error| format!("{error}")),
        Ok(()),
        "exact instants"
    );
}

#[test]
fn instants_of_the_matrix_are_exact_and_order_by_value() {
    // Every rate of the matrix crossed with every pair of its indices, equal pairs included; the
    // rates built here from their terms, since this crate's tests see the testkit's own copy of
    // its types.
    let mut checked = 0_usize;
    for (numerator, denominator) in visual_testkit::matrix::IMAGE_RATES {
        let rate = ImageRate::new(numerator, denominator).expect("a valid rate");
        for first in visual_testkit::matrix::IMAGE_INDICES {
            for second in visual_testkit::matrix::IMAGE_INDICES {
                assert_exact_and_ordered(rate, first, second);
                checked += 1;
            }
        }
    }
    // Counted from the matrix's lists, never retyped, so that a pass skipped fails here.
    let indices = visual_testkit::matrix::IMAGE_INDICES.len();
    assert_eq!(
        Some(checked),
        visual_testkit::matrix::IMAGE_RATES
            .len()
            .checked_mul(indices)
            .and_then(|pairs| pairs.checked_mul(indices)),
        "every rate and pair of the matrix"
    );
}

#[test]
fn instants_order_by_value_across_denominators() {
    let at = |numerator, denominator| Instant::new(numerator, denominator).expect("an instant");
    assert!(at(1, 3) < at(1, 2), "a third before a half");
    assert!(at(2, 3) > at(1, 2), "two thirds after a half");
    assert!(
        at(LARGEST, 1) > at(LARGEST, 2),
        "the largest, whole against halved"
    );
    assert!(at(1, u32::MAX) > Instant::ZERO, "the smallest after zero");
    // Where the cross products come closest to 2¹²⁸: the largest numerators over the two
    // largest denominators (2⁹⁶ − 1 over 2³² − 1 is not reduced; 2⁹⁶ − 2 is).
    assert!(
        at(LARGEST, u32::MAX - 1) > at(LARGEST - 1, u32::MAX),
        "the largest numerators over the two largest denominators"
    );
    assert!(
        at(1, u32::MAX) < at(1, u32::MAX - 1),
        "the two smallest instants after zero"
    );
    assert_eq!(
        at(7, 3).cmp(&at(7, 3)),
        core::cmp::Ordering::Equal,
        "itself"
    );
    assert_eq!(
        at(7, 3).partial_cmp(&at(5, 3)),
        Some(core::cmp::Ordering::Greater),
        "partial"
    );
}

#[test]
fn reduces_an_image_s_instant_as_the_wide_reduction_does() {
    // The oracle: `n × q` and `p` reduced by their common divisor computed on 128 bits, the
    // definition, against `of_image`'s 32-bit reduction, at any valid rate and any index.
    let mut runner = visual_testkit::runner::runner(2048);
    let found = runner.run(
        &(
            visual_testkit::generate::rate_terms(),
            visual_testkit::generate::u64_edges(),
        ),
        |((top, bottom), index)| {
            let at_rate = ImageRate::new(top, bottom).expect("a valid rate");
            let whole = u128::from(index) * u128::from(bottom);
            let common = gcd_wide(whole, u128::from(top));
            let at = Instant::of_image(at_rate, ImageIndex(index));
            prop_assert_eq!(
                (at.numerator(), u128::from(at.denominator())),
                (whole / common, u128::from(top) / common),
                "image {} at {}/{}",
                index,
                top,
                bottom
            );
            Ok(())
        },
    );
    assert_eq!(found, Ok(()), "{found:?}");
}

#[test]
fn computes_the_greatest_common_divisor_of_wide_numbers() {
    for (first, second, divisor) in [
        (12, 18, 6),
        (0, 7, 7),
        (7, 0, 7),
        (1_u128 << 95_u32, 1_u128 << 31_u32, 1_u128 << 31_u32),
        (LARGEST, 3, 3),
    ] {
        assert_eq!(gcd_wide(first, second), divisor, "gcd({first}, {second})");
    }
}

#[test]
fn a_shutter_is_an_exact_fraction_of_the_period_from_closed_to_open() {
    for (numerator, denominator) in [
        (0, 1),
        (1, 2),
        (1, 1),
        (1, 3),
        (2, 3),
        (999, 1000),
        (1, u32::MAX),
        (u32::MAX - 1, u32::MAX),
    ] {
        let shutter = Shutter::new(numerator, denominator).expect("a valid shutter");
        assert_eq!(
            (shutter.numerator(), shutter.denominator()),
            (numerator, denominator),
            "{numerator}/{denominator}"
        );
    }
    assert_eq!(
        Shutter::CLOSED,
        Shutter::new(0, 1).expect("closed"),
        "closed is 0"
    );
    assert_eq!(
        Shutter::HALF,
        Shutter::new(1, 2).expect("half"),
        "half is ½"
    );
    assert!(
        Shutter::CLOSED.is_closed() && !Shutter::HALF.is_closed(),
        "closed or not"
    );
    for (numerator, denominator) in [
        (0, 0),
        (1, 0),
        (2, 1),
        (3, 2),
        (2, 4),
        (0, 2),
        (u32::MAX, u32::MAX),
        (u32::MAX, u32::MAX - 1),
        (0, u32::MAX),
    ] {
        assert_eq!(
            Shutter::new(numerator, denominator),
            Err(VisualError::InvalidShutter {
                numerator,
                denominator
            }),
            "{numerator}/{denominator}"
        );
    }
    assert_eq!(
        Shutter::new(3, 2).expect_err("past open").to_string(),
        "invalid shutter 3/2: a reduced fraction of the image period from 0 to 1 is required",
        "its line"
    );
}

#[test]
fn a_render_context_holds_its_rate_and_shutter() {
    let context = RenderContext::new(rate(30_000, 1001), Shutter::HALF);
    assert_eq!(
        (context.rate(), context.shutter()),
        (rate(30_000, 1001), Shutter::HALF),
        "as given"
    );
    let live = RenderContext::live(rate(60, 1));
    assert_eq!(
        (live.rate(), live.shutter()),
        (rate(60, 1), Shutter::CLOSED),
        "closed for live work"
    );
}

#[test]
fn a_context_names_the_instant_of_each_of_its_images() {
    // Literals computed apart: image 3 at 24000/1001 is 3 × 1001 / 24000 = 1001/8000 s; image 0
    // is 0; the last index at the largest rate denominator, (2⁶⁴ − 1) × (2³² − 2) / (2³² − 1),
    // is (2³² + 1) × (2³² − 2) = 2⁶⁴ − 2³² − 2 whole seconds, since 2⁶⁴ − 1 = (2³² − 1)(2³² + 1).
    // The shutter is no part of an image's instant: a half open context names the same.
    for shutter in [Shutter::CLOSED, Shutter::HALF] {
        let ntsc = RenderContext::new(rate(24_000, 1001), shutter);
        assert_eq!(
            ntsc.instant_of(ImageIndex(3)),
            Instant::new(1001, 8000).expect("a valid instant"),
            "image 3 at 24000/1001"
        );
        assert_eq!(ntsc.instant_of(ImageIndex(0)), Instant::ZERO, "image 0");
        let widest = RenderContext::new(rate(u32::MAX, u32::MAX - 1), shutter);
        assert_eq!(
            widest.instant_of(ImageIndex(u64::MAX)),
            Instant::new((1 << 64) - (1 << 32) - 2, 1).expect("a valid instant"),
            "the last index at the largest rate denominator"
        );
    }
    // Every rate and index of the matrix, under every shutter of it, against `n × q / p` reduced
    // on 128 bits, the definition.
    let mut checked = 0_usize;
    for &(top, bottom) in &visual_testkit::matrix::IMAGE_RATES {
        for &(open, period) in &visual_testkit::matrix::SHUTTERS {
            let context = RenderContext::new(
                rate(top, bottom),
                Shutter::new(open, period).expect("a valid shutter"),
            );
            for &index in &visual_testkit::matrix::IMAGE_INDICES {
                let whole = u128::from(index) * u128::from(bottom);
                let common = gcd_wide(whole, u128::from(top));
                let at = context.instant_of(ImageIndex(index));
                assert_eq!(
                    (at.numerator(), u128::from(at.denominator())),
                    (whole / common, u128::from(top) / common),
                    "image {index} at {top}/{bottom}, shutter {open}/{period}"
                );
                checked += 1;
            }
        }
    }
    // Counted from the matrix's lists, never retyped, so that a pass skipped fails here.
    assert_eq!(
        Some(checked),
        visual_testkit::matrix::IMAGE_RATES
            .len()
            .checked_mul(visual_testkit::matrix::SHUTTERS.len())
            .and_then(|cases| cases.checked_mul(visual_testkit::matrix::IMAGE_INDICES.len())),
        "every rate, shutter and index of the matrix"
    );
}

/// A box that renders its instant alone, the default temporal support, and writes nothing: the
/// admission reads its support only.
#[derive(Debug)]
struct Still;

impl VisualBox for Still {
    fn render(&mut self, _at: Instant, _context: &RenderContext, _output: &mut Image) {}
}

#[test]
fn a_context_admits_a_box_that_renders_its_instant_alone_only_with_its_shutter_closed() {
    // Every shutter of the matrix, and the smallest open one, 1/(2³² − 1), at every rate of the
    // matrix: the closed one admits the box, each open one refuses it naming its own terms.
    let mut admitted = 0_u32;
    let mut refused = 0_u32;
    for &(top, bottom) in &visual_testkit::matrix::IMAGE_RATES {
        for (numerator, denominator) in visual_testkit::matrix::SHUTTERS
            .into_iter()
            .chain([(1, u32::MAX)])
        {
            let context = RenderContext::new(
                rate(top, bottom),
                Shutter::new(numerator, denominator).expect("a valid shutter"),
            );
            let expected = if numerator == 0 {
                admitted += 1;
                Ok(())
            } else {
                refused += 1;
                Err(VisualError::PointUnderOpenShutter {
                    numerator,
                    denominator,
                })
            };
            assert_eq!(
                context.admits(&Still),
                expected,
                "shutter {numerator}/{denominator} at {top}/{bottom}"
            );
        }
    }
    assert_eq!(
        (admitted, refused),
        (7, 7 * 4),
        "one closed shutter, four open"
    );
}
