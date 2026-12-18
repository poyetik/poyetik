//! The C interface exported by the WebAssembly module.
//!
//! Protocol, for one module instance (one engine):
//!
//! 1. `engine_input(len)` ([`engine_input`]) returns where to write the `len` bytes of a patch,
//!    or null for a patch longer than [`engine_max_patch_bytes`], so that the module memory
//!    never grows for a patch the engine would refuse anyway; the caller refuses such a patch
//!    first.
//! 2. Optionally, before the load, [`engine_output`] sets the output stage every later load
//!    builds (raw by default), with its limiter's settings; on failure, the message functions
//!    explain it.
//! 3. `engine_load(rate, format)` ([`engine_load`]) loads it, to render in the render format
//!    of code `format` (0 binary64, 1 binary64 given as binary32, 2 binary32); on failure,
//!    [`engine_message_ptr`] and [`engine_message_len`] locate a UTF-8 explanation.
//! 4. [`engine_process`] renders the next block and returns where it is:
//!    [`engine_channels`] × [`engine_block_size`] samples, channel after channel: `f64`
//!    samples (8 bytes) in binary64, `f32` samples (4 bytes) in the two binary32 formats.
//!
//! Once a patch is loaded, [`engine_param`] resolves a parameter of one of its boxes, named in the
//! input buffer, into a handle, and [`engine_change`] stamps a value for it at an absolute frame of
//! the render, queued until the block it acts in; [`engine_limiter`] and [`engine_protect`] change
//! the loaded engine's limiter live; at any time, [`engine_latency`] gives its output stage's
//! latency, [`engine_subnormals`] observes what the arithmetic of the calling thread does with
//! subnormal numbers (a browser may run it in a hardware flush mode), and [`engine_replaced`]
//! locates what the output stage replaced since the load: how many non-finite samples, and the
//! first of them (`spec/engine-design.md`, decision 12).
//!
//! What invalidates each address returned (each function's doc says it too):
//!
//! - [`engine_input`]'s, the input buffer: the next [`engine_input`] that returns an address,
//!   which may move it; one that returns null and [`engine_load`], which reads the buffer,
//!   leave it in place.
//! - [`engine_message_ptr`]'s, with [`engine_message_len`]: the next call that records an
//!   outcome, [`engine_load`], [`engine_output`], [`engine_limiter`] or [`engine_protect`],
//!   which empties the message or writes a new one, which may move it.
//! - [`engine_process`]'s, the block rendered: the next [`engine_process`], which writes
//!   the next block there, and the next [`engine_load`], which frees the loaded engine and
//!   its blocks, whether it loads another or fails.
//! - [`engine_replaced`]'s words: the next call into the module, whichever it is. The words
//!   are a field of the module's one instance, which every call takes exclusively, so that in
//!   Rust's model no address into it an earlier call returned survives a call (Miri holds the
//!   tests to it); the address itself is the same at every call, since the instance never
//!   moves, and the next [`engine_replaced`] rewrites the words there.
//!
//! An address stays valid when the memory grows, but a view of the memory does not: a
//! call that may allocate (a load, a refusal's message, the input buffer) may grow it, which
//! detaches every view made before. So the caller copies what it needs and never keeps a
//! view of the memory across calls.
//!
//! Before anything else, the caller checks [`engine_abi_version`]: a module with another
//! version is a different interface. Every function returns an unsigned 32-bit value
//! (addresses and lengths included), which JavaScript receives as a signed `i32`: values
//! from 2^31 on must be read back as unsigned.
//!
//! A trap (a bug, or memory exhausted) aborts the call in progress and leaves this
//! instance in an unknown state: the caller must not use it again, and loads the patch
//! into a new instance instead.
//!
//! The only `unsafe` here is `#[unsafe(no_mangle)]`, which gives each function a fixed
//! export name, and the tests that use the pointers exactly as JavaScript does.

#![expect(
    unsafe_code,
    reason = "the exported C interface: `#[unsafe(no_mangle)]` and pointer-level tests"
)]

use std::sync::{Mutex, MutexGuard, PoisonError};

use audio_core::SubnormalArithmetic;

use audio_host::Instance;

