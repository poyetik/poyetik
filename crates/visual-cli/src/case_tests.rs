use core::convert::Infallible;
use core::error::Error as _;
use core::ops::ControlFlow;

use visual_boxes::{BoxError, Square};
use visual_core::{
    Holding, Image, ImageIndex, ImageRange, ImageRate, ImageSize, RenderContext, Seconds,
    VisualError, render_sequence,
};
use visual_hash::ImageHasher;

use super::{
    CaseError, MAX_CASE_BYTES, MAX_IMAGES, MAX_RENDERED_PIXELS, hash_case, hash_case_with,
    parse_case,
};

/// A small valid case.
const SMALL: &str = r#"{"rate": [24000, 1001], "width": 17, "height": 9, "first": 3, "images": 5,
  "square": {"side": 40000, "cycle": [1001, 1000]}}"#;

/// `SMALL` with `from` replaced by `to`, which must occur once.
fn replaced(from: &str, to: &str) -> String {
    assert_eq!(SMALL.matches(from).count(), 1, "{from} once");
    SMALL.replace(from, to)
}

#[test]
fn reads_every_value_of_a_valid_case() {
    let case = parse_case(SMALL).expect("a valid case");
    let rate = ImageRate::new(24_000, 1001).expect("a valid rate");
    assert_eq!(case.rate, rate, "rate");
    assert_eq!(
        case.size,
        ImageSize::new(17, 9).expect("a valid size"),
        "size"
    );
    assert_eq!(
        case.range,
        ImageRange::new(ImageIndex(3), 5).expect("a valid range"),
        "images"
    );
    let cycle = Seconds::new(1001, 1000).expect("a valid cycle");
    assert_eq!(
        case.square,
        Square::new(40_000, cycle).expect("a valid square"),
        "square"
    );
}

#[test]
fn prepared_case_exposes_what_it_read() {
    let case = parse_case(
        r#"{"rate": [30000, 1001], "width": 5, "height": 4, "first": 7, "images": 3,
  "square": {"side": 20000, "cycle": [7, 4]}}"#,
    )
    .expect("a valid case");
    assert_eq!(
        case.range(),
        ImageRange::new(ImageIndex(7), 3).expect("a valid range"),
        "its images"
    );
    assert_eq!(
        case.size(),
        ImageSize::new(5, 4).expect("a valid size"),
        "its size"
    );
    assert_eq!(
        case.square(),
        Square::new(20_000, Seconds::new(7, 4).expect("a valid cycle")).expect("a valid square"),
        "its square"
    );
    assert_eq!(
        case.context(),
        RenderContext::live(ImageRate::new(30_000, 1001).expect("a valid rate")),
        "its context: its rate, the shutter closed"
    );
}

#[test]
fn renders_the_hash_of_its_images() {
    // The same images hashed directly with the library give the same hash.
    let rate = ImageRate::new(24_000, 1001).expect("a valid rate");
    let size = ImageSize::new(17, 9).expect("a valid size");
    let cycle = Seconds::new(1001, 1000).expect("a valid cycle");
    let mut square = Square::new(40_000, cycle).expect("a valid square");
    let mut image = Image::try_new(size).expect("room for the image");
    let mut hasher = ImageHasher::new(rate, size, image.encoding());
    render_sequence(
        &mut square,
        &RenderContext::live(rate),
        ImageRange::new(ImageIndex(3), 5).expect("a valid range"),
        &mut image,
        |_, rendered| {
            hasher.add(rendered).expect("same size");
            ControlFlow::<Infallible>::Continue(())
        },
    )
    .expect("a closed shutter");
    let expected = hasher.finish();
    assert_eq!(
        parse_case(SMALL).map(|case| case.hash().expect("room for the image")),
        Ok(expected),
        "same hash"
    );
    assert_eq!(hash_case(SMALL), Ok(expected), "the same through hash_case");
}

