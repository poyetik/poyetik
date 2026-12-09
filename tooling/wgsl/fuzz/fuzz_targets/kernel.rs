//! `Kernel::new` over any source, on one device opened once: a kernel or an error, never a
//! panic.
#![no_main]
#![forbid(unsafe_code)]

use libfuzzer_sys::fuzz_target;
use wgsl_test::{Gpu, Kernel};

fuzz_target!(|data: &[u8]| {
    let Ok(source) = core::str::from_utf8(data) else {
        return;
    };
    #[expect(
        clippy::expect_used,
        reason = "a run with no device fuzzes nothing: it stops at its first input, naming why"
    )]
    let gpu = Gpu::shared().expect("a device to compile kernels on");
    drop(Kernel::new(gpu, source, "main"));
});
