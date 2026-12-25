//! Tests of the validation: a valid shader accepted, and each stage's refusal reported on one
//! line at the position of its problem.

use core::fmt::Write as _;

use super::{
    Invalid, Location, MOST_ADDRESSABLE, Stage, addressable, caught, excerpt, narrowest, one_line,
    validate, validate_spawned,
};
use crate::Depth;
use crate::tests::at_the_limit;

/// A compute shader valid under naga's default capabilities.
const VALID: &str = "@group(0) @binding(0) var<storage, read_write> data: array<u32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&data) {
        data[id.x] = data[id.x] * 2u + 1u;
    }
}
";

/// The refusal of `source`, which must be refused.
fn refusal(source: &str) -> Invalid {
    validate(source).expect_err("a refused source")
}

#[test]
fn accepts_a_valid_compute_shader() {
    assert_eq!(validate(VALID), Ok(()), "a valid shader");
    assert_eq!(validate(""), Ok(()), "an empty module is valid WGSL");
}

#[test]
fn refuses_a_parse_error_at_its_position() {
    // Line 2, column 10: the `+` with no operand on its right.
    let invalid = refusal("fn f() -> u32 {\n  return + ;\n}\n");
    assert_eq!(invalid.stage(), Stage::Parse, "{invalid}");
    assert_eq!(
        invalid.location(),
        Some(Location {
            line: 2,
            column: 10
        }),
        "{invalid}"
    );
    assert_eq!(
        invalid.to_string(),
        "2:10: parse error: expected expression, found \"+\"",
        "naga's words, whole (finding A5-10 of the second deep review of WGSL block 1)"
    );
    assert_eq!(
        format!("{invalid:?}"),
        invalid.to_string(),
        "in a failed test, which prints Debug, as shown"
    );
}

#[test]
fn refuses_a_module_breaking_a_rule_at_its_position() {
    // Parses, but returns a u32 from a function declared to return an f32.
    let source = "fn f() -> f32 {\n    return 1u;\n}\n";
    let invalid = refusal(source);
    assert_eq!(invalid.stage(), Stage::Validation, "{invalid}");
    let location = invalid.location().expect("a position");
    assert_eq!(location.line(), 2, "{invalid}");
    assert_eq!(
        location.column(),
        12,
        "the narrowest span, the expression: {invalid}"
    );
    assert_eq!(
        invalid.to_string(),
        "2:12: invalid: Function [0] 'f' is invalid: The `return` expression Some([0]) does not match the declared return type Some([0]): at `1u`",
        "naga's words, then the source at fault, which they name by handles only"
    );
}

#[test]
fn points_at_the_expression_at_fault_on_a_later_line() {
    // Line 3, column 16: the abstract float a u32 is added to.
    let invalid = refusal("fn f() -> u32 {\n    let x = 1u;\n    return x + 1.0;\n}\n");
    assert_eq!(invalid.stage(), Stage::Validation, "{invalid}");
    assert_eq!(
        invalid.location(),
        Some(Location {
            line: 3,
            column: 16
        }),
        "{invalid}"
    );
}

#[test]
fn refuses_an_optional_capability_of_a_device() {
    // 64-bit floats are an optional capability, outside naga's default ones.
    let invalid = refusal("fn f() -> f64 { return 1.0lf; }\n");
    assert_eq!(invalid.stage(), Stage::Validation, "{invalid}");
    assert!(invalid.message().contains("Capabilities"), "{invalid}");
}

#[test]
fn chains_every_cause_of_naga_on_one_line() {
    let invalid = refusal("fn f() -> f32 {\n    return 1u;\n}\n");
    let message = invalid.message();
    assert!(message.contains(": "), "causes joined: {message}");
    assert!(!message.contains('\n'), "one line: {message}");
}

/// An error whose text and cause are given.
#[derive(Debug)]
struct Chained(&'static str, Option<Box<Self>>);

impl core::fmt::Display for Chained {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(self.0)
    }
}

impl core::error::Error for Chained {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        let cause: &(dyn core::error::Error + 'static) = self.1.as_deref()?;
        Some(cause)
    }
}

#[test]
fn joins_causes_in_order_and_escapes_control_characters() {
    let error = Chained(
        "outer",
        Some(Box::new(Chained(
            "middle\nforged: line",
            Some(Box::new(Chained("inner\u{1b}[31m\u{202e}", None))),
        ))),
    );
    assert_eq!(
        one_line(&error),
        "outer: middle\\u{a}forged: line: inner\\u{1b}[31m\\u{202e}",
        "every cause, in order, made safe as the project's rule says (crate::safe_message)"
    );
}

#[test]
fn addresses_sources_up_to_naga_s_32_bit_positions() {
    assert_eq!(addressable(0), Ok(()), "an empty source");
    assert_eq!(
        addressable(4_294_967_295),
        Ok(()),
        "the largest 32-bit offset"
    );
    for past in [4_294_967_296, u64::MAX] {
        let invalid = addressable(past).expect_err("past it");
        assert_eq!(
            invalid.to_string(),
            format!("too large: {past} bytes, more than naga's 32-bit positions address"),
            "refused before naga reads it, with no position"
        );
        assert_eq!(invalid.stage(), Stage::Size, "{invalid}");
        assert_eq!(invalid.location(), None, "{invalid}");
    }
}

#[test]
fn names_the_file_before_the_position_or_the_stage() {
    let positioned = refusal("fn f() -> f32 {\n    return 1u;\n}\n");
    assert_eq!(
        positioned.of_file("a.wgsl"),
        "a.wgsl:2:12: invalid: Function [0] 'f' is invalid: The `return` expression Some([0]) does not match the declared return type Some([0]): at `1u`",
        "the file, then the refusal whole"
    );
    let unplaced = addressable(4_294_967_296).expect_err("too large");
    assert_eq!(
        unplaced.of_file("a.wgsl"),
        "a.wgsl: too large: 4294967296 bytes, more than naga's 32-bit positions address",
        "a space after the name when there is no position"
    );
}

#[test]
fn places_a_validation_error_at_its_narrowest_span_in_any_order() {
    let span = |start: u32, end: u32| naga::Span::new(start, end);
    for (spans, expected, why) in [
        (vec![], None, "no span"),
        (
            vec![naga::Span::UNDEFINED],
            None,
            "only a span that says nothing",
        ),
        (
            vec![span(0, 40), span(10, 14)],
            Some(span(10, 14)),
            "widest first",
        ),
        (
            vec![span(10, 14), span(0, 40)],
            Some(span(10, 14)),
            "narrowest first",
        ),
        (
            vec![span(0, 40), naga::Span::UNDEFINED],
            Some(span(0, 40)),
            "a span that says nothing skipped",
        ),
        (
            vec![span(0, 4), span(8, 12)],
            Some(span(8, 12)),
            "the last of a tie",
        ),
    ] {
        assert_eq!(narrowest(&spans), expected, "{why}");
    }
}

#[test]
fn refuses_a_source_too_deep_for_naga_before_naga_reads_it() {
    // 4,097 operators: past the default depth, where naga would recurse 4,097 deep.
    // The k-th `*` of line 2 is at column 4k + 10, after `    return x`.
    let source = format!(
        "fn f(x: u32) -> u32 {{\n    return x{};\n}}\n",
        " * x".repeat(4_097)
    );
    let invalid = refusal(&source);
    assert_eq!(invalid.stage(), Stage::Depth, "{invalid}");
    assert_eq!(
        invalid.location(),
        Some(Location {
            line: 2,
            column: 4_097_u32 * 4 + 10
        }),
        "at the operator past the limit"
    );
    assert_eq!(
        invalid.to_string(),
        format!(
            "2:{}: too deep: an expression deeper than 4096 levels, past which naga may exhaust its stack",
            4_097_u32 * 4 + 10
        ),
        "{invalid}"
    );
    // 100 deep: a test thread's stack holds 276 levels in a debug build (measured
    // 2026-11-24); the depths up to the limit need the stack computed from it.
    let within = format!(
        "fn f(x: u32) -> u32 {{\n    return x{};\n}}\n",
        " * x".repeat(100)
    );
    assert_eq!(validate(&within), Ok(()), "100 deep, within the limit");
}