#[test]
fn hands_each_row_of_each_image_until_the_first_refusal() {
    // SMALL: 5 images of 9 rows of 17 pixels. Every row handed in order, image after image,
    // equals the hashed images'; a row refused at the 12th call (image 2, row 3) is the last
    // handed, and its error is the export's.
    let case = parse_case(SMALL).expect("a valid case");
    let mut rows = Vec::new();
    let written = case.rows_with(Image::try_new, &mut |row| {
        rows.push(
            row.iter()
                .map(|value| value.to_bits())
                .collect::<Vec<u32>>(),
        );
        Ok(())
    });
    assert_eq!(
        written.map(|inner| inner.map_err(|error| error.to_string())),
        Ok(Ok(())),
        "every row"
    );
    let mut expected = Vec::new();
    let mut square = case.square();
    let mut image = Image::try_new(case.size()).expect("room for the image");
    render_sequence(
        &mut square,
        &case.context(),
        case.range(),
        &mut image,
        |_, rendered| {
            expected.extend(rendered.rows().map(|row| {
                row.iter()
                    .map(|value| value.to_bits())
                    .collect::<Vec<u32>>()
            }));
            ControlFlow::<Infallible>::Continue(())
        },
    )
    .expect("a closed shutter");
    assert_eq!(rows.len(), 5 * 9, "each row of each image");
    assert_eq!(rows, expected, "the case's images, row by row");
    let mut calls = 0_u32;
    let refused = case.rows_with(Image::try_new, &mut |row| {
        calls += 1;
        assert_eq!(row.len(), 17 * 4, "a row of four values a pixel");
        if calls == 12 {
            Err(std::io::Error::other("refused"))
        } else {
            Ok(())
        }
    });
    assert_eq!(
        refused.map(|inner| inner.map_err(|error| error.to_string())),
        Ok(Err("refused".to_owned())),
        "the first refusal"
    );
    assert_eq!(calls, 12, "no row handed after it");
}

#[test]
fn refuses_each_invalid_value_naming_its_field() {
    for (text, error, message) in [
        (replaced("\"images\": 5", "\"images\": 0"), CaseError::Images(0), "images: from 1 to 10000, not 0".to_owned()),
        (replaced("\"images\": 5", "\"images\": 10001"), CaseError::Images(10_001), "images: from 1 to 10000, not 10001".to_owned()),
        (
            replaced("\"first\": 3", "\"first\": 18446744073709551615"),
            CaseError::Range(VisualError::InvalidImageRange { first: u64::MAX, count: 5 }),
            "first and images: invalid image range: 5 images from image 18446744073709551615 pass the largest index, 18446744073709551615".to_owned(),
        ),
        (
            replaced("[24000, 1001]", "[120, 2]"),
            CaseError::Rate(VisualError::InvalidImageRate { numerator: 120, denominator: 2 }),
            "rate: invalid image rate 120/2: a reduced fraction from 1 to 1000 images per second is required".to_owned(),
        ),
        (
            replaced("\"width\": 17", "\"width\": 0"),
            CaseError::Size(VisualError::InvalidImageSize { width: 0, height: 9 }),
            "width and height: invalid image size 0x9: each side must be from 1 to 16384 pixels".to_owned(),
        ),
        (
            replaced("\"width\": 17, \"height\": 9", "\"width\": 16384, \"height\": 2049"),
            CaseError::Size(VisualError::ImageTooLarge { width: 16_384, height: 2049 }),
            "width and height: invalid image size 16384x2049: an image holds at most 33554432 pixels".to_owned(),
        ),
        (
            replaced("[1001, 1000]", "[0, 1]"),
            CaseError::Cycle(VisualError::InvalidSeconds { numerator: 0, denominator: 1 }),
            "square: cycle: invalid duration 0/1 s: a reduced, nonzero fraction is required".to_owned(),
        ),
        (
            replaced("\"side\": 40000", "\"side\": 70000"),
            CaseError::Side(BoxError::InvalidSide(70_000)),
            "square: side: invalid square side 70000: at most 65536, a square as tall as the image (a side is in 65536ths of the image height)".to_owned(),
        ),
        (
            replaced("\"width\": 17, \"height\": 9, \"first\": 3, \"images\": 5", "\"width\": 16384, \"height\": 2048, \"first\": 3, \"images\": 9"),
            CaseError::TooMuchWork(9_u64 << 25_u32),
            format!("images, width and height: a case renders at most {MAX_RENDERED_PIXELS} pixels in all, this one {}", 9_u64 << 25_u32),
        ),
    ] {
        assert_eq!(parse_case(&text).map(|_| ()), Err(error.clone()), "{message}");
        assert_eq!(error.to_string(), message, "{error:?}");
        let wraps = matches!(
            error,
            CaseError::Range(_)
                | CaseError::Rate(_)
                | CaseError::Size(_)
                | CaseError::Cycle(_)
                | CaseError::Side(_)
        );
        let source = error.source().map(ToString::to_string);
        assert_eq!(source.is_some(), wraps, "{message}: a source exactly when it wraps an error");
        if let Some(source) = source {
            assert!(
                message.ends_with(&format!(": {source}")),
                "{message}: its source is the error it wraps, {source}"
            );
        }
    }
}