/// Identity and version of this interface.
///
/// `0x5059` ("PY") in the high 16 bits, so that a module exporting a function of the
/// same name by chance is not mistaken for an engine; the version in the low 16 bits,
/// changed whenever a function is added, removed or changes meaning, so that a caller
/// never drives a module it does not understand.
pub const ABI_VERSION: u32 = 0x5059_0006;

/// The version of this interface, [`ABI_VERSION`].
#[unsafe(no_mangle)]
pub const extern "C" fn engine_abi_version() -> u32 {
    ABI_VERSION
}

// The lock below never waits: without WebAssembly threads (no `atomics` target feature),
// std's `Mutex` cannot block. Built with them, it would become a real lock taken by
// `engine_process` on the audio thread: such a build is refused until the instance is
// reached without a lock (lock-free handles, #32 step 11). Threads need a nightly toolchain
// (a std rebuilt with atomics), which is also the only one exposing this `cfg`: the pinned
// nightly sets it from `-C target-feature=+atomics` alone, std not rebuilt, and this guard
// then stops the build; the stable toolchain ignores the feature with a warning and builds
// a module whose memory is not shared, where the lock still cannot block.
#[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
compile_error!(
    "audio-wasm with WebAssembly atomics: the instance lock could block the audio thread; reach the instance without a lock first (#32 step 11)"
);

// The browser hashes this module's renders as strict (`renderHash` of the binding, given
// the strict mode by its callers), and this interface does not export the mode: a module
// built with any arithmetic option (`--cfg poyetik_math=...`, or a later one) would have
// its renders hashed under a mode they were not computed in. Derived from the math layer's
// own `MODE`, so that every option is refused, and refused until the mode is exported
// (`spec/engine-design.md`, decision 10, rule 4).
const _: () = assert!(
    audio_core::MODE.bits() == audio_core::ArithmeticMode::STRICT.bits(),
    "audio-wasm is built in the strict arithmetic mode only: the browser hashes its renders as strict; export the mode through the C interface first (decision 10, rule 4)"
);

/// The state of this module instance.
static INSTANCE: Mutex<Instance> = Mutex::new(Instance::new());

/// Locks the state of this module instance.
///
/// A panic aborts the WebAssembly module, so the lock is never actually poisoned.
fn instance() -> MutexGuard<'static, Instance> {
    INSTANCE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Largest patch the engine reads, in bytes.
///
/// It is [`audio_patch::MAX_PATCH_BYTES`], the limit of the patch format. The caller refuses a
/// longer patch before calling [`engine_input`], which refuses it too (null), so that the module
/// memory (never given back) never grows to hold it.
#[unsafe(no_mangle)]
pub const extern "C" fn engine_max_patch_bytes() -> usize {
    audio_patch::MAX_PATCH_BYTES
}

/// Makes the input buffer `len` bytes long and returns its address, for the caller to
/// write a patch into; null for a length above [`engine_max_patch_bytes`], the buffer then
/// left as it was.
///
/// The address is valid until the next `engine_input` that returns one, which may move the
/// buffer; [`engine_load`] reads the buffer and leaves it in place.
#[unsafe(no_mangle)]
pub extern "C" fn engine_input(len: usize) -> *mut u8 {
    instance()
        .input(len)
        .map_or(core::ptr::null_mut(), <[u8]>::as_mut_ptr)
}

/// Loads the patch in the input buffer at `rate` hertz, rendering in the render format of
/// code `format` (its index in `audio_core::RenderFormat::ALL`): 1 on success, 0 on failure.
///
/// [`engine_message_ptr`] and [`engine_message_len`] locate the explanation of a failure.
#[unsafe(no_mangle)]
pub extern "C" fn engine_load(rate: u32, format: u32) -> u32 {
    u32::from(instance().load(rate, format))
}

