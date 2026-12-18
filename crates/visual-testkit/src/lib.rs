//! Poyetik visual test bench.
//!
//! [`check_laws`] renders a visual box in isolation and checks the laws every visual box
//! must respect. Box crates call it on every box they define, with parameters across
//! their range: a convention, reviewed, until a registry lists the visual boxes as the
//! audio boxes' does (#35 step 23), for nothing yet checks that a new box is listed.
//!
//! Every law is checked at every image rate, image size and image index of the shared
//! visual [`matrix`] (`conformance/visual/test-matrix.json`), each image's instant also under
//! every shutter of the matrix and at another of its rates, and at the matrix's instants on no
//! image grid; then at random cases from a fixed seed, as [`check_laws`] says.
//!
//! The laws:
//! - **determinism**: two fresh instances render bit-identical images;
//! - **history**: an instance renders each image of the matrix, in order, with the same
//!   bits as a fresh instance that renders it alone;
//! - **random access**: an instance renders an image with the same bits as a fresh
//!   instance after rendering the other images of the matrix in reverse order, or
//!   jumping between both ends of the matrix, each image twice in a row (the second time
//!   over other values);
//! - **size change**: an instance renders an image with the same bits, and traces the
//!   points of every size the same way, as a fresh instance after rendering every other
//!   size of the matrix, so that the output depends on the size it renders into and a
//!   trace on its point's size, never on the sizes rendered before;
//! - **overwrite**: rendering overwrites every value, whatever the image held before
//!   (the image is filled with NaN first);
//! - **finite values**: never NaN or infinity, never a subnormal value or -0, and alpha
//!   within `[0, 1]`;
//! - **no heap operation** while rendering, in every pass of every law: no allocation,
//!   reallocation or release (measured by [`CountingAllocator`], which the test binary
//!   must install as its global allocator);
//! - **pure trace**: tracing a point (the first subpixel, the center and the last
//!   subpixel) twice gives the same answer, from a fresh instance or one that rendered
//!   other images;
//! - **temporal support**: a box renders its instant alone (`spec/visual-design.md`,
//!   section 11), so each image's instant renders and traces under every shutter of the
//!   matrix and at another of its rates as in its own context;
//! - **any instant**: the matrix's instants on no image grid are held to every law above but
//!   size change, and one drawn at random, alone in its case, to every law a single instant
//!   can break (history and random access need two), since a stateless box, every box until
//!   #35 step 8, renders any instant, not only an image's (`spec/visual-design.md`,
//!   section 14).

#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]

pub mod generate;
mod laws;
pub mod matrix;
pub mod runner;

pub use alloc_counter::{CountingAllocator, NotCounting, heap_operations_during};
pub use laws::{Factory, check_laws};
/// The property test library the generators and runners are made for, so that every crate
/// of the visual library uses the same version through its test crate.
pub use proptest;

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
