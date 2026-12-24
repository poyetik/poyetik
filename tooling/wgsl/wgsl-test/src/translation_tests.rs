//! Tests of the HLSL text's budget: the sink stops at its budget and never takes a cut text as
//! whole, a text passes exactly one byte past its own length, counted apart by naga's writer
//! into the test's own sink, and each binding is given the register wgpu-hal gives it.

use core::fmt::Write as _;

use super::{counting, options, passes, written};
use crate::tests::{constants_chain, tallied};

#[test]
fn stops_at_its_budget_and_never_takes_a_cut_text_as_whole() {
    let mut sink = counting(5);
    assert_eq!(sink.write_str("abc"), Ok(()), "3 bytes of 5");
    assert_eq!(sink.write_str("de"), Ok(()), "5 bytes of 5: at the budget");
    assert_eq!(
        (sink.bytes, sink.passed),
        (5, false),
        "whole, at the budget"
    );
    assert_eq!(
        sink.write_str("f"),
        Err(core::fmt::Error),
        "one byte past it, refused"
    );
    assert_eq!((sink.bytes, sink.passed), (5, true), "cut, never whole");
    assert_eq!(
        sink.write_str(""),
        Err(core::fmt::Error),
        "every write after, an empty one included, refused"
    );
    assert_eq!(
        (sink.bytes, sink.passed),
        (5, true),
        "still cut: a write after the refusal never makes it whole again"
    );
    let mut none = counting(0);
    assert_eq!(none.write_str(""), Ok(()), "an empty write takes no byte");
    assert_eq!(
        none.write_str("a"),
        Err(core::fmt::Error),
        "no byte allowed"
    );
    assert_eq!((none.bytes, none.passed), (0, true), "cut at nothing");
}

#[test]
fn passes_its_budget_one_byte_past_the_whole_text_and_never_at_it() {
    // The whole text's length is counted by the test's own sink, through naga's writer called
    // by the test (`tallied`), never by the budget's code; at that length the text does not
    // pass, one byte under it it does, the writer then stopped at the first write past it.
    for count in [1_u32, 8] {
        let source = constants_chain(count);
        let whole = tallied(&source, u64::MAX);
        assert!(whole > 0, "{count} constants: a text written");
        let (module, info) = crate::validation::naga_checked(&source).expect("a valid source");
        let limits = wgpu::Limits::default();
        let passed = |budget| passes(&module, &info, "main", &[], &limits, budget);
        assert!(
            !passed(whole),
            "{count} constants: at the budget, the whole text"
        );
        assert!(
            !passed(u64::MAX),
            "{count} constants: within any larger budget"
        );
        let under = whole.checked_sub(1).expect("a text");
        assert!(
            passed(under),
            "{count} constants: one byte past the budget, never the cut text taken as whole"
        );
        assert!(passed(0), "{count} constants: no byte allowed");
        let mut text = String::new();
        assert_eq!(
            written(&module, &info, "main", &[], &limits, &mut text),
            Ok(()),
            "{count} constants: written whole"
        );
        assert_eq!(
            u64::try_from(text.len()).expect("a length"),
            whole,
            "{count} constants: the text DirectX 12's backend holds, byte for byte"
        );
    }
}

#[test]
fn writes_the_registers_wgpu_hal_gives_each_binding() {
    // wgpu-hal 30.0.2 (`dx12/device.rs`, `create_pipeline_layout`) gives every buffer of the
    // layout wgpu derives register space 0, counting each kind apart across the groups in
    // group then binding order: a uniform the next `b`, a storage buffer only read the next
    // `t`, one written the next `u`; then its special constants the `b` after the uniforms.
    // Without its binding, naga's writer leaves the entry point out of the text.
    let source = "@group(0) @binding(0) var<uniform> u0: vec4<u32>;
@group(0) @binding(2) var<storage, read> r0: array<u32>;
@group(0) @binding(3) var<storage, read_write> w0: array<u32>;
@group(1) @binding(0) var<storage, read_write> w1: array<u32>;
@group(1) @binding(1) var<uniform> u1: vec4<u32>;
@group(2) @binding(5) var<storage, read> r1: array<u32>;
@compute @workgroup_size(1) fn main() { w0[0] = u0.x + r0[0]; w1[0] = u1.x + r1[0]; }
";
    let (module, info) = crate::validation::naga_checked(source).expect("a valid source");
    let bindings = crate::layout::bindings(&module, &info, "main").expect("its buffers");
    let limits = wgpu::Limits::default();
    let target = |register| naga::back::hlsl::BindTarget {
        register,
        ..naga::back::hlsl::BindTarget::default()
    };
    let at = |group, binding| naga::ResourceBinding { group, binding };
    let given = options(&bindings, &limits);
    assert_eq!(
        given.binding_map,
        [
            (at(0, 0), target(0)),
            (at(0, 2), target(0)),
            (at(0, 3), target(0)),
            (at(1, 0), target(1)),
            (at(1, 1), target(1)),
            (at(2, 5), target(1)),
        ]
        .into_iter()
        .collect::<naga::back::hlsl::BindingMap>(),
        "b0 t0 u0, then u1 b1, then t1"
    );
    assert_eq!(
        given.special_constants_binding,
        Some(target(2)),
        "the special constants after the two uniforms"
    );
    let mut text = String::new();
    assert_eq!(
        written(&module, &info, "main", &bindings, &limits, &mut text),
        Ok(()),
        "written whole"
    );
    assert!(
        text.contains("ConstantBuffer<NagaConstants> _NagaConstants: register(b2);\n"),
        "the special constants at b2: {text}"
    );
    assert!(
        text.contains("[numthreads(1, 1, 1)]"),
        "the entry point written: {text}"
    );
}

#[test]
fn leaves_a_source_naga_cannot_translate_to_the_backends() {
    // An override with no default value: naga's `process_overrides` refuses it before any byte
    // is written, as wgpu's own call on every backend refuses it, so the budget, even of no
    // byte, does not refuse it; the harness's own refusal of it follows (`Kernel::new`).
    let source = "override unset: u32;
@group(0) @binding(0) var<storage, read_write> o: u32;
@compute @workgroup_size(1) fn main() { o = unset; }
";
    let (module, info) = crate::validation::naga_checked(source).expect("a valid source");
    let bindings = crate::layout::bindings(&module, &info, "main").expect("its buffers");
    let limits = wgpu::Limits::default();
    assert!(
        !passes(&module, &info, "main", &bindings, &limits, 0),
        "no text, so none past the budget"
    );
    let mut text = String::new();
    assert_eq!(
        written(&module, &info, "main", &bindings, &limits, &mut text),
        Err(
            "Missing value for pipeline-overridable constant with identifier string: 'unset'"
                .to_owned()
        ),
        "naga's refusal, in its words, and no text"
    );
    assert_eq!(text, "", "nothing written");
}
