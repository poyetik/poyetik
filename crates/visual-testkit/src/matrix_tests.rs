//! Tests of `matrix.rs`.

use visual_core::{ImageRate, ImageSize};

use super::{
    HINT_DIRECTORIES, HINT_REPOSITORY, HINT_STAGED, IMAGE_INDICES, IMAGE_RATES, IMAGE_SIZES,
    INSTANTS, SHUTTERS, image_indices, image_rates, image_sizes, instants, shutters,
};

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
            // Below 2⁹⁶ × 2³² and 2³² × 2³²: neither product overflows.
            let images = at
                .numerator()
                .checked_mul(u128::from(rate.numerator()))
                .expect("below 2^128");
            let period = u128::from(at.denominator())
                .checked_mul(u128::from(rate.denominator()))
                .expect("below 2^64");
            assert_ne!(
                images.checked_rem(period),
                Some(0),
                "{at:?} at {rate:?}: off the grid"
            );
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
    // Numerators past 2⁶⁴, as decimal strings, so that no reader rounds them.
    let as_text: Vec<[String; 2]> = INSTANTS
        .iter()
        .map(|(numerator, denominator)| [numerator.to_string(), denominator.to_string()])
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
    assert_eq!(
        json["image_indices"],
        serde_json::json!(IMAGE_INDICES),
        "same indices"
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