/// Sets the output stage every later load builds, the loaded engine keeping its own: 1 on
/// success, 0 on failure.
///
/// The mode of code `mode` (0 raw without a limiter, 1 protected, 2 switchable), and for a
/// mode with a limiter, its stage: the maximum lookahead in milliseconds and the detector of
/// code `detector` (0 standard, 1 precise, 2 mastering), which fix its latency, and the
/// limiter's settings, a ceiling in dBTP, a lookahead and a release in milliseconds, an
/// adaptivity from 0 to 1; a raw stage reads none of them. Refused for an unknown mode or
/// detector, a value out of its range, and a lookahead above the maximum;
/// [`engine_message_ptr`] and [`engine_message_len`] locate the explanation of a refusal.
#[unsafe(no_mangle)]
pub extern "C" fn engine_output(
    mode: u32,
    maximum_lookahead: f64,
    detector: u32,
    ceiling: f64,
    lookahead: f64,
    release: f64,
    adaptivity: f64,
) -> u32 {
    u32::from(instance().output(
        mode,
        maximum_lookahead,
        detector,
        ceiling,
        lookahead,
        release,
        adaptivity,
    ))
}

/// Changes the loaded engine's limiter, live: 1 on success, 0 on failure.
///
/// A ceiling in dBTP, a lookahead and a release in milliseconds, an adaptivity from 0 to 1;
/// refused when no engine is loaded or its stage is raw, for a value out of its range, and
/// for a lookahead above the loaded engine's maximum; [`engine_message_ptr`] and
/// [`engine_message_len`] locate the explanation of a refusal. The stage stored for later
/// loads ([`engine_output`]) keeps its own settings.
#[unsafe(no_mangle)]
pub extern "C" fn engine_limiter(
    ceiling: f64,
    lookahead: f64,
    release: f64,
    adaptivity: f64,
) -> u32 {
    u32::from(instance().limiter(ceiling, lookahead, release, adaptivity))
}

/// Switches the loaded engine's limiter toward protected (1) or raw (0), by a crossfade: 1
/// on success, 0 on failure.
///
/// Refused when no engine is loaded or its stage is raw, when its stage is protected and
/// told raw (a protected stage stays protected), and for a code other than 0 or 1;
/// [`engine_message_ptr`] and [`engine_message_len`] locate the explanation of a refusal.
#[unsafe(no_mangle)]
pub extern "C" fn engine_protect(protected: u32) -> u32 {
    u32::from(instance().protect(protected))
}

/// Resolves a parameter of the box `node` of the loaded patch into its handle.
///
/// The parameter is named by the input buffer (UTF-8, written through [`engine_input`]); the
/// handle is for [`engine_change`], or `audio_host::NO_HANDLE` (`u32::MAX`) on failure,
/// explained by [`engine_message_ptr`] and [`engine_message_len`].
///
/// The same parameter has the same handle until the next load, which voids every handle given
/// before it; no instance gives a handle twice. Refused when no engine is loaded, for a name
/// that is not UTF-8, a box or a parameter the patch does not have, and once every handle of
/// the instance is given. Looks the name up: called outside the audio thread.
#[unsafe(no_mangle)]
pub extern "C" fn engine_param(node: u32) -> u32 {
    instance().param(node)
}

/// Stamps `value` for the parameter of handle `handle` ([`engine_param`]) at the absolute
/// frame `frame` of the loaded engine's render: 1 when queued, 0 when refused.
///
/// The frame is counted from the render's frame 0 at its rate. It ramps over `ramp`
/// microseconds when `ramped` is 1, a ramp beyond [`audio_core::MAX_RAMP_MICROSECONDS`] being
/// that one, over its parameter's own ramp when it is 0. The value is taken at the
/// parameter's boundary (`spec/engine-design.md`, decision 5): one that is not finite is
/// ignored, one outside the range clamped to it, one below 2^-126 in magnitude a zero of its
/// sign. A refusal is explained by [`engine_message_ptr`] and [`engine_message_len`].
///
/// Queued until the block it acts in, by frame, after the changes stamped earlier at its
/// frame; one whose frame was processed already acts at the next block's first frame.
/// Refused when no engine is loaded, for a handle the loaded engine did not give, a code
/// other than 0 or 1 for `ramped`, and when `audio_host::MAX_PENDING_CHANGES` changes are
/// pending. Does not use the heap when it succeeds.
#[unsafe(no_mangle)]
pub extern "C" fn engine_change(
    handle: u32,
    frame: u64,
    value: f64,
    ramped: u32,
    ramp: u64,
) -> u32 {
    u32::from(instance().change(handle, frame, value, ramped, ramp))
}

