extern crate alloc;

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::ToString;
use alloc::vec::Vec;

use serde_json::Value;
use sha2::{Digest, Sha256};
use visual_core::{
    ColorEncoding, Image, ImageIndex, ImageRange, ImageRate, ImageSize, Instant, RenderContext,
    Shutter, VisualBox, VisualError,
};

use super::{ImageHash, ImageHasher, Mismatch, SCHEME, hash_live_sequence, hash_sequence};

/// The known-answer vectors of the specification, computed independently of every
/// implementation.
const VECTORS: &str = include_str!("../../../spec/image-hash-vectors.json");

/// The only encoding so far.
const ENCODING: ColorEncoding = ColorEncoding::LinearRec709Rgba32F;

/// A size.
fn size(width: u32, height: u32) -> ImageSize {
    ImageSize::new(width, height).expect("a valid size")
}

/// An image of `size` holding `values`, row by row.
fn image(size: ImageSize, values: &[f32]) -> Image {
    let mut image = Image::try_new(size).expect("room for the image");
    let mut rest = values;
    for row in image.rows_mut() {
        let (head, tail) = rest.split_at(row.len());
        row.copy_from_slice(head);
        rest = tail;
    }
    assert!(rest.is_empty(), "every value placed");
    image
}

/// The hash of `images` of `size` at 60 images per second.
fn hash(size: ImageSize, images: &[&[f32]]) -> ImageHash {
    let mut hasher = ImageHasher::new(sixty(), size, ENCODING);
    for values in images {
        hasher.add(&image(size, values)).expect("same size");
    }
    hasher.finish()
}

/// Reads a field of a vector as an unsigned 32-bit integer.
fn number(value: &Value) -> u32 {
    u32::try_from(value.as_u64().expect("an unsigned integer")).expect("u32")
}

/// Reads a field of a vector as text.
fn text<'json>(vector: &'json Value, key: &str) -> &'json str {
    vector[key].as_str().expect("a string")
}

/// Decodes hexadecimal digits, two per byte.
fn hex_bytes(digits: &str) -> Vec<u8> {
    digits
        .as_bytes()
        .chunks(2)
        .map(|pair| {
            u8::from_str_radix(core::str::from_utf8(pair).expect("ASCII"), 16).expect("hexadecimal")
        })
        .collect()
}

/// 60 images per second.
fn sixty() -> ImageRate {
    ImageRate::new(60, 1).expect("a valid rate")
}

/// Thirty images a second: half of [`sixty`], so that an instant of one is an image of both.
fn thirty() -> ImageRate {
    ImageRate::new(30, 1).expect("a valid rate")
}

#[test]
fn reproduces_the_known_answer_vectors_of_the_specification() {
    // If one changes, every reference hash changes: the scheme needs a new tag.
    let json: Value = serde_json::from_str(VECTORS).expect("valid JSON");
    assert_eq!(text(&json, "scheme"), SCHEME, "same scheme");
    assert_eq!(SCHEME, "image-hash/1", "its name and version");
    let vectors = json["vectors"].as_array().expect("a list of vectors");
    assert_eq!(
        vectors.len(),
        5,
        "every vector is read: the five of the file"
    );
    for vector in vectors {
        let name = text(vector, "name");
        let rate = ImageRate::new(number(&vector["rate"][0]), number(&vector["rate"][1]))
            .expect("a valid rate");
        let size = size(number(&vector["width"]), number(&vector["height"]));
        assert_eq!(number(&vector["encoding"]), 1, "{name}: encoding 1");
        let mut hasher = ImageHasher::new(rate, size, ENCODING);
        for values in vector["images"].as_array().expect("a list of images") {
            let values: Vec<f32> = values
                .as_array()
                .expect("a list of values")
                .iter()
                .map(|bits| {
                    f32::from_bits(
                        u32::from_str_radix(bits.as_str().expect("a string"), 16)
                            .expect("hexadecimal bits"),
                    )
                })
                .collect();
            hasher.add(&image(size, &values)).expect("same size");
        }
        let expected = text(vector, "sha256");
        assert_eq!(hasher.finish().to_string(), expected, "{name}");
        assert_eq!(
            Sha256::digest(hex_bytes(text(vector, "bytes"))).as_slice(),
            hex_bytes(expected),
            "{name}: the bytes of the vector give its hash"
        );
    }
}

