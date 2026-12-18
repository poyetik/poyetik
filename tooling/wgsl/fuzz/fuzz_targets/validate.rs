//! `validate` over any source, and naga's measure within small limits derived from it, as
//! `wgsl_test::fuzzing::validate_holds` holds them: its doc says what, and that crate's tests
//! measure it.
//!
//! The input is the source itself, so that a shader is a seed as it is written.
#![no_main]
#![forbid(unsafe_code)]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let verdict = wgsl_test::fuzzing::validate_holds(data);
    assert!(
        verdict.is_ok(),
        "what the validate target holds: {verdict:?}"
    );
});