/// The latency of the loaded engine's output stage, in frames; 0 when it is raw or none is
/// loaded.
#[unsafe(no_mangle)]
pub extern "C" fn engine_latency() -> usize {
    instance().latency()
}

/// Whether the loaded engine's limiter has a lookahead pending: 1 if it has, else 0.
///
/// 0 also when none is loaded or its stage is built raw, without a limiter. Pending from the
/// set until the limiter's next rest, the next frame when it is at rest, else `K` frames
/// after the later of its last need and a release or an adaptivity of another pace set since
/// (`spec/engine-design.md`, decision 12). Does not use the heap.
#[unsafe(no_mangle)]
pub extern "C" fn engine_lookahead_pending() -> u32 {
    u32::from(instance().lookahead_pending())
}

/// Address of the UTF-8 message explaining the last failed call.
///
/// Valid, with [`engine_message_len`], until the next call that records an outcome:
/// [`engine_load`], [`engine_output`], [`engine_limiter`] or [`engine_protect`], which
/// empties the message or writes a new one, which may move it.
#[unsafe(no_mangle)]
pub extern "C" fn engine_message_ptr() -> *const u8 {
    instance().message().as_ptr()
}

/// Length in bytes of the message explaining the last failed call; 0 after a success.
#[unsafe(no_mangle)]
pub extern "C" fn engine_message_len() -> usize {
    instance().message().len()
}

/// Number of output channels of the loaded engine; 0 when none is loaded.
#[unsafe(no_mangle)]
pub extern "C" fn engine_channels() -> usize {
    instance().channels()
}

/// Number of frames per block: the engine block this module is built for
/// ([`audio_host::ENGINE_BLOCK`]).
#[unsafe(no_mangle)]
pub const extern "C" fn engine_block_size() -> usize {
    audio_host::ENGINE_BLOCK
}

/// Renders the next block and returns the address of its planar samples, in bytes.
///
/// Valid until the next `engine_process`, which writes the next block there, and the next
/// [`engine_load`], which frees the loaded engine and its blocks, whether it loads another
/// or fails. With no engine loaded there is no sample to read ([`engine_channels`] is 0).
#[unsafe(no_mangle)]
pub extern "C" fn engine_process() -> *const u8 {
    instance().process().as_ptr()
}

/// What the arithmetic of the calling thread does with subnormal numbers, observed now.
///
/// Observed by `audio_core::SubnormalArithmetic::observe`, written as four bits
/// (`subnormals_code`): 15 is IEEE arithmetic, the engine's own; anything else means a hardware
/// flush mode of the caller's thread reaches the module's arithmetic.
#[unsafe(no_mangle)]
pub extern "C" fn engine_subnormals() -> u32 {
    subnormals_code(SubnormalArithmetic::observe())
}

/// Address of what the output stage of the loaded engine replaced since the load, as four
/// `u32` words (`spec/engine-design.md`, decision 12).
///
/// The words: how many non-finite samples (saturating at `u32::MAX`), the low then the high
/// 32 bits of the frame of the first, and its channel; four zeros when none was, or none is
/// loaded.
///
/// The address is the same at every call, since the words are a field of the module's one
/// instance, which never moves; the words are valid until the next call into the module,
/// whichever it is, which takes the instance exclusively: read them before any other call.
/// Only the next `engine_replaced` rewrites them, with what was replaced by then.
#[unsafe(no_mangle)]
pub extern "C" fn engine_replaced() -> *const u32 {
    instance().replaced_report()
}

/// `arithmetic` written as four bits, each set when subnormals are kept: 1 binary32
/// operands, 2 binary32 results, 4 binary64 operands, 8 binary64 results.
fn subnormals_code(arithmetic: SubnormalArithmetic) -> u32 {
    [
        (arithmetic.binary32.operands, 0_u32),
        (arithmetic.binary32.results, 1),
        (arithmetic.binary64.operands, 2),
        (arithmetic.binary64.results, 3),
    ]
    .into_iter()
    .map(|(kept, bit)| u32::from(kept) << bit)
    .sum()
}

#[cfg(test)]
#[path = "ffi_tests.rs"]
mod tests;
