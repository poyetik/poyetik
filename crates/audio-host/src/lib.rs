//! The Poyetik engine as a host drives it: one patch loaded from its bytes, rendered one
//! block at a time in its render format, through its output stage, its parameters changed at
//! stamped frames ([`Engine`]), and the state behind a C interface ([`Instance`]): the input
//! buffer its caller writes a patch or a parameter's name into, the codes of formats, modes
//! and detectors, the parameter handles of the loaded patch, and the last error message.
//!
//! Safe and target-neutral. The WebAssembly module (`audio-wasm`) is a thin C interface
//! over [`Instance`]: its `unsafe` code stays in that crate, whose tests Miri runs, while
//! the rendering this crate does is proven by its own tests, natively.
//!
//! Natively, every public function of this crate that builds, renders or sets the output
//! stage ([`Engine::new`], [`Engine::process`], [`Engine::set_limiter`],
//! [`Engine::set_protected`], and [`Instance`]'s calls that make them) does float work, and runs in
//! the CPU's default floating-point mode, which the host may have changed (flush-to-zero,
//! another rounding): a native caller makes it inside `fpenv::with_default_mode`
//! (`spec/engine-design.md`, decision 11), as `audio-core`'s entry points require. They take no
//! proof of it, since this crate also builds for WebAssembly, whose floats have no mode: the
//! precondition is prose here until the native host API makes it a type (#32 step 17).

#![no_std]
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
// A public enum that may gain a variant is `#[non_exhaustive]`, so that adding one breaks no
// caller; one that is closed by its decision says why where it is declared.
#![deny(clippy::exhaustive_enums)]
#![deny(clippy::exhaustive_structs)]

extern crate alloc;

mod engine;
mod instance;

pub use engine::{
    Blocks, ChangeError, Engine, LimiterStage, MAX_PENDING_CHANGES, Output, OutputMode, ParamHandle,
};
pub use instance::{Instance, NO_HANDLE};

/// The engine block of the build (`spec/engine-design.md`, decision 2), in frames.
///
/// The one its build names ([`audio_core::NAMED_ENGINE_BLOCK`], set by each build of
/// `pnpm build:wasm`), [`audio_core::BLOCK_SIZE`] when it names none.
pub const ENGINE_BLOCK: usize = match audio_core::NAMED_ENGINE_BLOCK {
    Some(frames) => frames,
    None => audio_core::BLOCK_SIZE,
};

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