#[test]
fn reads_every_construct_at_its_limit_without_exhausting_the_stack() {
    // As broad as allowed, since 4,094 functions are more than the default breadth's 1,024.
    for (construct, source) in at_the_limit() {
        assert_eq!(
            super::validate_within(&source, Depth::DEFAULT, crate::Breadth::MOST),
            Ok(()),
            "{construct}"
        );
    }
    let [_, _, _, _, (_, functions), ..] = at_the_limit();
    assert_eq!(
        validate(&functions).map_err(|refused| refused.stage()),
        Err(Stage::Breadth),
        "too broad for the default"
    );
}

#[test]
fn holds_every_construct_of_the_corpus_exactly_at_its_limit() {
    // Each fixture is read at the default depth and refused one below it, by the counter of
    // its own construct: none sits short of its limit, nor reaches it through another.
    use crate::depth::Construct::{Declarations, ElseIf, Expression};
    // The last column: the levels each reaches, its construct's 4,096 and the few levels of
    // its other constructs (its braces, two levels each, and declarations, a chain's
    // expressions), added.
    let expected = [
        ("binary", Expression, 4_095, 4_101),
        ("prefix", Expression, 4_095, 4_101),
        ("swizzle", Expression, 4_095, 4_101),
        // A quarter of the depth, rounded down.
        ("else if", ElseIf, 1_023, 4_106),
        ("functions", Declarations, 4_095, 4_101),
        ("structures", Declarations, 4_095, 4_101),
        ("inferred types", Declarations, 4_095, 4_101),
        ("constants", Declarations, 4_095, 4_101),
    ];
    assert_eq!(
        at_the_limit().map(|(construct, _)| construct),
        expected.map(|(construct, ..)| construct),
        "one expected counter per fixture"
    );
    assert_eq!(
        Depth::DEFAULT.levels(),
        4_096,
        "the limit the corpus is written for"
    );
    for ((construct, source), (_, counter, limit, reached)) in
        at_the_limit().into_iter().zip(expected)
    {
        assert_eq!(
            crate::depth::counted(&source, 4_096, crate::Breadth::MOST)
                .map(|counted| counted.reached),
            Ok(reached),
            "{construct}: read at its limit, which it reaches with its other constructs"
        );
        assert_eq!(
            crate::depth::counted(&source, 4_095, crate::Breadth::MOST)
                .map(|counted| counted.reached)
                .map_err(|deep| (deep.construct, deep.limit)),
            Err((counter, limit)),
            "{construct}: refused one below it, by its own counter"
        );
    }
}

#[test]
fn validates_within_the_depth_given() {
    let deep = |levels: usize| {
        format!(
            "fn f(x: u32) -> u32 {{ return x{}; }}",
            " * x".repeat(levels)
        )
    };
    let eight = Depth::at_most(8).expect("a depth");
    assert_eq!(
        super::validate_within(&deep(8), eight, crate::Breadth::DEFAULT),
        Ok(()),
        "at it"
    );
    // The ninth `*`, past the limit, is at column 4 × 9 + 28, after `{ return x`.
    assert_eq!(
        super::validate_within(&deep(9), eight, crate::Breadth::DEFAULT)
            .map_err(|past| past.to_string()),
        Err(
            "1:64: too deep: an expression deeper than 8 levels, past which naga may exhaust its stack"
                .to_owned()
        ),
        "past it"
    );
    // The deepest allowed, on its own stack: 1 GiB reserved.
    assert_eq!(
        super::validate_within(&deep(16_384), Depth::MOST, crate::Breadth::DEFAULT),
        Ok(()),
        "at the most"
    );
}

#[test]
fn says_a_refused_thread_with_its_stack_and_the_system_s_words() {
    // A spawner refusing as a system short of address space would, with a control
    // character in its words: the stack is that of the levels the source reaches, at least
    // the floor of 2 MiB, written as bytes.
    let refuse: crate::depth::Spawn = |_, _, _| Err(std::io::Error::other("no\nroom"));
    let refused = validate_spawned(VALID, Depth::DEFAULT, crate::Breadth::DEFAULT, refuse)
        .expect_err("refused");
    assert_eq!(
        (refused.stage(), refused.location()),
        (Stage::Thread, None),
        "{refused}"
    );
    assert_eq!(
        refused.of_file("a.wgsl"),
        "a.wgsl: no thread: the system refused a thread of 2097152 bytes of stack for naga: \
         no\\u{a}room",
        "one line, the file named; a shallow shader asks the floor, whatever the depth"
    );
    let reaching = format!("const a = 1{};", " * 1".repeat(100));
    assert_eq!(
        validate_spawned(&reaching, Depth::MOST, crate::Breadth::DEFAULT, refuse)
            .expect_err("refused")
            .to_string(),
        "no thread: the system refused a thread of 6619136 bytes of stack for naga: \
         no\\u{a}room",
        "the stack of the 101 levels the source reaches (100 operators and their constant), \
         not the deepest depth's"
    );
}

#[test]
fn refuses_a_source_too_broad_for_naga_before_naga_reads_it() {
    let narrow = crate::Breadth::at_most(64).expect("a breadth");
    let functions = "fn f() {}\nfn g() {}\n";
    assert_eq!(
        super::validate_within(functions, Depth::DEFAULT, narrow)
            .map_err(|refused| refused.to_string()),
        Err(
            "2:1: too broad: more functions than 1, past which naga's parse slows with the \
             square of them"
                .to_owned()
        ),
        "a second function"
    );
    let body = format!(
        "fn f() {{{}}}",
        (0..16_u32).fold(String::new(), |mut text, index| {
            // Writing to a String cannot fail.
            let _written = write!(text, " let x{index} = 1u;");
            text
        })
    );
    let refused = super::validate_within(&body, Depth::DEFAULT, narrow).expect_err("too broad");
    assert_eq!(refused.stage(), Stage::Breadth, "{refused}");
    assert_eq!(
        refused.to_string(),
        format!(
            "1:{}: too broad: more tokens in one function's body or in the module outside every \
             function than 64, past which naga's parse slows with the square of them",
            body.rfind(';').expect("a statement") + 1
        ),
        "the body's 65th token, the 16th statement's `;`"
    );
    assert_eq!(
        super::validate_within(&body, Depth::DEFAULT, crate::Breadth::DEFAULT),
        Ok(()),
        "within the default"
    );
}

/// The refusal Metal's compiler gives a kernel nested deeper than its translation allows,
/// as wgpu passes it on (measured on an Apple M2 Pro, 2026-11-27): the one device error a
/// kernel at the depth limit may meet, after naga's writer has run.
const METAL_REFUSES: &str = "fatal error: bracket nesting level exceeded maximum of 256";

/// The words of FXC's refusal of a kernel nested past its parser's stack, measured on WARP
/// (CI run 51702603251, GitHub's Windows runner): a chain of `* x` compiled at 9,986 levels,
/// and was refused at 9,987 and at 12,000 with "memory exhausted", FXC's parser stack, as its
/// message reads.
const FXC_REFUSES_DEPTH: &str = "memory exhausted";

/// The words wgpu-hal opens FXC's refusal of a kernel with, as run 51702603251 printed them.
const FXC_REFUSED: &str = "FXC D3DCompile error";

/// Whether a device's refusal `why` is FXC's refusal of a kernel past its parser's stack: FXC's
/// own refusal ([`FXC_REFUSED`]), its words ([`FXC_REFUSES_DEPTH`]) after it, never another
/// refusal holding the same words.
fn fxc_refused_depth(why: &str) -> bool {
    why.split_once(FXC_REFUSED)
        .is_some_and(|(_, after)| after.contains(FXC_REFUSES_DEPTH))
}

#[test]
fn takes_fxc_s_parser_refusal_alone_for_its_depth_limit() {
    // As run 51702603251 printed it, for 12,000 levels.
    let refused = "Validation Error\n\nCaused by:\n  In Device::create_compute_pipeline, label = \
                   'main'\n    Internal error: FXC D3DCompile error (Unspecified error \
                   (0x80004005)): D:\\a\\main(12017,9998): memory exhausted\n\0\n";
    assert!(fxc_refused_depth(refused), "{refused:?}");
    for other in [
        "the device ran out of memory: memory exhausted",
        "memory exhausted, then FXC D3DCompile error (0x80004005): main(1,1): X3000: syntax error",
        "Internal error: FXC D3DCompile error (0x80004005): main(1,1): X3093: out of memory while \
         parsing",
    ] {
        assert!(!fxc_refused_depth(other), "{other:?}");
    }
}