#[test]
fn shows_64_lowercase_hex_digits() {
    let text = hash(size(1, 1), &[]).to_string();
    assert_eq!(text.len(), 64, "32 bytes");
    assert!(
        text.bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "{text}"
    );
}

#[test]
fn gives_the_bytes_it_shows_first_byte_first() {
    let shown = hash(
        size(2, 1),
        &[&[0.25, 0.5, 0.75, 1.0, 0.0, -0.5, 2.0, 0.125]],
    );
    assert_eq!(
        hex_bytes(&shown.to_string()),
        shown.bytes(),
        "the digits, two per byte, in order"
    );
}

#[test]
fn covers_every_bit_of_every_value() {
    let one = size(1, 1);
    let base = hash(one, &[&[0.25, 0.5, 0.75, 1.0]]);
    let next = f32::from_bits(0.5_f32.to_bits() + 1);
    assert_ne!(base, hash(one, &[&[0.25, next, 0.75, 1.0]]), "1 ulp");
    assert_ne!(
        hash(one, &[&[0.0, 0.0, 0.0, 0.0]]),
        hash(one, &[&[-0.0, 0.0, 0.0, 0.0]]),
        "sign of zero"
    );
    assert_ne!(
        base,
        hash(one, &[&[0.5, 0.25, 0.75, 1.0]]),
        "order of values"
    );
    assert_eq!(base, hash(one, &[&[0.25, 0.5, 0.75, 1.0]]), "deterministic");
}

#[test]
fn covers_the_sequence() {
    let one = size(1, 1);
    let first: &[f32] = &[0.0, 0.0, 0.0, 1.0];
    let second: &[f32] = &[1.0, 1.0, 1.0, 1.0];
    let base = hash(one, &[first, second]);
    assert_ne!(base, hash(one, &[second, first]), "order of images");
    assert_ne!(base, hash(one, &[first]), "number of images");
    assert_ne!(hash(one, &[]), hash(one, &[first]), "no image");
}

#[test]
fn covers_the_format() {
    let values: &[f32] = &[0.0, 0.5, 1.0, 1.0, 1.0, 0.5, 0.0, 1.0];
    let wide = hash(size(2, 1), &[values]);
    assert_ne!(wide, hash(size(1, 2), &[values]), "width and height");
    let rate = ImageRate::new(24_000, 1001).expect("a valid rate");
    let mut other = ImageHasher::new(rate, size(2, 1), ENCODING);
    other.add(&image(size(2, 1), values)).expect("same size");
    assert_ne!(wide, other.finish(), "image rate");
    let numerator_only = ImageRate::new(25, 1).expect("a valid rate");
    let mut another = ImageHasher::new(numerator_only, size(2, 1), ENCODING);
    another.add(&image(size(2, 1), values)).expect("same size");
    assert_ne!(wide, another.finish(), "another rate");
}

#[test]
fn refuses_an_image_of_another_size_and_adds_nothing() {
    let sequence = size(2, 1);
    let mut hasher = ImageHasher::new(sixty(), sequence, ENCODING);
    hasher
        .add(&image(sequence, &[0.0; 8]))
        .expect("the sequence's size");
    for other in [size(1, 2), size(1, 1), size(3, 1)] {
        assert_eq!(
            hasher.add(&Image::try_new(other).expect("room for the image")),
            Err(Mismatch { image: 1 }),
            "{other:?}"
        );
    }
    assert_eq!(
        hasher.finish(),
        hash(sequence, &[&[0.0; 8]]),
        "the refused images are not in the hash"
    );
}

