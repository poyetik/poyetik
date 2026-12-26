//! The true-peak limiter's rest figures as the specification states them
//! ([`rest_figures_gate`]).

use core::cmp::Ordering;

use crate::steps::{Failure, verdict};

/// The record of how late the true-peak limiter's rest comes: the frames `audio-core`'s
/// `rests_some_time_after_every_window_and_its_input_given_back` measures after each burst
/// and asserts against the limiter, in the layout `spec/measurements.md` gives it ("The
/// true-peak limiter", step 6, *When*).
pub(crate) const REST_VECTORS: &str = "spec/limiter-rest-vectors.json";

/// The specification that states the rest's figures in its step 6.
pub(crate) const MEASUREMENTS: &str = "spec/measurements.md";

/// The list of known deviations, which states the rest's figures again.
pub(crate) const LIMITATIONS: &str = "spec/limitations.md";

/// The bursts of the record, in its order: the rate in hertz, the frames of the burst and the
/// decibels it goes over the ceiling.
const BURSTS: [(u32, u32, f64); 5] = [
    (48_000, 1, 0.1_f64),
    (48_000, 1, 1.0_f64),
    (48_000, 48_000, 20.0_f64),
    (8_000, 1, 0.1_f64),
    (8_000, 8_000, 20.0_f64),
];

/// What the record measures after one burst, in frames after its last frame: the last gain
/// below 1, the first frame from which every path holds only zeros, and the switch, each
/// before the next, and the frames from each of the first two to the next, which that order
/// keeps above 0.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Rest {
    /// The rate, in hertz.
    hz: u32,
    /// The last frame whose gain is below 1.
    reduced: u32,
    /// The first frame from which every path is at rest.
    zero: u32,
    /// The frame the lookahead asked is taken at.
    switch: u32,
    /// The frames from the first frame at rest to the switch, above 0.
    later: u32,
    /// The frames from the last gain below 1 to the first frame at rest, above 0.
    back: u32,
}

/// The record read in its layout: the date it was measured on, as it states it, and its five
/// rests, in [`BURSTS`]' order.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Record {
    /// The date the record was measured on.
    measured: String,
    /// The rests after each burst.
    rests: [Rest; 5],
}