#[test]
fn renders_as_many_pixels_as_its_limit_and_no_more() {
    assert_eq!(MAX_RENDERED_PIXELS, 268_435_456, "2^28");
    let images = |count: u64| {
        replaced(
            "\"width\": 17, \"height\": 9, \"first\": 3, \"images\": 5",
            &format!("\"width\": 16384, \"height\": 2048, \"first\": 3, \"images\": {count}"),
        )
    };
    let case = parse_case(&images(8)).expect("8 of the largest images: 2^28 pixels");
    assert_eq!(
        (case.range, case.size),
        (
            ImageRange::new(ImageIndex(3), 8).expect("a valid range"),
            ImageSize::new(16_384, 2048).expect("the largest size")
        ),
        "read as written"
    );
    assert_eq!(
        parse_case(&images(9)).map(|_| ()),
        Err(CaseError::TooMuchWork(9_u64 << 25_u32)),
        "one more"
    );
}

#[test]
fn refuses_what_is_not_a_case_object_with_the_reader_s_reason() {
    for (text, reason) in [
        (
            "{".to_owned(),
            "EOF while parsing an object at line 1 column 1",
        ),
        (
            "[]".to_owned(),
            "invalid type: sequence, expected a JSON object at line 1 column 0",
        ),
        (
            "[[24000, 1001], 17, 9, 3, 5, {\"side\": 40000, \"cycle\": [1001, 1000]}]".to_owned(),
            "invalid type: sequence, expected a JSON object at line 1 column 0",
        ),
        (
            replaced(
                "{\"side\": 40000, \"cycle\": [1001, 1000]}",
                "[40000, [1001, 1000]]",
            ),
            "square: invalid type: sequence, expected a JSON object at line 2 column 12",
        ),
        (
            replaced("\"first\": 3", "\"extra\": 1, \"first\": 3"),
            "unknown field `extra`, expected one of `rate`, `width`, `height`, `first`, `images`, `square` at line 1 column 57",
        ),
        (
            replaced("\"first\": 3", "\"first\": 3, \"first\": 4"),
            "duplicate field `first` at line 1 column 69",
        ),
        (
            replaced("\"side\": 40000", "\"side\": 40000, \"side\": 1"),
            "square: duplicate field `side` at line 2 column 34",
        ),
        (
            replaced("\"first\": 3", "\"first\": -0"),
            "first: invalid type: floating point `-0.0`, expected u64 at line 1 column 61",
        ),
        (
            replaced("\"height\": 9, ", ""),
            "missing field `height` at line 2 column 51",
        ),
        (
            format!("{SMALL} {{}}"),
            "trailing characters at line 2 column 53",
        ),
    ] {
        assert_eq!(
            parse_case(&text).map(|_| ()),
            Err(CaseError::Json(reason.to_owned())),
            "{text}"
        );
    }
}

#[test]
fn reads_a_case_of_sixty_four_kibibytes_and_no_more() {
    // The limit as documented, written out: a wrong constant fails here, not only past
    // itself.
    assert_eq!(MAX_CASE_BYTES, 65_536_usize, "64 KiB");
    let padded = format!("{SMALL}{}", " ".repeat(65_536_usize - SMALL.len()));
    assert_eq!(padded.len(), 65_536_usize, "exactly 64 KiB");
    assert_eq!(
        parse_case(&padded).map(|case| case.hash().expect("room for the image")),
        hash_case(SMALL),
        "read whole"
    );
    let over = format!("{padded} ");
    assert_eq!(
        parse_case(&over).map(|_| ()),
        Err(CaseError::TooLong(65_537)),
        "one byte more"
    );
    assert_eq!(
        CaseError::TooLong(65_537).to_string(),
        "a case file holds at most 65536 bytes, this one 65537",
        "its message"
    );
}