#[test]
fn names_the_mismatched_image() {
    assert_eq!(
        Mismatch { image: 7 }.to_string(),
        "image 7 differs from the sequence in size or color encoding",
        "message"
    );
}

/// Writes its instant's numerator and denominator and its offset in every pixel, a different
/// image for every instant, so that a hash of the wrong images or in the wrong order differs;
/// it reads its instant alone, as a box that renders its instant alone must, never its context.
#[derive(Debug)]
struct Ramp(f32);

impl VisualBox for Ramp {
    fn render(&mut self, at: Instant, _context: &RenderContext, output: &mut Image) {
        let numerator = f32::from(u16::try_from(at.numerator()).expect("a small numerator"));
        let denominator = f32::from(u16::try_from(at.denominator()).expect("a small denominator"));
        for row in output.rows_mut() {
            for pixel in row.as_chunks_mut::<{ Image::CHANNELS }>().0 {
                *pixel = [numerator, denominator, self.0, 1.0];
            }
        }
    }
}

#[test]
fn ramp_renders_its_instant_alone() {
    // The instant 1/30 s is image 2 at 60 images a second and image 1 at 30: a box that renders
    // its instant alone gives the same bits in both contexts.
    let at = Instant::new(1, 30).expect("a valid instant");
    let mut sixty_images = Image::try_new(size(2, 1)).expect("room for the image");
    let mut thirty_images = Image::try_new(size(2, 1)).expect("room for the image");
    Ramp(0.5).render(at, &RenderContext::live(sixty()), &mut sixty_images);
    Ramp(0.5).render(at, &RenderContext::live(thirty()), &mut thirty_images);
    let bits = |image: &Image| -> Vec<u32> {
        image.values().iter().map(|value| value.to_bits()).collect()
    };
    assert_eq!(
        bits(&sixty_images),
        bits(&thirty_images),
        "the same instant"
    );
}

#[test]
fn hashes_a_rendered_sequence_as_adding_each_image() {
    let size = size(3, 2);
    // At two rates, so that each image is rendered at the instant of the context's rate.
    for rate in [sixty(), thirty()] {
        for (first, count) in [(0_u64, 0_u64), (0, 1), (5, 3), (2, 4)] {
            let mut separately = ImageHasher::new(rate, size, ENCODING);
            for offset in 0..count {
                let mut one = Image::try_new(size).expect("room for the image");
                let index = ImageIndex(first + offset);
                Ramp(0.5).render(
                    Instant::of_image(rate, index),
                    &RenderContext::live(rate),
                    &mut one,
                );
                separately.add(&one).expect("same size");
            }
            let mut image = Image::try_new(size).expect("room for the image");
            assert_eq!(
                hash_sequence(
                    &mut Ramp(0.5),
                    &RenderContext::live(rate),
                    ImageRange::new(ImageIndex(first), count).expect("a valid range"),
                    &mut image
                ),
                Ok(separately.finish()),
                "{count} images from {first} at {rate:?}"
            );
        }
    }
    let mut image = Image::try_new(size).expect("room for the image");
    let at = |visual: &mut Ramp, into: &mut Image, first: u64| {
        hash_sequence(
            visual,
            &RenderContext::live(sixty()),
            ImageRange::new(ImageIndex(first), 2).expect("a valid range"),
            into,
        )
    };
    let base = at(&mut Ramp(0.5), &mut image, 1);
    assert_ne!(
        base,
        at(&mut Ramp(0.5), &mut image, 2),
        "from another image"
    );
    assert_ne!(base, at(&mut Ramp(0.75), &mut image, 1), "other values");
    // Image 2 at 60 a second and image 1 at 30 are the same instant, so the same bits: the
    // hashes differ by the rate the header records alone.
    let one_image = |rate: ImageRate, first: u64, into: &mut Image| {
        hash_sequence(
            &mut Ramp(0.5),
            &RenderContext::live(rate),
            ImageRange::new(ImageIndex(first), 1).expect("a valid range"),
            into,
        )
    };
    assert_ne!(
        one_image(sixty(), 2, &mut image),
        one_image(thirty(), 1, &mut image),
        "the same instant at another rate"
    );
}

