//! Helpers of the crate's tests that more than one module's tests use: a device of a test's
//! own, opened on any adapter of the machine, an empty submission, and a chain of named
//! constants with the length of its whole HLSL text, counted apart from the budget.

use core::fmt::Write as _;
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

/// Each construct exactly at its default limit, in a valid module, counted by hand: the
/// entry point's `fn` and its two `var` are declarations too.
pub(crate) fn at_the_limit() -> [(&'static str, String); 8] {
    let main = "@compute @workgroup_size(1) fn main() { var x = 0u; var v = vec4<u32>(x); ";
    let joined = |range: core::ops::Range<u32>, line: &dyn Fn(u32) -> String| {
        range.map(line).collect::<Vec<_>>().concat()
    };
    let previous = |index: u32| index.saturating_sub(1);
    [
        // 4,096 operators in one expression.
        ("binary", format!("{main}x = x{}; }}", " * x".repeat(4_096))),
        ("prefix", format!("{main}x = {}x; }}", "~".repeat(4_096))),
        (
            "swizzle",
            format!("{main}v = v{}; }}", ".xyzw".repeat(4_096)),
        ),
        // 1,024 links, a quarter of the depth.
        (
            "else if",
            format!(
                "{main}if x == 0u {{ x = 1u; }}{} }}",
                joined(1..1_025, &|index| format!(
                    " else if x == {index}u {{ x = 2u; }}"
                ))
            ),
        ),
        // 4,093 functions, `main` and its two `var`.
        (
            "functions",
            format!(
                "{}fn f0() -> u32 {{ return 1u; }}\n{main}x = f4092(); }}",
                joined(1..4_093, &|index| format!(
                    "fn f{index}() -> u32 {{ return f{}(); }}\n",
                    previous(index)
                ))
            ),
        ),
        // 4,092 structures, a global `var`, `main` and its two `var`.
        (
            "structures",
            format!(
                "struct S0 {{ a: u32 }}\n{}var<private> s: S4091;\n{main}x = 1u; }}",
                joined(1..4_092, &|index| format!(
                    "struct S{index} {{ a: S{} }}\n",
                    previous(index)
                ))
            ),
        ),
        // 4,093 `array`, `main` and its two `var`.
        (
            "inferred types",
            format!(
                "{main}let a0 = array(x); {} }}",
                joined(1..4_093, &|index| format!(
                    "let a{index} = array(a{});",
                    previous(index)
                ))
            ),
        ),
        // 2,046 `const` with an `array` each, one alone, `main` and its two `var`: each
        // `const` of an array counting two, one alone completes the 4,096.
        (
            "constants",
            format!(
                "const Z = 0u;\nconst A0 = array(1u);\n{}{main}x = 1u; }}",
                joined(1..2_046, &|index| format!(
                    "const A{index} = array(A{});\n",
                    previous(index)
                ))
            ),
        ),
    ]
}

/// The longest chain of `if` along their `else` branches that naga's tree of a source within
/// `depth` holds ([`NagaHeight::if_chain`](crate::NagaHeight::if_chain)), exactly: a quarter
/// of the depth, rounded down, as links of `else if`, and one `if` more for each brace naga
/// lets nest, the `if`s no link pays for, as `else { if … }`, which naga's tree does not tell
/// from `else if` and the scan bounds by its braces, the innermost a short-circuit `&&` or
/// `||`.
pub(crate) const fn if_chain_within(depth: crate::Depth) -> u32 {
    crate::depth::links_within(depth.levels()).saturating_add(crate::depth::UNLINKED_IFS)
}

/// Writes `line` to the test program's standard error at once, past libtest's capture, which
/// takes the print macros alone: what a test that aborts the whole harness (an allocation
/// refused, a stack overrun) still leaves in the log, so that the Windows job, whose first
/// runs end so on WARP (roadmap #53 step 2), names the work it ended in.
pub(crate) fn trace(line: &str) {
    use std::io::Write as _;
    // A trace that cannot be written changes no test's outcome.
    drop(writeln!(std::io::stderr(), "wgsl-test trace: {line}"));
}

/// Installs, once, a panic hook that traces each panic's message ([`trace`]) before the
/// default hook runs, so that a failure is in the log even when the harness aborts before it
/// prints the failures it captured.
pub(crate) fn live_panics() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            trace(&format!("panicked: {info}"));
            default(info);
        }));
    });
}