/// The tests that compile a kernel at the depth limit, each holding 6.8 to 8.0 GiB through lavapipe
/// on CI's runner (crates/xtask/README.md, "What the WGSL tests at the depth limit take in memory
/// on CI's Linux runner, dated"): one at a time in a process, whatever its test threads, so that
/// their peaks never add up where `cargo test` or the coverage runs them on threads of one process.
/// A mutation run already runs them one at a time: one cargo-mutants job, each test its own nextest
/// process, one test thread.
static DEEP: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Holds [`DEEP`] until the guard is dropped, whatever a test that held it before did: one
/// that failed holding it leaves it poisoned, never held.
fn one_deep_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    crate::tests::live_panics();
    DEEP.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[test]
fn holds_one_deep_kernel_at_a_time_after_any_failure() {
    let held = one_deep_at_a_time();
    let waits =
        std::thread::spawn(|| matches!(DEEP.try_lock(), Err(std::sync::TryLockError::WouldBlock)))
            .join()
            .expect("a thread that returns");
    drop(held);
    let failure = "a test failing while it holds the lock";
    let failed = std::thread::spawn(move || {
        let _held = one_deep_at_a_time();
        std::panic::resume_unwind(Box::new(failure));
    })
    .join()
    .err()
    .and_then(|payload| payload.downcast_ref::<&str>().copied());
    let _again = one_deep_at_a_time();
    assert_eq!(
        (waits, failed, DEEP.is_poisoned()),
        (true, Some(failure), true),
        "a second holder waits, and one failing leaves the lock poisoned, taken again"
    );
}

/// The constructs of the corpus whose HLSL text at the limit passes the harness's budget
/// ([`crate::translation::HLSL_BUDGET`]), refused by it on every backend: the constants,
/// whose text at the corpus's count passes 2 GiB, measured by the FXC probe's run on WARP
/// (CI run 51702603251), which counted up to 2 GiB, and is about 11.6 GiB, extrapolated from
/// 16 to 256 constants (the WGSL tools workspace's README, "Measurements"). The largest text
/// of the others, inferred types', is 369,116,934 bytes, within the budget.
const PAST_THE_BUDGET: [&str; 1] = ["constants"];

/// The constructs of the corpus, within the harness's budget, that FXC refuses at the limit on
/// WARP, each with the words of its refusal: none, as the FXC probe's run measured them (CI run
/// 51702603251).
const FXC_REFUSES: [(&str, &str); 0] = [];

#[test]
fn compiles_each_construct_at_its_limit_as_its_backend_does() {
    let _deep = one_deep_at_a_time();
    // Every construct of the corpus through the kernel's naga walks, the budget of its HLSL
    // text and the driver's compiler, on a device as broad as the corpus. Those whose text
    // passes the budget are refused by it on every backend, before any compiles them. Of the
    // others, on Metal (measured on an Apple M2 Pro, 2026-11-27), the three nested deepest in
    // its translation are refused by its own compiler, and on DirectX 12 those FXC refuses on
    // WARP; every other backend is expected to compile them all, unproven until CI runs
    // lavapipe (Vulkan) and the Windows job WARP (DirectX 12, roadmap #53 step 2).
    let metal_refuses = ["binary", "prefix", "else if"].map(|construct| (construct, METAL_REFUSES));
    let gpu = crate::Gpu::open(wgpu::Backends::all(), crate::Limits::WebGpu)
        .expect("a GPU of its own")
        .reading_broad_at_most(crate::Breadth::MOST);
    let refuses: &[(&str, &str)] = if gpu.adapter().ends_with("(metal)") {
        &metal_refuses
    } else if gpu.adapter().ends_with("(dx12)") {
        &FXC_REFUSES
    } else {
        &[]
    };
    for (construct, source) in at_the_limit() {
        // Run once where it compiles: some drivers (lavapipe among them) compile a pipeline
        // only when it is first dispatched, so that a compile alone proves less (finding
        // A11-5 of the second deep review of WGSL block 1). The kernels bind nothing, so the
        // run proves the driver's path, not a value: one written would change the counts
        // each fixture is held to.
        crate::tests::trace(&format!(
            "{construct} at its limit on {}: compiling",
            gpu.adapter()
        ));
        let compiled = crate::Kernel::new(&gpu, &source, "main")
            .and_then(|kernel| kernel.run(&[], crate::Workgroups(1, 1, 1)).map(drop));
        crate::tests::trace(&format!("{construct} at its limit: {compiled:?}"));
        if PAST_THE_BUDGET.contains(&construct) {
            assert_eq!(
                compiled,
                Err(crate::RunError::TranslationTooLarge {
                    budget: crate::translation::HLSL_BUDGET,
                }),
                "{construct} on {}: refused by the budget of its HLSL text, before the backend \
                 compiles it",
                gpu.adapter()
            );
        } else if let Some(&(_, said)) = refuses.iter().find(|&&(refused, _)| refused == construct)
        {
            assert!(
                matches!(
                    &compiled,
                    Err(crate::RunError::Device { why, .. }) if why.contains(said)
                ),
                "{construct} on {}: refused by the backend's compiler alone, \"{said}\": \
                 {compiled:?}",
                gpu.adapter()
            );
        } else {
            assert_eq!(
                compiled,
                Ok(()),
                "{construct} on {}: compiled, and run",
                gpu.adapter()
            );
        }
    }
}

/// A kernel of one expression `levels` deep.
fn deep_kernel(levels: usize) -> String {
    format!(
        "@group(0) @binding(0) var<storage, read_write> o: array<u32>;
@compute @workgroup_size(1) fn main() {{ var x = o[0]; x = x{}; o[0] = x; }}",
        " * x".repeat(levels)
    )
}

/// A kernel writing `x` through `count` nested indices of a local array, each a load of an
/// access in naga's tree.
fn index_chain(count: usize) -> String {
    format!(
        "@compute @workgroup_size(1) fn main() {{ var x = 0u; var a = array<u32, 1>(); \
         x = {}0u{}; }}",
        "a[".repeat(count),
        "]".repeat(count)
    )
}

#[test]
fn compiles_the_deepest_index_chain_naga_parses_as_its_backend_does() {
    // naga's parser stops at a recursion of 200 (naga 30.0.2, `Parser::track_recursion`), so that
    // no chain of nested indices reaches the depth's limit: the deepest it parses, two levels of
    // its tree an index (finding M05 of the fourth deep review of the WGSL proof suite), compiled
    // and run by the backend's own compiler; one more refused by naga's parse. So #46 step 36
    // measures this chain, never one at the limit of `Depth::DEFAULT` or a deeper depth, which naga
    // refuses before any back end sees it.
    let deepest = (1..=200_usize)
        .take_while(|&count| validate(&index_chain(count)).is_ok())
        .last()
        .expect("a chain naga parses");
    // The chain's own height, and naga's refusal of one more whole (the light review of the fixes
    // of the fourth deep review of the WGSL proof suite): 197 indices in this kernel, at naga
    // 30.0.2.
    assert_eq!(deepest, 197, "the deepest chain naga parses");
    assert_eq!(
        validate(&index_chain(deepest + 1)).map_err(|refused| refused.to_string()),
        Err("parse error: internal WGSL front end error".to_owned()),
        "one more, past naga's own limit"
    );
    let gpu =
        crate::Gpu::open(wgpu::Backends::all(), crate::Limits::WebGpu).expect("a GPU of its own");
    let compiled = crate::Kernel::new(&gpu, &index_chain(deepest), "main")
        .and_then(|kernel| kernel.run(&[], crate::Workgroups(1, 1, 1)).map(drop));
    assert_eq!(
        compiled,
        Ok(()),
        "{deepest} nested indices on {}: compiled, and run",
        gpu.adapter()
    );
}

