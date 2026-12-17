//! `validate` over any source, and `validate_within` at small limits derived from it: it never
//! panics or aborts, a source accepted within limits at most the defaults is accepted at them, and
//! naga's own tree of a source accepted within a depth is no taller than the depth promises
//! (findings M05 and D16-n4 of the fourth catch-up deep review of the WGSL trains): its tallest
//! expression at most the depth and one, a name a `let` gives read as a leaf, as naga's writers
//! read it (finding L4-1 of the light review of that review's fixes), its chains of `if` along
//! their `else` branches at most `Depth::branches`.
//!
//! The input is the source itself, so that a shader is a seed as it is written; the limits
//! come from its length and its bytes, so that every input is also tried within limits
//! smaller than the defaults.
#![no_main]
#![forbid(unsafe_code)]

use libfuzzer_sys::fuzz_target;
use wgsl_test::{Breadth, Depth, naga_height_within, validate, validate_within};

/// The largest depth tried: small, so that the limits refuse many inputs and the scan that
/// enforces them is fuzzed as much as naga.
const DEPTHS: u32 = 64;

/// The largest breadth tried, as small for the same reason.
const BREADTHS: u32 = 4096;

fuzz_target!(|data: &[u8]| {
    let Ok(source) = core::str::from_utf8(data) else {
        return;
    };
    let length = u32::try_from(data.len()).unwrap_or(u32::MAX);
    let sum = data
        .iter()
        .fold(0_u32, |sum, &byte| sum.wrapping_add(u32::from(byte)));
    let at_most = |value: u32, largest: u32| value.checked_rem(largest)?.checked_add(1);
    let (Some(depth), Some(breadth)) = (
        at_most(length, DEPTHS).and_then(Depth::at_most),
        at_most(sum, BREADTHS).and_then(Breadth::at_most),
    ) else {
        return;
    };
    let at_defaults = validate(source);
    if validate_within(source, depth, breadth).is_ok() {
        assert!(
            at_defaults.is_ok(),
            "accepted within smaller limits, refused at the defaults"
        );
        let measured = naga_height_within(source, depth, breadth);
        assert!(measured.is_ok(), "accepted, then refused: {measured:?}");
        let Ok(height) = measured else {
            return;
        };
        let levels = depth.levels();
        assert!(
            height.expressions() <= levels.saturating_add(1),
            "naga's tallest expression {} past a depth of {levels}",
            height.expressions()
        );
        assert!(
            height.branches() <= depth.branches(),
            "a chain of {} if past a depth of {levels}",
            height.branches()
        );
    }
});
