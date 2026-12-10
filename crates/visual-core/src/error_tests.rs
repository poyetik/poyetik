//! Tests of `error.rs`.

extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};

use super::{Holding, VisualError, Wide};

#[test]
fn writes_a_wide_number_as_its_own_formatting_does() {
    // Every chunk boundary on both sides, the bounds of an instant and of the type.
    let chunk = 10_u128.pow(19);
    let edges = [
        0,
        1,
        9,
        10,
        chunk - 1,
        chunk,
        chunk + 1,
        chunk * 10,
        chunk * chunk - 1,
        chunk * chunk,
        chunk * chunk + 1,
        chunk * chunk + chunk,
        (1 << 64_u32) - 1,
        1 << 64_u32,
        (1 << 96_u32) - 1,
        1 << 96_u32,
        u128::MAX - 1,
        u128::MAX,
    ];
    for value in edges {
        assert_eq!(Wide(value).to_string(), value.to_string(), "{value}");
    }
    let mut runner = visual_testkit::runner::runner(4096);
    let found = runner.run(&visual_testkit::proptest::prelude::any::<u128>(), |value| {
        visual_testkit::proptest::prelude::prop_assert_eq!(
            Wide(value).to_string(),
            value.to_string()
        );
        Ok(())
    });
    assert_eq!(found, Ok(()), "{found:?}");
}

#[test]
fn ignores_the_formatter_s_width_fill_and_alignment() {
    // Its one use is a bare `{}`: a width, a fill, an alignment, a sign or zero padding is
    // dropped, where core's formatting honours it, in each chunk's form (one, two and three).
    let chunk = 10_u128.pow(19);
    for value in [7, chunk, chunk * chunk] {
        let bare = value.to_string();
        for (spec, wide, core) in [
            (
                "right-aligned in 45",
                format!("{:>45}", Wide(value)),
                format!("{value:>45}"),
            ),
            (
                "filled with * in 45",
                format!("{:*<45}", Wide(value)),
                format!("{value:*<45}"),
            ),
            (
                "centered in 45",
                format!("{:^45}", Wide(value)),
                format!("{value:^45}"),
            ),
            ("signed", format!("{:+}", Wide(value)), format!("{value:+}")),
            (
                "zero-padded to 45",
                format!("{:045}", Wide(value)),
                format!("{value:045}"),
            ),
        ] {
            assert_eq!(wide, bare, "{spec}: dropped for {value}");
            assert_ne!(
                core, bare,
                "{spec}: honoured by core's formatting for {value}"
            );
        }
    }
}

#[test]
fn names_the_rejected_values() {
    let cases = [
        (
            VisualError::InvalidImageRate {
                numerator: 2,
                denominator: 4,
            },
            "invalid image rate 2/4: a reduced fraction from 1 to 1000 images per second is required",
        ),
        (
            VisualError::InvalidImageSize {
                width: 0,
                height: 7,
            },
            "invalid image size 0x7: each side must be from 1 to 16384 pixels",
        ),
        (
            VisualError::ImageTooLarge {
                width: 16_384,
                height: 2049,
            },
            "invalid image size 16384x2049: an image holds at most 33554432 pixels",
        ),
        (
            VisualError::OutOfMemory {
                width: 16_384,
                height: 2048,
                of: Holding::Image,
            },
            "image 16384x2048 does not fit in this machine's memory: 536870912 bytes are needed",
        ),
        (
            VisualError::OutOfMemory {
                width: 16_384,
                height: 2048,
                of: Holding::DisplayEncoding,
            },
            "the display encoding of image 16384x2048 does not fit in this machine's memory: \
             134217728 bytes are needed",
        ),
        (
            VisualError::InvalidImageRange {
                first: u64::MAX,
                count: 2,
            },
            "invalid image range: 2 images from image 18446744073709551615 pass the largest index, 18446744073709551615",
        ),
        (
            VisualError::DisplaySizeMismatch {
                width: 17,
                height: 9,
            },
            "the display image is not of the size of the image it encodes, 17x9",
        ),
        (
            VisualError::InvalidSeconds {
                numerator: 0,
                denominator: 3,
            },
            "invalid duration 0/3 s: a reduced, nonzero fraction is required",
        ),
        (
            VisualError::InvalidInstant {
                numerator: 2,
                denominator: 4,
            },
            "invalid instant 2/4 s: the fraction must be reduced, its denominator nonzero and its numerator below 2^96",
        ),
        (
            VisualError::InvalidShutter {
                numerator: 3,
                denominator: 2,
            },
            "invalid shutter 3/2: a reduced fraction of the image period from 0 to 1 is required",
        ),
        (
            VisualError::PointUnderOpenShutter {
                numerator: 1,
                denominator: 2,
            },
            "a box that renders its instant alone is refused under the open shutter 1/2, whose blur it would drop: \
             a closed shutter or a box that integrates over it is required",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message, "{error:?}");
        assert_eq!(String::from(error), message, "{error:?} as a String");
    }
}

#[test]
fn is_an_error() {
    /// Compiles only for an error type.
    const fn error<E: core::error::Error>() {}
    error::<VisualError>();
}
