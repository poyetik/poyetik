//! Offline renderer and conformance checker.
//!
//! A **conformance case** is a JSON file holding a sample rate and a duration in frames,
//! with its patch in a file of its own. `audio-cli` renders cases offline with the native
//! engine, in every render format (`render --format` chooses one), writes WAV files, and
//! compares render hashes with the reference hashes of `conformance/references.json` and
//! the algorithm versions of their box types with `conformance/algorithms.json`, and renders
//! the live vector (`conformance/live.json`, the limiter's settings changed between engine
//! blocks, the boxes' parameters stamped at frames inside them) in every render format
//! against `conformance/live-references.json`: three files only `bless` may change.
//!
//! It runs on `x86_64` and aarch64 only: it renders in the CPU's default
//! floating-point mode (`fpenv`, `spec/engine-design.md` decision 11), and another
//! architecture refuses to build until its mode is set there.

#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]

extern crate alloc;

mod case;
mod cli;
mod files;
#[macro_use]
mod hint;
mod json;
mod record;
mod status;
mod wav;

pub use case::{CaseError, MAX_FRAMES, Prepared, Rendered, RenderedSamples, prepare_case};
pub use cli::{BestEffort, CliError, MAX_CASE_BYTES, MAX_REFERENCES_BYTES, USAGE, arguments, run};
pub use files::{Disk, Files};
pub use wav::{HEADER_LEN, wav_header};

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "host_modes_tests.rs"]
mod host_modes_tests;