#[test]
fn hashes_a_live_sequence_as_the_checked_one_in_the_live_context() {
    // Every rate of the matrix, empty, single and longer ranges, from the first index and later:
    // the hash of the checked sequence in the rate's live context, which admits every box.
    let mut image = Image::try_new(size(3, 2)).expect("room for the image");
    let mut compared = 0_u32;
    for &(numerator, denominator) in &visual_testkit::matrix::IMAGE_RATES {
        let rate = ImageRate::new(numerator, denominator).expect("a valid rate");
        for (first, count) in [(0_u64, 0_u64), (0, 1), (2, 3), (59, 2)] {
            let range = ImageRange::new(ImageIndex(first), count).expect("a valid range");
            assert_eq!(
                Ok(hash_live_sequence(&mut Ramp(0.5), rate, range, &mut image)),
                hash_sequence(
                    &mut Ramp(0.5),
                    &RenderContext::live(rate),
                    range,
                    &mut image
                ),
                "{count} images from {first} at {numerator}/{denominator}"
            );
            compared += 1;
        }
    }
    assert_eq!(compared, 7 * 4, "every rate of the matrix");
}

#[test]
fn refuses_an_open_shutter_for_a_box_that_renders_its_instant_alone() {
    let mut image = Image::try_new(size(1, 1)).expect("room for the image");
    // A value no render writes, so that an image rendered before the refusal shows.
    for row in image.rows_mut() {
        row.fill(-1.0);
    }
    assert_eq!(
        hash_sequence(
            &mut Ramp(0.5),
            &RenderContext::new(sixty(), Shutter::HALF),
            ImageRange::new(ImageIndex(0), 2).expect("a valid range"),
            &mut image
        ),
        Err(VisualError::PointUnderOpenShutter {
            numerator: 1,
            denominator: 2
        }),
        "the refusal"
    );
    let bits: Vec<u32> = image.values().iter().map(|value| value.to_bits()).collect();
    assert_eq!(bits, [(-1.0_f32).to_bits(); 4], "before any image");
}

#[test]
fn reports_a_mismatch_as_an_error() {
    /// Compiles only for an error type.
    const fn error<E: core::error::Error>() {}
    error::<Mismatch>();
}