/// The keys of `object`, sorted.
fn sorted_keys(object: &serde_json::Map<String, serde_json::Value>) -> Vec<&str> {
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

/// The record, if `text` holds exactly its layout:
/// an object of the keys `measured` (a string) and `bursts`, an array of one object per burst
/// of [`BURSTS`], in its order, each of exactly six keys, the ones it reads, its `rate`, `frames`
/// and `over_db` those of the burst and the three counts integers of 32 bits above 0, each
/// before the next: `reduced` before `zero` before `switch`.
fn record_of(text: &str) -> Option<Record> {
    let record: serde_json::Value = serde_json::from_str(text).ok()?;
    let object = record.as_object()?;
    if sorted_keys(object) != ["bursts", "measured"] {
        return None;
    }
    let measured = object.get("measured")?.as_str()?.to_owned();
    let bursts = object.get("bursts")?.as_array()?;
    // Exactly the bursts of the layout: the zip below would stop at the shorter list and read a
    // burst more as absent.
    if bursts.len() != BURSTS.len() {
        return None;
    }
    let read: Vec<Rest> = bursts
        .iter()
        .zip(BURSTS)
        .map(|(burst, (hz, frames, decibels))| {
            let burst = burst.as_object()?;
            let count = |key: &str| {
                u32::try_from(burst.get(key)?.as_u64()?)
                    .ok()
                    .filter(|&count| count > 0)
            };
            let over = burst.get("over_db")?.as_f64()?;
            let (reduced, zero, switch) = (count("reduced")?, count("zero")?, count("switch")?);
            // Each frame before the next: a difference that does not exist, or is 0, is out of
            // the layout.
            let apart = |early: u32, late: u32| late.checked_sub(early).filter(|&gap| gap > 0);
            // Six keys, each read below: no other.
            (burst.len() == 6
                && count("rate")? == hz
                && count("frames")? == frames
                && over.to_bits() == decibels.to_bits())
            .then_some(Rest {
                hz,
                reduced,
                zero,
                switch,
                later: apart(zero, switch)?,
                back: apart(reduced, zero)?,
            })
        })
        .collect::<Option<_>>()?;
    Some(Record {
        measured,
        rests: read.try_into().ok()?,
    })
}

/// `numerator / denominator` (a count above 0) rounded to `digits` decimals (one or two),
/// exactly, in integers: the quotient scaled by `10^digits`, its whole part and remainder, then
/// to the nearest, up from above a half and down from below, a tie refused, since the
/// specification cannot round it.
fn decimals(numerator: u64, denominator: u64, digits: u32) -> Result<String, String> {
    let scale = 10_u128.saturating_pow(digits);
    let scaled = u128::from(numerator).saturating_mul(scale);
    let denominator = u128::from(denominator);
    let whole = scaled.checked_div(denominator).unwrap_or_default();
    let rest = scaled.checked_rem(denominator).unwrap_or_default();
    // One comparison, three outcomes: a tie refused, a remainder above half rounded up, one
    // below kept, so that no case is read twice.
    let rounded = match rest.saturating_mul(2).cmp(&denominator) {
        Ordering::Equal => {
            return Err(format!(
                "{REST_VECTORS}: {numerator}/{denominator} lies on a tie to {digits} \
                 {places}, which the specification cannot round",
                places = if digits == 1 { "decimal" } else { "decimals" }
            ));
        }
        Ordering::Greater => whole.saturating_add(1),
        Ordering::Less => whole,
    };
    let width = usize::try_from(digits).unwrap_or_default();
    Ok(format!(
        "{}.{:0width$}",
        rounded.checked_div(scale).unwrap_or_default(),
        rounded.checked_rem(scale).unwrap_or_default()
    ))
}

/// The seconds `frames` last at `hz`, to two decimals.
fn seconds(frames: u32, hz: u32) -> Result<String, String> {
    decimals(u64::from(frames), u64::from(hz), 2)
}

/// How much later than the first frame at rest the switch comes, in percent to one decimal.
fn lead(rest: Rest) -> Result<String, String> {
    let later = u64::from(rest.later).saturating_mul(100);
    decimals(later, u64::from(rest.zero), 1)
}

/// Every fragment the two texts must state, with the path of the text that states it, from the
/// record: the date it was measured on, and from its rests the graze, one frame 0.1 dB over,
/// and the sustained over, a second 20 dB over, at each rate, and one frame 1 dB over at
/// 48 kHz.
fn fragments(record: &Record) -> Result<Vec<(&'static str, String)>, String> {
    let [graze, one_db, sustained, graze_8, sustained_8] = record.rests;
    let sustained_seconds = seconds(sustained.zero, sustained.hz)?;
    let sustained_lead = lead(sustained)?;
    let sustained_back = seconds(sustained.reduced, sustained.hz)?;
    // The specification gives the sustained over once, for both rates.
    if (&sustained_seconds, &sustained_lead, &sustained_back)
        != (
            &seconds(sustained_8.zero, sustained_8.hz)?,
            &lead(sustained_8)?,
            &seconds(sustained_8.reduced, sustained_8.hz)?,
        )
    {
        return Err(format!(
            "{REST_VECTORS}: the sustained over's figures differ at 48 and 8 kHz, which the \
             specification states once"
        ));
    }
    let switch = seconds(graze.switch, graze.hz)?;
    // The switch less the last gain below 1, in two parts the layout keeps above 0.
    let ahead = decimals(
        u64::from(graze.later).saturating_add(u64::from(graze.back)),
        u64::from(graze.hz),
        1,
    )?;
    let (rest, rest_8) = (
        seconds(graze.zero, graze.hz)?,
        seconds(graze_8.zero, graze_8.hz)?,
    );
    let (graze_lead, graze_lead_8) = (lead(graze)?, lead(graze_8)?);
    let (back, back_8) = (
        seconds(graze.reduced, graze.hz)?,
        seconds(graze_8.reduced, graze_8.hz)?,
    );
    Ok(vec![
        (
            MEASUREMENTS,
            format!(
                "Measured on {} at the default settings and a maximum of 5 ms",
                record.measured
            ),
        ),
        (
            MEASUREMENTS,
            format!(
                "holds only zeros from {rest} s on at 48 kHz ({rest_8} s at 8 kHz) and the switch \
                 comes at {switch} s, {graze_lead}% later ({graze_lead_8}% at 8 kHz)"
            ),
        ),
        (
            MEASUREMENTS,
            format!(
                "after one frame 1 dB over, at 48 kHz, from {} s, {}% later",
                seconds(one_db.zero, one_db.hz)?,
                lead(one_db)?
            ),
        ),
        (
            MEASUREMENTS,
            format!(
                "after a second 20 dB over, from {sustained_seconds} s, {sustained_lead}% later"
            ),
        ),
        (
            MEASUREMENTS,
            format!(
                "{back} s after the one frame 0.1 dB over at 48 kHz ({back_8} s at 8 kHz), {ahead} s \
                 before the switch, and {sustained_back} s after the second 20 dB over"
            ),
        ),
        (
            LIMITATIONS,
            format!(
                "the switch coming {graze_lead}% later after one frame 0.1 dB over the ceiling at \
                 48 kHz ({rest} s against {switch} s at the default settings; {graze_lead_8}%, \
                 {rest_8} s, at 8 kHz), {sustained_lead}% later after a second 20 dB over"
            ),
        ),
        (
            LIMITATIONS,
            format!("({back} s after that 0.1 dB over at 48 kHz, {back_8} s at 8 kHz)"),
        ),
    ])
}

/// `text` with every run of white space made one space, so that a rewrap changes nothing.
fn joined(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Checks that `spec/measurements.md` and `spec/limitations.md` (`measurements`,
/// `limitations`) state the true-peak limiter's rest figures as the record gives them
/// (`record`, the text of [`REST_VECTORS`]): the date it was measured on, each second and each
/// share, rounded in integers
/// ([`decimals`]), the switch of each rate the same after every burst, and each fragment read
/// whole across the lines its paragraph wraps it on, so that #24 step 303 holds the figures
/// without making the two texts any crate's test data, whose change would widen its mutation
/// testing.
///
/// # Errors
///
/// Returns a record not in its layout, a rate whose bursts give two switches, a figure on a
/// tie, a sustained over whose figures differ at the two rates, and every fragment a text
/// does not state.
pub(crate) fn rest_figures_gate(
    measurements: &str,
    limitations: &str,
    record: &str,
) -> Result<(), Failure> {
    let context = "the rest's figures";
    let Some(read) = record_of(record) else {
        return verdict(
            context,
            vec![format!(
                "{REST_VECTORS} is not in the layout {MEASUREMENTS} gives it (step 6, When)"
            )],
        );
    };
    let [graze, one_db, sustained, graze_8, sustained_8] = read.rests;
    if graze.switch != one_db.switch
        || graze.switch != sustained.switch
        || graze_8.switch != sustained_8.switch
    {
        return verdict(
            context,
            vec![format!(
                "{REST_VECTORS}: the bursts of one rate give two switches, which come at the \
                 same frame after every burst"
            )],
        );
    }
    let fragments = match fragments(&read) {
        Ok(fragments) => fragments,
        Err(problem) => return verdict(context, vec![problem]),
    };
    let (measurements, limitations) = (joined(measurements), joined(limitations));
    let problems = fragments
        .into_iter()
        .filter(|(path, fragment)| {
            let text = if *path == MEASUREMENTS {
                &measurements
            } else {
                &limitations
            };
            !text.contains(fragment.as_str())
        })
        .map(|(path, fragment)| {
            format!("{path} does not state \"{fragment}\", as the record gives it")
        })
        .collect();
    verdict(context, problems)
}

#[cfg(test)]
#[path = "rest_figures_tests.rs"]
mod tests;
