//! Poyetik visual library core: images, exact time, the contract every visual box
//! implements, the exact CPU reference renderer, and the exact display encoding (8-bit
//! sRGB, straight alpha) with its GPU shader (`DISPLAY_WGSL`). The boxes are in
//! `visual-boxes`.
//!
//! A standalone library: it depends on no other part of the project (the audio library
//! included), so it can be used on its own. It is `no_std` and forbids `unsafe`, so it
//! cannot reach the OS, the clock, threads or the GPU: what it renders is deterministic
//! by construction, and it is the exact reference every other renderer (the GPU one
//! included) is measured against.
//!
//! The design decisions are listed in `spec/visual-design.md`.

#![no_std]
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
// Every public enum says beside it why it is open or closed (`spec/visual-design.md`, section
// 15): an open one (`#[non_exhaustive]`) may gain a variant that breaks no caller; a closed one
// gives its reason in its `exhaustive_enums` expectation, so that a new variant breaks every match.
#![deny(clippy::exhaustive_enums)]
#![deny(clippy::exhaustive_structs)]

extern crate alloc;

mod contract;
pub mod coverage;
mod display;
mod error;
mod image;
mod rate;
mod render;
mod time;

pub use contract::{SubpixelPoint, Trace, VisualBox};
pub use coverage::{SUBPIXELS, coverage_to_intensity};
pub use display::{
    ALPHA8_THRESHOLDS, DISPLAY_THRESHOLD_BITS, DISPLAY_WGSL, DisplayImage, SRGB8_THRESHOLDS,
    alpha8, display_bucket_floors, encode_pixels, pixel8, srgb8,
};
pub use error::{Holding, VisualError};
pub use image::{ColorEncoding, Image, ImageSize};
pub use rate::{ImageIndex, ImageRange, ImageRate, Seconds};
pub use render::{render_live_sequence, render_sequence};
pub use time::{Instant, RenderContext, Shutter, TemporalSupport};