#[test]
fn compiles_a_kernel_past_the_default_depth_on_its_levels_as_its_backend_does() {
    let _deep = one_deep_at_a_time();
    // Deeper than the default depth's levels (`Depth::DEFAULT`), each an expression's level
    // of `MEASURED`: compiled on the stack of the levels it reaches, naga's writer
    // included, then refused by Metal's own compiler (measured on an Apple M2 Pro,
    // 2026-11-27) and by FXC on DirectX 12 (measured on WARP: 9,986 compiles, 9,987 refused,
    // FXC's parser stack; CI run 51702603251), and expected compiled on every other backend.
    let deeper = crate::Gpu::open(wgpu::Backends::all(), crate::Limits::WebGpu)
        .expect("a GPU of its own")
        .reading_at_most(Depth::at_most(12_000).expect("a depth"));
    crate::tests::trace(&format!("12,000 deep on {}: compiling", deeper.adapter()));
    let compiled = crate::Kernel::new(&deeper, &deep_kernel(12_000), "main").map(drop);
    crate::tests::trace(&format!("12,000 deep: {compiled:?}"));
    if deeper.adapter().ends_with("(metal)") {
        assert!(
            matches!(
                &compiled,
                Err(crate::RunError::Device { why, .. })
                    if why.contains(METAL_REFUSES)
            ),
            "12,000 deep on {}: refused by Metal's compiler alone: {compiled:?}",
            deeper.adapter()
        );
    } else if deeper.adapter().ends_with("(dx12)") {
        assert!(
            matches!(
                &compiled,
                Err(crate::RunError::Device { why, .. })
                    if fxc_refused_depth(why)
            ),
            "12,000 deep on {}: refused by FXC's parser alone: {compiled:?}",
            deeper.adapter()
        );
    } else {
        assert!(
            matches!(compiled, Ok(())),
            "12,000 deep on {}: compiled: {compiled:?}",
            deeper.adapter()
        );
    }
}

#[test]
fn counts_lines_at_line_feeds_and_columns_in_bytes() {
    for (source, at, line, column, why) in [
        ("a\rb\rc", 4, 1, 5, "a carriage return alone starts no line"),
        (
            "a\r\nb",
            3,
            2,
            1,
            "a carriage return and a line feed start one",
        ),
        (
            "\u{e9}x",
            2,
            1,
            3,
            "a character beyond ASCII counts for each of its bytes",
        ),
        ("ab\ncd", 4, 2, 2, "a later line, from its own start"),
    ] {
        assert_eq!(
            super::location_of(source, at),
            Location { line, column },
            "{why}"
        );
    }
}

/// What a loop with no way out at `at` (`<line>:<column>`) is refused as.
fn endless_at(at: &str) -> String {
    format!(
        "{at}: invalid: a loop with no way out (no break of its own, break if or return), \
         which WGSL refuses as obviously infinite"
    )
}

#[test]
fn naga_lets_a_loop_with_no_way_out_through() {
    // The gap the rule fills: should naga refuse it one day, the rule only repeats it.
    let module = naga::front::wgsl::parse_str("fn f() { loop {} }").expect("parsed");
    assert!(
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default()
        )
        .validate(&module)
        .is_ok(),
        "naga's validator accepts it"
    );
}

#[test]
fn refuses_a_loop_with_no_way_out_at_its_position() {
    assert_eq!(
        refusal("fn f() {\n    loop {}\n}\n").to_string(),
        endless_at("2:5"),
        "the loop's own line and column"
    );
}

#[test]
fn refuses_every_form_of_a_loop_with_no_way_out() {
    for (source, why) in [
        ("fn f() {\n    for (;;) {}\n}\n", "a for with no condition"),
        (
            "fn f() {\n    loop { loop { break; } }\n}\n",
            "its only break that of a nested loop",
        ),
        (
            "fn f(x: u32) {\n    loop { switch x { default { break; } } }\n}\n",
            "its only break that of a switch",
        ),
        (
            "fn f(c: bool) {\n    loop { loop { if c { break; } } }\n}\n",
            "its only break in an if of a nested loop",
        ),
        (
            "@fragment\nfn main() {\n    loop { discard; }\n}\n",
            "a discard, whose behavior is to go on",
        ),
        (
            "fn helper() {\n    loop {}\n}\n@compute @workgroup_size(1) fn main() {}\n",
            "in a function no entry point calls",
        ),
    ] {
        let at = if source.starts_with("@fragment") {
            "3:5"
        } else {
            "2:5"
        };
        assert_eq!(refusal(source).to_string(), endless_at(at), "{why}");
    }
}

#[test]
fn accepts_every_loop_that_has_a_way_out() {
    for (source, why) in [
        ("fn f() { loop { break; } }", "a break"),
        (
            "fn f(c: bool) { loop { if c { break; } } }",
            "a break in an if",
        ),
        (
            "fn f(c: bool) { loop { continuing { break if c; } } }",
            "a break if",
        ),
        ("fn f() { loop { return; } }", "a return"),
        (
            "fn f() { loop { loop { return; } } }",
            "a return in a nested loop",
        ),
        (
            "fn f(x: u32) { loop { switch x { default { return; } } } }",
            "a return in a switch",
        ),
        (
            "fn f(c: bool) { loop { loop { if c { return; } } } }",
            "a return in an if of a nested loop",
        ),
        (
            "fn f() { while true {} }",
            "a while, whose condition breaks",
        ),
        (
            "fn f() { for (var i = 0u; i < 4u; i++) {} }",
            "a for with a condition",
        ),
    ] {
        assert_eq!(validate(source), Ok(()), "{why}");
    }
}

#[test]
fn names_the_first_loop_with_no_way_out_in_the_file() {
    // naga's arena holds the helper's function before the entry point's, the source the
    // other way round.
    assert_eq!(
        refusal(
            "@compute @workgroup_size(1) fn main() {\n    loop {}\n}\nfn helper() {\n    loop {}\n}\n"
        )
        .to_string(),
        endless_at("2:5"),
        "the entry point's, first in the file"
    );
}

#[test]
fn refuses_a_panic_of_naga_with_its_message_made_safe() {
    // `resume_unwind` unwinds as a panic of naga would, without the panic hook, so that the
    // test prints nothing (finding A13-8 of the second deep review of WGSL block 1).
    let unwinding = |payload: Box<dyn core::any::Any + Send>| {
        let mut payload = Some(payload);
        caught(&mut || {
            if let Some(payload) = payload.take() {
                std::panic::resume_unwind(payload);
            }
        })
        .map_err(|refused| refused.to_string())
    };
    assert_eq!(
        unwinding(Box::new("index out of bounds")),
        Err("naga panicked: index out of bounds".to_owned()),
        "a message of text, as panic! gives with no argument"
    );
    assert_eq!(
        unwinding(Box::new(String::from("arena: 7 of 3"))),
        Err("naga panicked: arena: 7 of 3".to_owned()),
        "a formatted message, as panic! gives with arguments"
    );
    assert_eq!(
        unwinding(Box::new(7_u32)),
        Err("naga panicked: a panic with no message".to_owned()),
        "a payload that is no text"
    );
    assert_eq!(
        unwinding(Box::new("two\nlines\u{1b}[31m")),
        Err("naga panicked: two\\u{a}lines\\u{1b}[31m".to_owned()),
        "a message made safe: one line, no control"
    );
    assert_eq!(
        caught(&mut || {}),
        Ok(()),
        "a work that does not panic, its result its own"
    );
}

#[test]
fn says_a_panic_of_naga_as_its_stage_with_no_position() {
    assert_eq!(
        Invalid {
            stage: Stage::Panic,
            location: None,
            message: "boom".to_owned(),
        }
        .to_string(),
        "naga panicked: boom",
        "the stage's words, then naga's message"
    );
}

#[test]
fn ends_a_refusal_with_the_first_line_of_the_source_at_fault() {
    // naga names what it refuses by its arena handles (`Function [0]`, `Some([2])`): the
    // source says it in its own words (finding A8-3 of the second deep review of WGSL
    // block 1).
    assert_eq!(
        refusal("fn f() -> f32 {\n    return vec2<f32>(\n        1.0,\n        2.0);\n}\n")
            .to_string(),
        "2:12: invalid: Function [0] 'f' is invalid: The `return` expression Some([2]) does not \
         match the declared return type Some([0]): at `vec2<f32>(`",
        "a span of several lines, its first only"
    );
    let source = "a\u{1b}[31m b";
    assert_eq!(
        excerpt(source, Some(naga::Span::new(0, 6))),
        ": at `a\\u{1b}[31m`",
        "made safe: no control reaches the terminal"
    );
    assert_eq!(excerpt(source, None), "", "no span, no excerpt");
    assert_eq!(
        excerpt(source, Some(naga::Span::new(6, 7))),
        "",
        "a span of blanks says nothing"
    );
    assert_eq!(
        excerpt(source, Some(naga::Span::new(4, 99))),
        "",
        "a span past the source, which naga's is not, says nothing rather than fail"
    );
}