#[test]
fn hashes_the_bytes_the_specification_lays_out_for_any_values() {
    // At random rates, sizes and counts of images whose values are any bit patterns (NaN
    // payloads, -0, subnormals, infinities included): the hash is the SHA-256 of the bytes
    // laid out here from the specification's table, apart from the hasher.
    use visual_testkit::generate::{rate_terms, u32_edges};
    use visual_testkit::proptest::collection::vec;
    use visual_testkit::proptest::prelude::{Just, Strategy, prop_oneof};
    use visual_testkit::proptest::test_runner::TestCaseError;
    use visual_testkit::runner::runner;
    let bits = prop_oneof![
        u32_edges(),
        Just(0x8000_0000_u32),
        Just(0x0000_0001_u32),
        Just(0x7fc0_0001_u32),
        Just(0xff80_0000_u32),
    ];
    // Widths around 256 pixels too: rows of 1020 to 1028 values, so that images cross the
    // hasher's chunks of 1024 values at, before and after their ends.
    let widths = prop_oneof![1_u32..=3, 255_u32..=257];
    let cases = (rate_terms(), widths, 1_u32..=3).prop_flat_map(move |(rate, width, height)| {
        let values = usize::try_from(width * height * 4).unwrap_or(0);
        (
            Just((rate, width, height)),
            vec(vec(bits.clone(), values), 0..=3),
        )
    });
    let verdict = runner(256).run(&cases, |((rate, width, height), images)| {
        let image_rate =
            ImageRate::new(rate.0, rate.1).map_err(|_| TestCaseError::fail("a rate"))?;
        let mut hasher = ImageHasher::new(image_rate, size(width, height), ENCODING);
        let mut bytes: Vec<u8> = Vec::new();
        bytes.extend_from_slice(b"image-hash/1");
        for field in [rate.0, rate.1, width, height, 1] {
            bytes.extend_from_slice(&field.to_le_bytes());
        }
        for values in &images {
            let mut image = Image::try_new(size(width, height)).expect("room for the image");
            for (slot, &pattern) in image.rows_mut().flatten().zip(values) {
                *slot = f32::from_bits(pattern);
            }
            hasher
                .add(&image)
                .map_err(|_| TestCaseError::fail("same size"))?;
            for &pattern in values {
                bytes.extend_from_slice(&pattern.to_le_bytes());
            }
        }
        bytes.extend_from_slice(&u64::try_from(images.len()).unwrap_or(0).to_le_bytes());
        let expected: [u8; 32] = Sha256::digest(&bytes).into();
        if hasher.finish().bytes() == expected {
            Ok(())
        } else {
            Err(TestCaseError::fail(format!(
                "{rate:?} {width}x{height} {images:?}"
            )))
        }
    });
    assert_eq!(
        verdict.map_err(|error| error.to_string()),
        Ok(()),
        "every layout"
    );
}

/// A text output that takes as many writes as its count, then refuses every one, keeping
/// each write it took and counting the writes asked.
struct Refusing {
    /// The writes still taken.
    left: usize,
    /// Each write it took, in order.
    taken: Vec<alloc::string::String>,
    /// Every write asked, refused or not.
    asked: usize,
}

impl Refusing {
    /// An output taking `left` writes.
    const fn taking(left: usize) -> Self {
        Self {
            left,
            taken: Vec::new(),
            asked: 0,
        }
    }
}

impl core::fmt::Write for Refusing {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        self.asked = self.asked.saturating_add(1);
        if self.left == 0 {
            return Err(core::fmt::Error);
        }
        self.left = self.left.saturating_sub(1);
        self.taken.push(text.to_owned());
        Ok(())
    }
}

#[test]
fn stops_showing_at_the_first_write_refused() {
    use core::fmt::Write as _;
    // A hash, and one with a byte below 0x10, whose padding 0 the formatter writes apart.
    let low = (1..=64)
        .map(|width| hash(size(width, 1), &[]))
        .find(|shown| {
            shown
                .to_string()
                .as_bytes()
                .chunks(2)
                .any(|digits| digits.first() == Some(&b'0'))
        })
        .expect("a hash with a byte below 0x10");
    for shown in [hash(size(1, 1), &[]), low] {
        // The writes of the whole hash: every one taken, its digits in order.
        let mut whole = Refusing::taking(usize::MAX);
        assert_eq!(write!(whole, "{shown}"), Ok(()), "every write taken");
        assert_eq!(
            whole.taken.concat(),
            shown.to_string(),
            "the digits, in order"
        );
        assert_eq!(whole.asked, whole.taken.len(), "each write taken");
        // Each write refused in turn: nothing is written after it, and what was taken is
        // the writes before it.
        for left in 0..whole.taken.len() {
            let mut output = Refusing::taking(left);
            assert_eq!(
                write!(output, "{shown}"),
                Err(core::fmt::Error),
                "write {left} refused"
            );
            assert_eq!(
                output.taken,
                whole.taken.get(..left).unwrap_or_default(),
                "write {left} refused: the writes before it"
            );
            assert_eq!(
                output.asked,
                left + 1,
                "write {left} refused: none after it"
            );
        }
    }
}
