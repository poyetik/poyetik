//! Test WGSL shaders from Rust.
//!
//! The first tool of the WGSL proof suite: shaders held to the same bar as the rest of the
//! code.
//!
//! Its validation ([`validate`], and the command line `wgsl-test validate <file>...`, whose
//! usage `wgsl-test help` prints) is a thin layer over naga, the WGSL compiler and validator
//! of wgpu: naga does all the work of parsing and validating, as its own command line
//! (`naga-cli`) does. The
//! layer only adds what the suite needs around it: the very naga wgpu uses (its version
//! pinned to wgpu's and checked), every rule of naga's validator under naga's default
//! capabilities, naga's narrowest position of the fault rather than the function holding
//! it, and one line per problem, made safe to show by the project's rule
//! (spec/safe-message-vectors.json), under the project's command-line contract. It is meant
//! as a building block of the suite: its harness (below) validates a shader through it
//! before it runs it.
//!
//! A source deeper than naga can read without exhausting its stack, or broader than naga parses in
//! a bounded time, is refused before naga reads it ([`Stage::Depth`], [`Stage::Breadth`]): at most
//! [`Depth::DEFAULT`] and [`Breadth::DEFAULT`] by default, up to [`Depth::MOST`] and
//! [`Breadth::MOST`] where a test asks ([`validate_within`], and [`Gpu::reading_at_most`] and
//! [`Gpu::reading_broad_at_most`] for a device's kernels), naga then reading it on a stack sized
//! from the levels the source reaches, at least 2 MiB. How tall naga's own tree of a valid shader
//! is, its tallest expression in each of its arenas and its longest chain of `if` along `else`
//! branches, is measured after, without recursion, and held to the scan's counts of the source by
//! this crate's tests and the `validate` fuzz target.
//!
//! Every shader declares how far its results are proven, in its own file ([`Tier`]: one line
//! of its opening comments, `// tier: exact`, `measured` or `not-guaranteed`): the command
//! line's `validate` refuses a file that declares none, two, or one otherwise than as written,
//! and a kernel whose shader declares the exact tier has its outputs compared bit for bit,
//! a tolerance refused on values proven exact.
//!
//! Its harness runs a compute kernel from a test ([`Kernel`], roadmap #46 step 3): the buffers the
//! kernel binds are read from its shader ([`Binding`]), each buffer a test gives ([`Data`]) is
//! checked against its binding before anything reaches the GPU, one dispatch runs, and every buffer
//! the kernel may write comes back bit for bit ([`Outputs`]). Every failure wgpu reports is a
//! [`RunError`], never a panic. A source whose HLSL text, as DirectX 12's backend writes it whole
//! before its compiler reads it, would pass the harness's budget is refused on every backend
//! before any compiles it ([`RunError::TranslationTooLarge`]): naga's writer makes the text of some
//! sources grow toward the cube of their size (the WGSL tools workspace's README, "Measurements"),
//! past what a process can allocate.
//!
//! Two limits remain, both wgpu's: it panics itself when the device is lost while it waits for the
//! GPU, and on Metal it takes a command buffer the system aborted as completed, so a run the system
//! stops (a kernel that never ends) may be read back as if it had finished.
//!
//! The tests of a program share one device ([`Gpu::shared`]), on the APIs wgpu's own `WGPU_BACKEND`
//! variable lists when a test is run by hand, every API under `cargo xtask`, whose preflight
//! refuses it, under WebGPU's default limits ([`Limits::WebGpu`]), so that a kernel its tests prove
//! fits the limits every browser grants (whether a browser's own WGSL compiler accepts it is
//! roadmap #46 step 23). A test may also prove its kernels on every adapter of the machine
//! ([`Gpu::every`]), and every report of a device names its adapter (roadmap #46 step 5): the
//! harness needs no display, so it runs headless, on a CI runner's software GPU (lavapipe, which
//! xtask's workflow installs) as on a real one. What proves each of wgpu's APIs: Vulkan runs on
//! lavapipe in CI, Metal on the maintainer's Mac (`cargo xtask check --native`), and DirectX 12 on
//! WARP, Microsoft's software adapter, in CI's Windows job (`cargo xtask check --full --part
//! windows`), whose first green run is roadmap #53 step 2: until then DirectX 12 is only
//! type-checked, by the Windows lints of `cargo xtask check`. On DirectX 12, the harness compiles
//! shaders with FXC, chosen explicitly, never searching the DLL search path for DXC's library, as
//! the GPU renderer does (the choice tested on Windows is roadmap #53 step 3).
//!
//! Kernels chain on buffers that stay on the GPU ([`Buffers`], roadmap #46 step 6): buffers
//! made once, bound to each kernel that uses them, then passes and copies ([`Step`]) in one
//! submission, as a renderer chains them, with any buffer rewritten or read back between
//! submissions; every binding checked as a one-dispatch run checks it, which is the
//! one-pass case of the same path.
//!
//! What a kernel wrote is compared with a reference ([`Outputs::check`], [`Buffers::check`],
//! [`compare()`], roadmap #46 step 4): bit for bit by default, or within a [`Tolerance`]
//! carried with its derivation, `f32` values only; a mismatch ([`Mismatch`]) reports the
//! first difference, its index, the adapter that computed it, both values with their bits,
//! how far apart they are against the bound, and the inputs the test describes at that index,
//! a check naming the binding or the buffer it compared ([`Mismatch::In`]).
//!
//! The crate depends on no crate of the project that holds it, so that it can be published
//! and used alone.

#![forbid(unsafe_code)]
#![deny(clippy::exhaustive_enums)]
#![deny(clippy::exhaustive_structs)]
#![doc(test(attr(forbid(unsafe_code))))]
#![expect(
    clippy::multiple_crate_versions,
    reason = "wgpu's tree holds two versions of syn (zerocopy-derive's beside bytemuck_derive's) \
              and of hashbrown (gpu-allocator's beside naga's), which this crate cannot \
              choose; each pair is a reviewed exception of deny.toml"
)]

extern crate alloc;

#[doc(hidden)]
pub mod cli;
mod compare;
mod depth;
#[doc(hidden)]
pub mod fuzzing;
mod height;
mod layout;
mod mapped;
mod queue;
mod run;
mod safe;
mod statements;
mod tier;
mod translation;
mod validation;

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

pub use compare::{Inputs, Mismatch, Place, Tolerance, Value, Values, compare};
pub use depth::{Breadth, Depth};
#[doc(hidden)]
pub use height::{NagaHeight, naga_height, naga_height_within};
pub use layout::{Access, Binding, Scalar, Size};
pub use run::{
    Bound, BufferId, Buffers, Data, Given, Gpu, Kernel, Limits, Outputs, RunError, Step, Workgroups,
};
pub(crate) use safe::safe_message;
pub use tier::Tier;
pub use validation::{Invalid, Location, Stage, validate, validate_within};