#[test]
fn bounds_a_source_once_for_the_command_line_and_the_library() {
    // One bound, one clause (finding D8-n4 of the second deep review of WGSL block 1): the
    // largest 32-bit offset, counted independently here.
    assert_eq!(
        MOST_ADDRESSABLE,
        u64::from(u32::MAX),
        "the largest 32-bit offset"
    );
    assert_eq!(
        crate::cli::MAX_SOURCE_BYTES,
        MOST_ADDRESSABLE,
        "the command line's bound"
    );
    assert_eq!(addressable(MOST_ADDRESSABLE), Ok(()), "at the bound");
    assert_eq!(
        addressable(MOST_ADDRESSABLE.saturating_add(1)).map_err(|refused| refused.to_string()),
        Err("too large: 4294967296 bytes, more than naga's 32-bit positions address".to_owned()),
        "one byte past it"
    );
}

#[test]
fn gives_naga_the_stack_of_the_levels_a_source_reaches() {
    // Scanned on the caller's thread before naga's is started, so that an ordinary shader
    // reserves a few MiB, not the depth's (finding A2-1 of the second deep review of WGSL
    // block 1): at least the floor, the levels it reaches above it.
    let operators = |count: usize| format!("const a = 1{};", " * 1".repeat(count));
    for (source, depth, levels) in [
        // VALID: its expressions, braces and declarations added, within the floor.
        (VALID.to_owned(), Depth::DEFAULT, 32),
        (VALID.to_owned(), Depth::MOST, 32),
        // An expression's levels and its constant's declaration, added.
        (operators(30), Depth::DEFAULT, 32),
        (operators(31), Depth::DEFAULT, 32),
        (operators(32), Depth::DEFAULT, 33),
        (operators(4_096), Depth::DEFAULT, 4_097),
    ] {
        assert_eq!(
            crate::validation::scanned(&source, depth, crate::Breadth::MOST).map(|stack| stack.0),
            Ok(levels),
            "{} bytes at depth {}",
            source.len(),
            depth.levels()
        );
    }
    assert_eq!(
        crate::validation::scanned(&operators(4_097), Depth::DEFAULT, crate::Breadth::MOST)
            .map(|stack| stack.0)
            .map_err(|refused| refused.stage()),
        Err(Stage::Depth),
        "past the depth, refused before any thread"
    );
}

#[test]
fn reads_an_expression_at_its_limit_inside_a_chain_at_its_own() {
    // Both at once (finding A16-6 of the second deep review of WGSL block 1): its stack is the
    // sum of the levels its constructs reach (#46 step 35), and the source reads within it in
    // the build that takes the most a level, a debug one.
    let deepest = format!("x = x{};", " * x".repeat(4_096));
    let links = (1..1_024_u32).fold(String::new(), |mut links, index| {
        // Writing to a String cannot fail.
        let _written = write!(links, " else if x == {index}u {{ x = 2u; }}");
        links
    });
    let source = format!(
        "@compute @workgroup_size(1) fn main() {{ var x = 0u; if x == 0u {{ x = 1u; }}{links} \
         else if x == 1024u {{ {deepest} }} }}"
    );
    assert_eq!(
        crate::validation::scanned(&source, Depth::DEFAULT, crate::Breadth::DEFAULT)
            .map(|stack| stack.0),
        Ok(8_198),
        "the expression and the chain each at the depth, added, with two braces of two levels \
         each, a function and a variable"
    );
    assert_eq!(validate(&source), Ok(()), "read on its stack, whole");
}

#[test]
fn refuses_ordinary_shaders_at_the_smallest_depths_as_their_doc_says() {
    // Depths 1 to 5 (finding A5-17 of the second deep review of WGSL block 1), each outcome
    // whole: `Depth`'s doc says what a small depth refuses (finding D16-n4).
    let storage = "@group(0) @binding(0) var<storage, read_write> o: array<u32>;\n\
                   @compute @workgroup_size(1) fn main() { o[0] = 1u; }\n";
    let chain = "fn f(x: u32) -> u32 { if x == 0u { return 1u; } else if x == 1u { return 2u; } \
                 return 3u; }\n";
    let plain = "fn f() -> u32 { return 1u; }\n";
    let expression = |levels: u32, column: u32| {
        Err(format!(
            "1:{column}: too deep: an expression deeper than {levels} levels, past which naga may \
             exhaust its stack"
        ))
    };
    let no_link = Err(
        "1:54: too deep: a chain of `else if` longer than 0 links, past which naga \
                       may exhaust its stack"
            .to_owned(),
    );
    for (levels, said) in [
        (1, [Ok(()), expression(1, 26), no_link.clone()]),
        (2, [Ok(()), expression(2, 46), no_link.clone()]),
        (3, [Ok(()), expression(3, 56), no_link]),
        (4, [Ok(()), expression(4, 60), Ok(())]),
        (5, [Ok(()), Ok(()), Ok(())]),
    ] {
        let depth = Depth::at_most(levels).expect("a depth");
        let got = [plain, storage, chain].map(|source| {
            super::validate_within(source, depth, crate::Breadth::DEFAULT)
                .map_err(|refused| refused.to_string())
        });
        assert_eq!(
            got, said,
            "at depth {levels}: a plain function, a storage binding, a chain"
        );
    }
}

#[test]
fn says_each_construct_past_its_limit_whole() {
    // Each construct the depth bounds, refused at a depth of 8 with its own words, unit and
    // position (finding A8-10 of the second deep review of WGSL block 1).
    let depth = Depth::at_most(8).expect("a depth");
    let links = format!(
        "fn f(x: u32) -> u32 {{ if x == 0u {{ return 1u; }}{} return 3u; }}\n",
        " else if x == 1u { return 2u; }".repeat(3)
    );
    let declarations = (0..9_u32).fold(String::new(), |mut text, index| {
        // Writing to a String cannot fail.
        let _written = writeln!(text, "const a{index} = 1u;");
        text
    });
    let braces = format!("fn f() {}{}\n", "{".repeat(128), "}".repeat(128));
    for (source, said) in [
        (
            links,
            "1:116: too deep: a chain of `else if` longer than 2 links, past which naga may \
             exhaust its stack",
        ),
        (
            declarations,
            "9:1: too deep: more declarations and type constructors than 8, past which naga may \
             exhaust its stack",
        ),
        (
            braces,
            "1:135: too deep: braces nested deeper than 127 levels, past which naga refuses the \
             source",
        ),
    ] {
        assert_eq!(
            super::validate_within(&source, depth, crate::Breadth::DEFAULT)
                .map_err(|refused| refused.to_string()),
            Err(said.to_owned()),
            "{said}"
        );
    }
}

/// The constructs the FXC probe measures, each with the count the corpus holds at the limit.
/// Inferred types are not among them: `compiles_each_construct_at_its_limit_as_its_backend_does`
/// compiles them at the corpus's count on WARP (CI run 51734453248, 16 min 50 s), and a child
/// of the probe compiling them beside that test was refused by FXC for want of memory while
/// the test's own compile succeeded (the same run): two such compiles at once on the runner
/// measure its memory, not FXC's limit, and could make the test refuse instead.
const PROBED: [(&str, usize); 8] = [
    ("functions", 4_092),
    ("structures", 4_091),
    ("swizzle", 4_096),
    ("binary", 4_096),
    ("prefix", 4_096),
    ("else if", 1_024),
    ("deep binary", 12_000),
    ("constants", 2_045),
];

/// The most the probe waits for one child: past it, the child is stopped and its outcome is
/// that time, never a refusal. Provisional, until measured: one sample stands above it, the
/// longest compile seen on WARP at the corpus's counts, inferred types' 12 min 7 s (CI run
/// 51325403240, a debug build, read from the job log's timestamps), without the count of its
/// HLSL text, which the child now runs first, inside the same limit, and whose time is not
/// measured yet. The run this probe makes measures both (each child's marks in the log), from
/// which the limit is to be derived; until then a timeout decides nothing but where the probe
/// stops.
const CHILD_LIMIT: core::time::Duration = core::time::Duration::from_mins(20);

