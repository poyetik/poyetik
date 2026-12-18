//! Tests of `matrix.rs`.

use visual_core::{ImageIndex, ImageRate, ImageSize, Instant};

use super::{
    HINT_DIRECTORIES, HINT_REPOSITORY, HINT_STAGED, IMAGE_INDICES, IMAGE_RATES, IMAGE_SIZES,
    INSTANTS, SHUTTERS, floor_index, image_indices, image_rates, image_sizes, instants, on_grid,
    shutters,
};

/// The rate `numerator / denominator`, which the fixtures below write valid.
fn rate(numerator: u32, denominator: u32) -> ImageRate {
    ImageRate::new(numerator, denominator).expect("a valid rate")
}

/// The instant `numerator / denominator` seconds, which the fixtures below write valid.
fn instant(numerator: u128, denominator: u32) -> Instant {
    Instant::new(numerator, denominator).expect("a valid instant")
}

#[test]
fn floors_each_image_s_instant_to_its_own_index() {
    for rate in image_rates() {
        for index in IMAGE_INDICES {
            assert_eq!(
                floor_index(Instant::of_image(rate, ImageIndex(index)), rate),
                u128::from(index),
                "image {index} at {rate:?}"
            );
        }
    }
}

#[test]
fn floors_an_instant_off_the_grid_exactly_past_two_to_the_64() {
    assert_eq!(
        floor_index(instant(1, 7), rate(60, 1)),
        8,
        "a seventh at 60/s"
    );
    // (2⁹⁶ − 2) / 7 s at 1000/s: past every 64-bit index, computed apart (`bc`).
    assert_eq!(
        floor_index(instant((1 << 96) - 2, 7), rate(1000, 1)),
        11_318_308_930_609_191_084_791_992_904_857,
        "past 2^64 images"
    );
}

#[test]
fn tells_an_image_s_instant_from_one_off_the_grid() {
    assert!(
        on_grid(
            Instant::of_image(rate(24_000, 1001), ImageIndex(59)),
            rate(24_000, 1001)
        ),
        "an image's instant"
    );
    assert!(!on_grid(instant(1, 7), rate(60, 1)), "a seventh at 60/s");
    assert!(
        !on_grid(instant((1 << 96) - 1, u32::MAX - 1), rate(1, 1)),
        "the largest numerator at 1/s"
    );
}

#[test]
fn every_shutter_is_valid_and_both_ends_are_included() {
    let checked: Vec<(u32, u32)> = shutters()
        .iter()
        .map(|shutter| (shutter.numerator(), shutter.denominator()))
        .collect();
    assert_eq!(checked, SHUTTERS.to_vec(), "every shutter is valid");
    assert!(checked.contains(&(0, 1)), "closed");
    assert!(checked.contains(&(1, 1)), "fully open");
    assert!(
        checked.contains(&(1, 3)),
        "a share no binary fraction holds"
    );
}

#[test]
fn every_instant_is_valid_and_on_no_image_grid_of_the_matrix() {
    let checked: Vec<(u128, u32)> = instants()
        .iter()
        .map(|at| (at.numerator(), at.denominator()))
        .collect();
    assert_eq!(checked, INSTANTS.to_vec(), "every instant is valid");
    assert!(
        checked.contains(&((1_u128 << 96_u32) - 1, u32::MAX - 1)),
        "the largest numerator"
    );
    assert!(checked.contains(&(1, u32::MAX)), "the largest denominator");
    // On a rate's grid, an instant times the rate is a whole number of images.
    for at in instants() {
        for rate in image_rates() {
            assert!(!on_grid(at, rate), "{at:?} at {rate:?}: off the grid");
        }
    }
}

#[test]
fn every_rate_is_valid_and_the_limits_are_included() {
    let rates: Vec<(u32, u32)> = image_rates()
        .iter()
        .map(|rate| (rate.numerator(), rate.denominator()))
        .collect();
    assert_eq!(rates, IMAGE_RATES.to_vec(), "every rate is valid");
    assert!(rates.contains(&(1, 1)), "lowest rate");
    assert!(
        rates.contains(&(ImageRate::MAX_PER_SECOND, 1)),
        "highest rate"
    );
    assert!(
        rates.contains(&(24_000, 1001)),
        "a rate that is not a whole number"
    );
}