#[test]
fn traces_a_panic_live_and_still_fails_the_test() {
    live_panics();
    live_panics();
    let failed = std::thread::spawn(|| panic!("a planted failure"))
        .join()
        .err()
        .and_then(|payload| payload.downcast_ref::<&str>().copied());
    assert_eq!(failed, Some("a planted failure"), "unwound as before");
}

/// A sink of the test's own that counts every byte written, apart from the budget's
/// [`crate::translation::Counting`]: it takes every write while its count is at most `cap`,
/// and refuses each after the first that takes it past `cap`, so that the writer stops there
/// and a test counts a text larger than any budget it holds only up to past that budget.
struct Tally {
    /// The bytes written.
    bytes: u64,
    /// The count past which it refuses the next write.
    cap: u64,
}

impl core::fmt::Write for Tally {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        if self.bytes > self.cap {
            return Err(core::fmt::Error);
        }
        self.bytes = self
            .bytes
            .saturating_add(u64::try_from(text.len()).map_err(|_| core::fmt::Error)?);
        Ok(())
    }
}

/// A kernel declaring a chain of `count` named constants of nested arrays, each the array of
/// the one before, which naga 30.0.2's HLSL writer writes in a text growing toward the cube
/// of `count` (the WGSL tools workspace's README, "Measurements").
pub(crate) fn constants_chain(count: u32) -> String {
    let chained = (1..count).fold(String::new(), |mut chained, index| {
        // Writing into a `String` cannot fail.
        let _ = writeln!(
            chained,
            "const A{index} = array(A{});",
            index.saturating_sub(1)
        );
        chained
    });
    format!("const A0 = array(1u);\n{chained}@compute @workgroup_size(1) fn main() {{ }}\n")
}

/// The bytes of the HLSL text naga's writer makes of `source`, a kernel `main` that binds
/// nothing, has one entry point and no override, under the options of the budget, counted
/// whole up to `cap` and past it at the write that passes it: naga's writer called by the test
/// itself into a [`Tally`], on a stack the source's levels size, as the kernel's walks run.
/// A count at most `cap` is the whole text's; a count past `cap` says only that the text
/// passes it. Apart from [`crate::translation::Counting`],
/// [`crate::translation::passes`] and [`crate::translation::written`]: a cheat in any of them leaves this count as it is.
pub(crate) fn tallied(source: &str, cap: u64) -> u64 {
    let stack = crate::validation::scanned(source, crate::Depth::DEFAULT, crate::Breadth::MOST)
        .expect("a source the scan accepts");
    let mut tally = Tally { bytes: 0, cap };
    let mut done = Err("the work did not run".to_owned());
    crate::depth::on_deep_stack(
        stack,
        &mut || {
            done = crate::validation::naga_checked(source)
                .map_err(|refused| refused.to_string())
                .and_then(|(module, info)| {
                    assert_eq!(
                        (module.entry_points.len(), module.overrides.len()),
                        (1, 0),
                        "one entry point and no override: no module of its own for the writer"
                    );
                    let given = crate::translation::options(&[], &wgpu::Limits::default());
                    let pipeline = naga::back::hlsl::PipelineOptions {
                        entry_point: Some((naga::ShaderStage::Compute, "main".to_owned())),
                    };
                    naga::back::hlsl::Writer::new(&mut tally, &given, &pipeline)
                        .write(&module, &info, None)
                        .map(drop)
                        .map_err(|refused| refused.to_string())
                });
        },
        crate::depth::spawned,
    )
    .expect("a thread");
    if tally.bytes <= cap {
        assert_eq!(done, Ok(()), "written whole, within the cap");
    }
    tally.bytes
}