/// The Windows job's limit, which the probe runs inside: `timeout-minutes: 90` of the
/// `windows` job of `.github/workflows/quality.yml`. A copy, held by review: no test of the
/// crate reads the workflow.
const WINDOWS_JOB: core::time::Duration = core::time::Duration::from_mins(90);

/// The most the probe waits on its children, all together: half the Windows job's limit, so
/// that the job's other work keeps the other half (its toolchain, its builds, the other tests,
/// and the probe's own work between children, none of it measured yet). Provisional, like
/// [`CHILD_LIMIT`]. Once it is spent, the probe stops and names every construct it did not
/// probe in full.
const PROBE_BUDGET: core::time::Duration = core::time::Duration::from_mins(45);

/// The step the probe counts its waits in: each wait on a child is made in slices of at most
/// this, each counted whole, so the count is never under the time waited but by the
/// condition variable's own lateness, and never above it by a slice or more. The count reads no
/// clock and sleeps nowhere: it adds up the timeouts the probe's one timed wait on its child is
/// split into, and it decides only how far the probe goes, never a test's verdict nor a figure
/// it reports.
const SLICE: core::time::Duration = core::time::Duration::from_secs(10);

/// The most characters of a refusal a trace of the probe quotes.
const TRACE_MOST: usize = 400;

/// `text` on one line, its line breaks written ` | `, cut at [`TRACE_MOST`] characters: what
/// a trace of the probe quotes of a refusal, naga's or the device's.
fn traced(text: &str) -> String {
    text.replace('\n', " | ").chars().take(TRACE_MOST).collect()
}

/// FXC's words when it runs out of memory while it parses, which the probe's run on WARP gave
/// a source the same run's test compiled (CI run 51734453248): the runner's memory, not a
/// limit of the source.
const FXC_OUT_OF_MEMORY: &str = "X3093";

/// What a child of the probe says of `error`, the kernel's refusal: "not compiled" for the
/// harness's own budget, before FXC; "not measured" for FXC out of memory
/// ([`FXC_OUT_OF_MEMORY`]); "refused" for every other refusal, the one outcome the probe
/// bisects on.
fn classed(error: &crate::RunError) -> String {
    let said = traced(&error.to_string());
    if matches!(error, crate::RunError::TranslationTooLarge { .. }) {
        format!("not compiled: {said}")
    } else if matches!(error, crate::RunError::Device { why, .. } if why.contains(FXC_OUT_OF_MEMORY))
    {
        format!("not measured: FXC out of memory: {said}")
    } else {
        format!("refused: {said}")
    }
}

/// How long the probe may wait for its next child, having waited `spent` of `budget`:
/// [`CHILD_LIMIT`], or what is left of the budget where less; `None` once the budget is spent,
/// so that the probe stops before it starts a child it could not wait for.
fn next_wait(
    spent: core::time::Duration,
    budget: core::time::Duration,
) -> Option<core::time::Duration> {
    budget
        .checked_sub(spent)
        .filter(|left| !left.is_zero())
        .map(|left| left.min(CHILD_LIMIT))
}

/// The most bytes of HLSL text the probe counts for a source, 2^31. A text past it is not
/// compiled: wgpu-hal writes the whole text into one `String` before FXC reads it, and the
/// constants at the corpus's count aborted there, asking for 21,474,836,480 bytes (CI run
/// 51325403240). Above inferred types' text at the corpus's count, about 335 MB (an estimate
/// from naga's writer read in source, to check: the probe measures it), so that its compile
/// runs. The count keeps no text, so a source past the cap costs the time naga's writer takes
/// to write the cap's bytes, and no memory for them.
const HLSL_CAP: u64 = 2_147_483_648;

/// What naga's HLSL writer made of a source, as DirectX 12's backend runs it ([`hlsl_bytes`]).
#[derive(Debug, PartialEq, Eq)]
enum Hlsl {
    /// The whole text, in bytes.
    Bytes(u64),
    /// More bytes than this cap: the writer was stopped there.
    Past(u64),
    /// Refused before the writer or by it, in the refusal's words.
    Refused(String),
}

impl core::fmt::Display for Hlsl {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Bytes(bytes) => write!(formatter, "hlsl {bytes} bytes"),
            Self::Past(cap) => write!(formatter, "hlsl more than {cap} bytes, stopped there"),
            Self::Refused(why) => write!(formatter, "hlsl refused: {why}"),
        }
    }
}

/// The bytes of the HLSL text naga's writer makes of `source` ([`hlsl_written`]), counted
/// up to `cap` by the budget's own sink ([`crate::translation::counting`]), on a thread whose
/// stack the source's levels size, as [`crate::Kernel::new`] runs naga and wgpu-hal's writer,
/// which recurses as naga's parse does; the thread started by `spawn`.
fn hlsl_bytes(source: &str, cap: u64, spawn: crate::depth::Spawn) -> Hlsl {
    let mut sink = crate::translation::counting(cap);
    // Replaced by the writer's outcome, as the thread's work stores it.
    let mut written = Err(super::UNRUN.to_owned());
    let ran = super::scanned(
        source,
        Depth::at_most(16_000).expect("a depth"),
        crate::Breadth::MOST,
    )
    .map_err(|refused| refused.to_string())
    .and_then(|stack| {
        crate::depth::on_deep_stack(
            stack,
            &mut || written = hlsl_written(source, &mut sink),
            spawn,
        )
        .map_err(|why| format!("no thread: {why}"))
    });
    let (bytes, passed) = sink.state();
    let counted = if passed {
        Ok(Hlsl::Past(cap))
    } else {
        written.map(|()| Hlsl::Bytes(bytes))
    };
    ran.and(counted).unwrap_or_else(Hlsl::Refused)
}

/// Writes into `out` the HLSL text naga's writer makes of `source`, a kernel whose entry
/// point is `main` and which binds nothing, as wgpu-hal 30.0.2's DirectX 12 backend writes it
/// before FXC compiles it: the module naga parses and validates as [`crate::Kernel::new`]
/// does, written by the budget's own path ([`crate::translation::written`], its options
/// [`crate::translation::options`], held by review against wgpu-hal's source), with WebGPU's
/// default limits ([`crate::Limits::WebGpu`]), which the probe's device opens with.
///
/// # Errors
///
/// Returns naga's refusal of the source, or of its translation, in its words.
fn hlsl_written(source: &str, out: &mut dyn core::fmt::Write) -> Result<(), String> {
    let (module, info) = super::naga_checked(source).map_err(|refused| refused.to_string())?;
    crate::translation::written(&module, &info, "main", &[], &wgpu::Limits::default(), out)
}

/// A source of `count` of `construct`, as the corpus builds it at the limit.
fn probe_source(construct: &str, count: usize) -> String {
    let main = "@compute @workgroup_size(1) fn main() { var x = 0u; var v = vec4<u32>(x); ";
    let joined =
        |until: usize, line: &dyn Fn(usize) -> String| (1..until).map(line).collect::<String>();
    let previous = |index: usize| index.saturating_sub(1);
    match construct {
        "binary" | "deep binary" => format!("{main}x = x{}; }}", " * x".repeat(count)),
        "prefix" => format!("{main}x = {}x; }}", "~".repeat(count)),
        "swizzle" => format!("{main}v = v{}; }}", ".xyzw".repeat(count)),
        "else if" => format!(
            "{main}if x == 0u {{ x = 1u; }}{} }}",
            joined(count.saturating_add(1), &|index| format!(
                " else if x == {index}u {{ x = 2u; }}"
            ))
        ),
        "functions" => format!(
            "{}fn f0() -> u32 {{ return 1u; }}\n{main}x = f{}(); }}",
            joined(count, &|index| format!(
                "fn f{index}() -> u32 {{ return f{}(); }}\n",
                previous(index)
            )),
            previous(count)
        ),
        "structures" => format!(
            "struct S0 {{ a: u32 }}\n{}var<private> s: S{};\n{main}x = 1u; }}",
            joined(count, &|index| format!(
                "struct S{index} {{ a: S{} }}\n",
                previous(index)
            )),
            previous(count)
        ),
        _ => format!(
            "const Z = 0u;\nconst A0 = array(1u);\n{}{main}x = 1u; }}",
            joined(count, &|index| format!(
                "const A{index} = array(A{});\n",
                previous(index)
            ))
        ),
    }
}