#[test]
fn every_size_is_valid_and_the_limits_are_included() {
    let sizes: Vec<(u32, u32)> = image_sizes()
        .iter()
        .map(|size| (size.width(), size.height()))
        .collect();
    assert_eq!(sizes, IMAGE_SIZES.to_vec(), "every size is valid");
    assert!(sizes.contains(&(1, 1)), "smallest");
    assert!(sizes.contains(&(ImageSize::MAX_SIDE, 1)), "widest");
    assert!(sizes.contains(&(1, ImageSize::MAX_SIDE)), "tallest");
}

#[test]
fn the_indices_include_the_first_and_the_last() {
    let indices: Vec<u64> = image_indices().iter().map(|index| index.0).collect();
    assert_eq!(indices, IMAGE_INDICES.to_vec(), "every index");
    assert!(indices.contains(&0), "first");
    assert!(indices.contains(&u64::MAX), "last");
}

#[test]
fn matches_the_shared_json_matrix() {
    let json: serde_json::Value =
        serde_json::from_str(include_str!("../../../conformance/visual/test-matrix.json"))
            .expect("valid JSON");
    let keys: Vec<&String> = json.as_object().expect("a JSON object").keys().collect();
    assert_eq!(
        keys,
        [
            "image_indices",
            "image_rates",
            "image_sizes",
            "instants",
            "shutters"
        ],
        "every key is read here"
    );
    assert_eq!(
        json["shutters"],
        serde_json::json!(SHUTTERS),
        "same shutters"
    );
    // Integers wider than 32 bits as decimal strings, so that no reader rounds them, every
    // other as a number (`spec/visual-design.md`, section 7, "The matrix's file").
    let as_text: Vec<serde_json::Value> = INSTANTS
        .iter()
        .map(|(numerator, denominator)| serde_json::json!([numerator.to_string(), denominator]))
        .collect();
    assert_eq!(
        json["instants"],
        serde_json::json!(as_text),
        "same instants"
    );
    assert_eq!(
        json["image_rates"],
        serde_json::json!(IMAGE_RATES),
        "same rates"
    );
    assert_eq!(
        json["image_sizes"],
        serde_json::json!(IMAGE_SIZES),
        "same sizes"
    );
    let indices: Vec<String> = IMAGE_INDICES.iter().map(ToString::to_string).collect();
    assert_eq!(
        json["image_indices"],
        serde_json::json!(indices),
        "same indices, as decimal strings"
    );
}

#[test]
fn refuses_every_document_of_the_shared_refusal_corpus() {
    // The spec's refusals (`spec/visual-design.md`, section 7), which `@poyetik/visual-wasm`'s
    // reader refuses each with its reason: this reader holds the file equal to the matrix's
    // constants, so it refuses every document that does not parse to the real file's values,
    // a number written `1e0`, `1.0` or `-0` included (serde_json reads them as floats).
    let real: serde_json::Value =
        serde_json::from_str(include_str!("../../../conformance/visual/test-matrix.json"))
            .expect("valid JSON");
    let spec = include_str!("../../../spec/visual-design.md");
    let block = spec
        .split_once("**The matrix's refusals**")
        .and_then(|(_, after)| after.split_once("```json\n"))
        .and_then(|(_, block)| block.split_once("\n```"))
        .map(|(block, _)| block)
        .expect("the refusals' block");
    let corpus: serde_json::Value = serde_json::from_str(block).expect("valid JSON");
    let refusals = corpus["refusals"].as_array().expect("a list of refusals");
    assert!(refusals.len() >= 30, "the corpus read");
    let accepted: Vec<&str> = refusals
        .iter()
        .map(|refusal| refusal["text"].as_str().expect("a document's text"))
        .filter(|text| {
            serde_json::from_str::<serde_json::Value>(text)
                .ok()
                .as_ref()
                == Some(&real)
        })
        .collect();
    assert_eq!(accepted, Vec::<&str>::new(), "every document refused");
    // A positive control: the real file, written in another layout, is accepted.
    let relaid = serde_json::to_string_pretty(&real).expect("a value writes");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&relaid)
            .ok()
            .as_ref(),
        Some(&real),
        "the real file read back"
    );
}

#[test]
fn matches_where_a_hint_runs_in_the_shared_json_matrix() {
    let json: serde_json::Value =
        serde_json::from_str(include_str!("../../../conformance/test-matrix.json"))
            .expect("valid JSON");
    assert_eq!(
        [
            &json["hint_repository"],
            &json["hint_directories"],
            &json["hint_staged"]
        ],
        [
            &serde_json::json!(HINT_REPOSITORY),
            &serde_json::json!(HINT_DIRECTORIES),
            &serde_json::json!(HINT_STAGED)
        ],
        "same places"
    );
}