#[test]
fn accepts_a_sequence_ending_at_the_largest_index_only() {
    let at = |first: u64, images: u64| {
        SMALL
            .replace("\"first\": 3", &format!("\"first\": {first}"))
            .replace("\"images\": 5", &format!("\"images\": {images}"))
    };
    for (first, images) in [(u64::MAX, 1), (u64::MAX - 4, 5), (0, MAX_IMAGES)] {
        assert_eq!(
            parse_case(&at(first, images)).map(|case| case.range),
            Ok(ImageRange::new(ImageIndex(first), images).expect("a valid range")),
            "{images} images from {first}"
        );
    }
    for (first, images) in [(u64::MAX, 2), (u64::MAX - 3, 5)] {
        assert_eq!(
            parse_case(&at(first, images)).map(|_| ()),
            Err(CaseError::Range(VisualError::InvalidImageRange {
                first,
                count: images
            })),
            "{images} images from {first}"
        );
    }
}

#[test]
fn reads_any_text_without_panicking() {
    // Any text, and the valid case with a value replaced by any number or a slice replaced
    // by any characters: every one read to a case or a reason, never a panic. What it
    // accepts names a whole case of its limits.
    use visual_testkit::generate::u64_edges;
    use visual_testkit::proptest::prelude::{Strategy, any, prop_oneof};
    use visual_testkit::proptest::test_runner::TestCaseError;
    use visual_testkit::runner::runner;
    let numbers = ["24000", "1001", "17", "9", "3", "5", "40000", "1000"];
    let texts = prop_oneof![
        any::<String>(),
        (0..numbers.len(), u64_edges()).prop_map(move |(at, value)| {
            let from = numbers.get(at).copied().unwrap_or("17");
            SMALL.replacen(from, &value.to_string(), 1)
        }),
        (0..SMALL.len(), 0_usize..8, any::<String>()).prop_map(|(start, length, inserted)| {
            let end = start.saturating_add(length).min(SMALL.len());
            let (head, tail) = (
                SMALL.get(..start).unwrap_or(""),
                SMALL.get(end..).unwrap_or(""),
            );
            format!("{head}{inserted}{tail}")
        }),
    ];
    let verdict = runner(2048).run(&texts, |text| match parse_case(&text) {
        Ok(case)
            if !(1..=MAX_IMAGES).contains(&case.range.count())
                || case.range.count().saturating_mul(case.size.pixels()) > MAX_RENDERED_PIXELS =>
        {
            Err(TestCaseError::fail(format!(
                "accepted out of its limits: {text}"
            )))
        }
        Ok(_) | Err(_) => Ok(()),
    });
    assert_eq!(
        verdict.map_err(|error| error.to_string()),
        Ok(()),
        "every text"
    );
}

/// An allocation that refuses every image, as a machine whose memory cannot hold it would.
fn no_memory(size: ImageSize) -> Result<Image, VisualError> {
    Err(VisualError::OutOfMemory {
        width: size.width(),
        height: size.height(),
        of: Holding::Image,
    })
}

#[test]
fn says_the_machine_cannot_hold_the_image_of_a_case() {
    // The largest image a case renders fits in a test machine's memory: only the seam
    // reaches the refusal, which the commands print as the case's line (their seam,
    // `prints_a_case_whose_image_the_machine_cannot_hold_on_its_line`).
    let refused = VisualError::OutOfMemory {
        width: 17,
        height: 9,
        of: Holding::Image,
    };
    let case = parse_case(SMALL).expect("a valid case");
    assert_eq!(case.hash_with(no_memory).err(), Some(refused));
    let error = hash_case_with(SMALL, no_memory).expect_err("refused");
    assert_eq!(error, CaseError::Size(refused));
    assert_eq!(
        error.to_string(),
        "width and height: image 17x9 does not fit in this machine's memory: 2448 bytes are needed"
    );
    assert_eq!(
        error.source().map(ToString::to_string),
        Some(refused.to_string())
    );
    // The case's own refusal comes first, before any image is asked for.
    assert_eq!(
        hash_case_with(&replaced("\"width\": 17", "\"width\": 0"), no_memory),
        Err(CaseError::Size(VisualError::InvalidImageSize {
            width: 0,
            height: 9
        }))
    );
    assert_eq!(hash_case_with(SMALL, Image::try_new), hash_case(SMALL));
}