/// What one child made of a probe, waited for at most `limit`, and how long the probe counts it
/// waited ([`SLICE`]): compiled and run, refused with the device's words, or ended otherwise
/// (an abort, a time past `limit`, a text past [`HLSL_CAP`] not compiled).
fn probe_once(
    construct: &str,
    count: usize,
    limit: core::time::Duration,
) -> (String, core::time::Duration) {
    use std::io::Read as _;
    let mut child = std::process::Command::new(std::env::current_exe().expect("its program"))
        .args([
            "--exact",
            "validation::tests::probes_what_fxc_compiles",
            "--nocapture",
            "--test-threads=1",
            "--include-ignored",
        ])
        .env("WGSL_FXC_CHILD", format!("{construct}:{count}"))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::inherit())
        .spawn()
        .expect("a child");
    let mut out = child.stdout.take().expect("its output");
    let read = alloc::sync::Arc::new((std::sync::Mutex::new(None), std::sync::Condvar::new()));
    let reader = alloc::sync::Arc::clone(&read);
    drop(std::thread::spawn(move || {
        let mut text = String::new();
        drop(out.read_to_string(&mut text));
        let (slot, ready) = &*reader;
        *slot.lock().expect("the slot") = Some(text);
        ready.notify_all();
    }));
    let (slot, ready) = &*read;
    // Review, under the tests' clock rule ("a clock reached another way", left to review): the
    // one timed wait of the tests, the condition variable's. Its expiry can only stop the
    // probe (a child stopped, a bisection stopped, a construct not probed, each said in the
    // log), never make a test pass nor be read as FXC's refusal; the slices it is made in
    // count the probe's waits against its budget, and time nothing the probe reports.
    let mut taken = slot.lock().expect("the slot");
    let mut waited = core::time::Duration::ZERO;
    while taken.is_none() && waited < limit {
        let slice = SLICE.min(limit.saturating_sub(waited));
        (taken, _) = ready
            .wait_timeout_while(taken, slice, |text: &mut Option<String>| text.is_none())
            .expect("the slot");
        waited = waited.saturating_add(slice);
    }
    let text = taken.take();
    drop(taken);
    let outcome = if let Some(text) = text {
        let status = child.wait().expect("its status");
        probe_result(&text).map_or_else(
            || {
                // A child that ended well without a result ran no probe: what it printed,
                // so that the run says why, and the parent fails instead of reading a
                // refusal into it.
                let said: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
                let tail = said.get(said.len().saturating_sub(4)..).unwrap_or_default();
                if status.success() {
                    format!("no result: {}", tail.join(" | "))
                } else {
                    format!("ended: {status}")
                }
            },
            str::to_owned,
        )
    } else {
        drop(child.kill());
        drop(child.wait());
        format!("past {} s", limit.as_secs())
    };
    (outcome, waited)
}

/// The least depth whose levels hold `source`, by the library's own validation.
fn levels_of(source: &str) -> u32 {
    let (mut low, mut high) = (1_u32, 16_000_u32);
    while low < high {
        let middle = low.midpoint(high);
        if super::validate_within(
            source,
            Depth::at_most(middle).expect("a depth"),
            crate::Breadth::MOST,
        )
        .is_ok()
        {
            high = middle;
        } else {
            low = middle.saturating_add(1);
        }
    }
    low
}

/// What a child of the FXC probe said of its source: the text after the first
/// `FXC-RESULT ` of its output, which libtest may print on the line it opened with the test's
/// name (`test … ... FXC-RESULT ok`), so the marker is found anywhere in a line.
fn probe_result(text: &str) -> Option<&str> {
    text.lines()
        .find_map(|line| line.split_once("FXC-RESULT ").map(|(_, said)| said))
}

#[test]
fn bisects_on_fxc_s_refusal_alone_never_on_its_lack_of_memory() {
    // FXC's words from the probe's runs on WARP: its constant buffer's refusal (run
    // 51337465983), its parser's at 12,000 levels and its lack of memory (run 51734453248).
    let device = |why: &str| crate::RunError::Device {
        adapter: "Microsoft Basic Render Driver (dx12)".to_owned(),
        why: why.to_owned(),
    };
    let budget = crate::RunError::TranslationTooLarge { budget: 5 };
    assert_eq!(
        [
            device("main(28403,714): error X3093: out of memory while parsing"),
            device("main(12017,9998): memory exhausted"),
            device("error X4601: the size of constant buffer table is 4097 16-byte entries"),
            budget.clone(),
        ]
        .iter()
        .map(|error| classed(error).split(':').next().map(str::to_owned))
        .collect::<Vec<_>>(),
        ["not measured", "refused", "refused", "not compiled"].map(|class| Some(class.to_owned())),
        "each refusal in its class"
    );
    assert_eq!(
        classed(&budget),
        format!("not compiled: {}", traced(&budget.to_string())),
        "the refusal's own words after its class"
    );
}

#[test]
fn reads_the_probe_s_result_where_libtest_prints_it() {
    // The line DirectX 12's run on WARP printed (run 51337465983), and the line alone.
    let run =
        "running 1 test\ntest validation::tests::probes_what_fxc_compiles ... FXC-RESULT ok\nok\n";
    assert_eq!(probe_result(run), Some("ok"));
    assert_eq!(
        probe_result("FXC-RESULT refused: X4601\n"),
        Some("refused: X4601")
    );
    assert_eq!(probe_result("running 1 test\nok\n"), None);
}

#[test]
fn counts_the_hlsl_text_naga_writes_for_direct3d_12_byte_for_byte() {
    // Each construct the probe measures, at two small counts, its text written whole into a
    // `String`, as wgpu-hal writes it: the count is that text's length, never the number of
    // writes nor a model's.
    // The count is exact for the options `translation::options` copies, held by review, and
    // one entry point and no override constant (so `process_overrides` changes nothing) and no
    // binding (so no register moves) keep the probe off what review alone holds: asserted for
    // every source measured.
    for (construct, _) in PROBED {
        for count in [1_usize, 3] {
            let source = probe_source(construct, count);
            let (module, _) = super::naga_checked(&source).expect("a source naga accepts");
            let bound: Vec<Option<String>> = module
                .global_variables
                .iter()
                .filter(|(_, variable)| variable.binding.is_some())
                .map(|(_, variable)| variable.name.clone())
                .collect();
            assert_eq!(
                (module.entry_points.len(), module.overrides.len(), bound),
                (1, 0, Vec::new()),
                "one entry point, no override and no binding: {construct} {count}"
            );
            let mut text = String::new();
            assert_eq!(
                hlsl_written(&source, &mut text),
                Ok(()),
                "{construct} {count}"
            );
            let whole = u64::try_from(text.len()).expect("a length");
            assert!(whole > 0, "a text written: {construct} {count}");
            assert_eq!(
                hlsl_bytes(&source, u64::MAX, crate::depth::spawned),
                Hlsl::Bytes(whole),
                "{construct} {count}"
            );
        }
    }
    // naga's refusal, whole, as the validation test of the same source holds it: a literal,
    // never the crate's own validation of it.
    let invalid = "fn f() -> f32 {\n    return 1u;\n}\n";
    assert_eq!(
        hlsl_bytes(invalid, u64::MAX, crate::depth::spawned),
        Hlsl::Refused(
            "2:12: invalid: Function [0] 'f' is invalid: The `return` expression Some([0]) does \
             not match the declared return type Some([0]): at `1u`"
                .to_owned()
        ),
        "a source naga refuses, in the validation's words, no text counted"
    );
    let refuse: crate::depth::Spawn = |_, _, _| Err(std::io::Error::other("no room"));
    assert_eq!(
        hlsl_bytes(VALID, u64::MAX, refuse),
        Hlsl::Refused("no thread: no room".to_owned()),
        "a thread the system refuses, in its words"
    );
}

