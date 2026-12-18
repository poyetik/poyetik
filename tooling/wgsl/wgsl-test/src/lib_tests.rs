//! Helpers of the crate's tests that more than one module's tests use: a device of a test's
//! own, opened on any adapter of the machine, and an empty submission.

use core::pin::pin;
use core::task::{Context, Waker};

/// A device and its queue of its own, on any adapter of the machine, made as the crate makes
/// every instance ([`described`](crate::run::described)).
pub(crate) fn opened() -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::new(crate::run::described(wgpu::Backends::all()));
    let adapter = ready(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .expect("an adapter");
    ready(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("a device")
}

/// An empty submission's command buffer on `device`.
pub(crate) fn nothing(device: &wgpu::Device) -> wgpu::CommandBuffer {
    device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default())
        .finish()
}

/// The output of `future`, which wgpu's native futures give at their first poll.
fn ready<T>(future: impl Future<Output = T>) -> T {
    match pin!(future)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        core::task::Poll::Ready(output) => output,
        core::task::Poll::Pending => panic!("a native future of wgpu not ready at once"),
    }
}

/// The stack each construct took, in bytes, in a debug build of `Kernel::new` on an Apple
/// M2 Pro (2026-11-30, naga and wgpu 30.0.2, by bisection to 16 KiB; the WGSL tools
/// workspace's README, "Stack a level, by construct", cites this table): a level of an
/// expression of operators, a link of `else if` (four levels), a brace, the most of a
/// declaration (constants), and the most at depth 0 (before a chain of `else if`). The one
/// source of these figures: the depth tests derive the weights from it, the run tests size
/// a planted kernel's stack from it, and the docs that state
/// them are held to it.
pub(crate) const MEASURED: [(&str, u64); 5] = [
    ("expression", 25_693),
    ("link", 40_495),
    ("brace", 40_501),
    ("declaration", 2_662),
    ("depth 0", 118_039),
];

/// The most an ordinary source's parse and validation by naga took on a raw thread of CI's
/// `x86_64` Linux runner, in bytes (2026-12-08, run 48022898963, by 1 KiB: two `else if`
/// links; the README's "Stack of a source's base"); not `Kernel::new`'s fixed cost there.
pub(crate) const LINUX_FIXED: u64 = 133 * 1_024;

/// A storage array the kernels index, the prelude the tests of the lib target share.
pub(crate) const STORAGE: &str = "@group(0) @binding(0) var<storage, read_write> o: array<u32>;\n";

/// A function returning `body`.
pub(crate) fn returning(body: &str) -> String {
    format!("fn f(x: u32) -> u32 {{ return {body}; }}")
}

/// A chain of `operators` products of `x`.
pub(crate) fn chain(operators: usize) -> String {
    format!("x{}", " * x".repeat(operators))
}

/// The one binding of `main` in `source`, which must be valid: the one helper of the crate's
/// tests that reads a kernel's single binding (finding A12-9 of the second deep review of
/// WGSL block 1).
pub(crate) fn only_binding(source: &str) -> crate::layout::Binding {
    let (module, info) =
        validated(source, crate::Depth::DEFAULT, crate::Breadth::DEFAULT).expect("a valid shader");
    let found = crate::layout::bindings(&module, &info, "main").expect("a kernel");
    assert_eq!(found.len(), 1, "one binding: {found:?}");
    found.into_iter().next().expect("one binding")
}

/// [`validate`](crate::validate), keeping what naga built, on the test's thread: the module
/// and what its validator learned of it (which globals each entry point uses), from which
/// the harness reads a kernel's bindings; the scan, then naga's work, as each entry point
/// runs them, the latter on the test's thread rather than on one sized for it.
///
/// # Errors
///
/// Returns the first problem, as [`validate`](crate::validate).
pub(crate) fn validated(
    source: &str,
    depth: crate::Depth,
    breadth: crate::Breadth,
) -> Result<(naga::Module, naga::valid::ModuleInfo), crate::Invalid> {
    let _reached = crate::validation::scanned(source, depth, breadth)?;
    crate::validation::naga_checked(source)
}