#[test]
fn stops_the_hlsl_writer_at_its_cap_and_never_takes_a_cut_text_as_whole() {
    let source = probe_source("constants", 8);
    let mut text = String::new();
    assert_eq!(hlsl_written(&source, &mut text), Ok(()), "written whole");
    let whole = u64::try_from(text.len()).expect("a length");
    let under = whole.checked_sub(1).expect("a text");
    let counted = |cap| hlsl_bytes(&source, cap, crate::depth::spawned);
    assert_eq!(
        counted(whole),
        Hlsl::Bytes(whole),
        "at the cap: the whole text"
    );
    assert_eq!(
        counted(under),
        Hlsl::Past(under),
        "a byte under it: stopped there, never the cut text taken as whole"
    );
    assert_eq!(counted(0), Hlsl::Past(0), "no byte allowed");
    assert_eq!(
        [
            Hlsl::Bytes(whole).to_string(),
            Hlsl::Past(under).to_string(),
            Hlsl::Refused("no room".to_owned()).to_string(),
        ],
        [
            format!("hlsl {whole} bytes"),
            format!("hlsl more than {under} bytes, stopped there"),
            "hlsl refused: no room".to_owned(),
        ],
        "as the probe's log says them"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one probe, parent and child, read top to bottom as the CI log prints it"
)]
fn probes_what_fxc_compiles() {
    if let Ok(spec) = std::env::var("WGSL_FXC_CHILD") {
        let (construct, count) = spec.split_once(':').expect("construct:count");
        let count: usize = count.parse().expect("a count");
        let source = probe_source(construct, count);
        // The text DirectX 12's backend gives FXC, counted on any host before the device is
        // opened. No clock is read (CLAUDE.md, "Tests are deterministic"): the time of each
        // step is the time between its two lines in the job's log, which stamps every line
        // as the runner reads it, the child's error output reaching it unbuffered.
        crate::tests::trace(&format!("fxc probe child: {spec}: hlsl begins"));
        let hlsl = hlsl_bytes(&source, HLSL_CAP, crate::depth::spawned);
        crate::tests::trace(&format!(
            "fxc probe child: {spec}: {}",
            traced(&hlsl.to_string())
        ));
        let gpu = crate::Gpu::open(wgpu::Backends::all(), crate::Limits::WebGpu)
            .expect("a GPU of its own")
            .reading_at_most(Depth::at_most(16_000).expect("a depth"))
            .reading_broad_at_most(crate::Breadth::MOST);
        crate::tests::trace(&format!("fxc probe child: {spec} on {}", gpu.adapter()));
        let said = if let Hlsl::Past(cap) = hlsl {
            format!(
                "not compiled: its HLSL text passes {cap} bytes, which wgpu-hal writes whole \
                 before FXC reads it"
            )
        } else {
            crate::tests::trace(&format!("fxc probe child: {spec}: compile begins"));
            let made = crate::Kernel::new(&gpu, &source, "main");
            crate::tests::trace(&format!(
                "fxc probe child: {spec}: compile ends, {}",
                if made.is_ok() { "compiled" } else { "refused" }
            ));
            match made.and_then(|kernel| kernel.run(&[], crate::Workgroups(1, 1, 1)).map(drop)) {
                Ok(()) => "ok".to_owned(),
                // The harness's own budget, before FXC: no refusal of the device to bisect.
                Err(error) => classed(&error),
            }
        };
        let mut stdout = std::io::stdout();
        drop(std::io::Write::write_all(
            &mut stdout,
            format!("FXC-RESULT {said}\n").as_bytes(),
        ));
        return;
    }
    let gpu =
        crate::Gpu::open(wgpu::Backends::all(), crate::Limits::WebGpu).expect("a GPU of its own");
    if !gpu.adapter().ends_with("(dx12)") {
        return;
    }
    crate::tests::trace(&format!("fxc probe on {}", gpu.adapter()));
    drop(gpu);
    // Every wait on a child is counted against `PROBE_BUDGET`; once it is spent, no child
    // starts, and every construct not probed in full is named.
    let mut spent = core::time::Duration::ZERO;
    let mut unprobed: Vec<String> = Vec::new();
    for (construct, most) in PROBED {
        let Some(limit) = next_wait(spent, PROBE_BUDGET) else {
            unprobed.push(format!("{construct} (not started)"));
            continue;
        };
        let (at_most, waited) = probe_once(construct, most, limit);
        spent = spent.saturating_add(waited);
        crate::tests::trace(&format!("fxc probe: {construct} {most}: {at_most}"));
        assert!(
            !at_most.starts_with("no result"),
            "the probe measured nothing: {construct} {most}: {at_most}"
        );
        if at_most.starts_with("ok") {
            crate::tests::trace(&format!(
                "fxc probe: {construct}: all {most} ({} levels)",
                levels_of(&probe_source(construct, most))
            ));
            continue;
        }
        if !at_most.starts_with("refused") {
            // Neither compiled nor refused by the device (an abort, a time past the child's
            // limit, a text past the cap): bisecting would read it as FXC's refusal.
            crate::tests::trace(&format!("fxc probe: {construct}: not bisected: {at_most}"));
            if limit < CHILD_LIMIT && at_most.starts_with("past") {
                unprobed.push(format!("{construct} (cut short by the budget)"));
            }
            continue;
        }
        let (mut good, mut bad) = (0_usize, most);
        // The count and outcome that ended the bisection otherwise than as compiled or refused.
        let mut stopped = None;
        while bad.saturating_sub(good) > 1 {
            let middle = good.midpoint(bad);
            let Some(step_limit) = next_wait(spent, PROBE_BUDGET) else {
                unprobed.push(format!("{construct} (bisected between {good} and {bad})"));
                stopped = Some((middle, "not probed: the probe's budget is spent".to_owned()));
                break;
            };
            let (outcome, step_waited) = probe_once(construct, middle, step_limit);
            spent = spent.saturating_add(step_waited);
            crate::tests::trace(&format!("fxc probe: {construct} {middle}: {outcome}"));
            assert!(
                !outcome.starts_with("no result"),
                "the probe measured nothing: {construct} {middle}: {outcome}"
            );
            if outcome.starts_with("ok") {
                good = middle;
            } else if outcome.starts_with("refused") {
                bad = middle;
            } else {
                stopped = Some((middle, outcome));
                break;
            }
        }
        let line = stopped.map_or_else(
            || {
                format!(
                    "fxc probe: {construct}: at most {good} of {most} ({} levels)",
                    levels_of(&probe_source(construct, good.max(1)))
                )
            },
            |(middle, outcome)| {
                format!("fxc probe: {construct}: bisection stopped at {middle}: {outcome}")
            },
        );
        crate::tests::trace(&line);
    }
    crate::tests::trace(&format!(
        "fxc probe: waited {} s of a budget of {} s",
        spent.as_secs(),
        PROBE_BUDGET.as_secs()
    ));
    if !unprobed.is_empty() {
        crate::tests::trace(&format!(
            "fxc probe: not probed in full: {}",
            unprobed.join(", ")
        ));
    }
}

#[test]
fn waits_for_each_child_within_the_probe_s_budget_and_the_windows_job() {
    // The budget is half the Windows job's limit, and a child's wait never passes what is left
    // of it, so the probe's waits end before the job does. Literals, in seconds.
    let seconds = core::time::Duration::from_secs;
    assert_eq!(
        WINDOWS_JOB,
        seconds(5_400),
        "the job's `timeout-minutes: 90`, in seconds"
    );
    assert_eq!(
        PROBE_BUDGET.saturating_mul(2),
        WINDOWS_JOB,
        "half the job's limit"
    );
    assert_eq!(
        next_wait(seconds(0), seconds(2_700)),
        Some(seconds(1_200)),
        "a child's limit"
    );
    assert_eq!(
        next_wait(seconds(2_000), seconds(2_700)),
        Some(seconds(700)),
        "the rest"
    );
    assert_eq!(
        next_wait(seconds(2_699), seconds(2_700)),
        Some(seconds(1)),
        "a second left"
    );
    assert_eq!(next_wait(seconds(2_700), seconds(2_700)), None, "spent");
    assert_eq!(
        next_wait(seconds(3_000), seconds(2_700)),
        None,
        "spent past it"
    );
    assert_eq!(
        traced(&format!("a\nb{}", "c".repeat(500))),
        format!("a | b{}", "c".repeat(395)),
        "on one line, cut at 400 characters"
    );
}
