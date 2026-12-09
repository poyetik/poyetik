//! Tests of the bindings read from a shader: each kind of buffer, its size and its scalar,
//! the globals an entry point does not use left out, and each refusal of a buffer given.

use super::{Access, Binding, Facts, Scalar, Size, bindings, facts_of, type_facts};
use crate::tests::only_binding;
use naga::ScalarKind;

use crate::tests::validated;
use core::fmt::Write as _;

/// A shader binding one buffer of each kind, declared out of order, with globals of every
/// size shape, one the entry point does not use, and globals that are no binding.
const SHADER: &str = "struct Params { count: u32, scale: f32 }
struct Words { header: vec4<u32>, items: array<vec4<u32>> }
struct Pair { low: i32, high: i32 }

@group(1) @binding(3) var<storage, read_write> words: Words;
@group(0) @binding(2) var<storage, read> values: array<f32>;
@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> pairs: array<Pair, 4>;
@group(0) @binding(5) var<storage, read_write> counter: atomic<u32>;
@group(0) @binding(6) var<uniform> matrix: mat2x2<f32>;
@group(2) @binding(0) var<storage, read_write> unused: array<u32>;
var<workgroup> shared_count: u32;
var<private> step: f32 = 1.0;

@compute @workgroup_size(1)
fn main() {
    shared_count = 1u;
    let scaled = values[0] * params.scale + f32(pairs[0].low) + matrix[0][0] + step;
    words.items[0] = vec4<u32>(u32(scaled), params.count, words.header.x, 0u);
    atomicAdd(&counter, 1u);
}

@compute @workgroup_size(1)
fn other() {
    unused[0] = 1u;
}

@vertex
fn shade() -> @builtin(position) vec4<f32> {
    return vec4<f32>(0.0);
}
";

/// The module of `source` and what naga's validator learned of it; `source` must be valid.
fn parsed(source: &str) -> (naga::Module, naga::valid::ModuleInfo) {
    validated(source, crate::Depth::DEFAULT, crate::Breadth::DEFAULT).expect("a valid shader")
}

/// The bindings of `entry` in `source`, which must be valid.
fn bindings_of(source: &str, entry: &str) -> Result<Vec<Binding>, String> {
    let (module, info) = parsed(source);
    bindings(&module, &info, entry)
}

#[test]
fn reads_each_used_buffer_in_group_then_binding_order() {
    let found = bindings_of(SHADER, "main").expect("a kernel");
    let summary: Vec<(u32, u32, Access, Size, Option<Scalar>)> = found
        .iter()
        .map(|binding| {
            (
                binding.group(),
                binding.binding(),
                binding.access(),
                binding.size(),
                binding.scalar(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (0, 0, Access::Uniform, Size::Fixed(8), None),
            (0, 1, Access::Read, Size::Fixed(32), Some(Scalar::I32)),
            (
                0,
                2,
                Access::Read,
                Size::Runtime {
                    base: 0,
                    stride: 4,
                    least: 4
                },
                Some(Scalar::F32)
            ),
            (0, 5, Access::ReadWrite, Size::Fixed(4), Some(Scalar::U32)),
            (0, 6, Access::Uniform, Size::Fixed(16), Some(Scalar::F32)),
            (
                1,
                3,
                Access::ReadWrite,
                Size::Runtime {
                    base: 16,
                    stride: 16,
                    least: 32
                },
                Some(Scalar::U32)
            ),
        ],
        "the buffers main binds, the unused one left out"
    );
    let other = bindings_of(SHADER, "other").expect("a kernel");
    assert_eq!(
        other
            .iter()
            .map(|binding| (binding.group(), binding.binding()))
            .collect::<Vec<_>>(),
        [(2, 0)],
        "each entry point binds what it uses"
    );
}

#[test]
fn refuses_an_entry_point_that_is_not_a_compute_one() {
    assert_eq!(
        bindings_of(SHADER, "missing"),
        Err("no compute entry point named missing".to_owned()),
        "no entry point of that name"
    );
    assert_eq!(
        bindings_of(SHADER, "shade"),
        Err("no compute entry point named shade".to_owned()),
        "a vertex entry point"
    );
}

#[test]
fn refuses_a_binding_that_is_not_a_buffer() {
    let source = "@group(0) @binding(4) var image: texture_storage_2d<rgba8unorm, write>;
@compute @workgroup_size(1)
fn main() {
    textureStore(image, vec2<i32>(0, 0), vec4<f32>(0.0));
}
";
    assert_eq!(
        bindings_of(source, "main"),
        Err("group 0 binding 4 is not a buffer: the harness binds buffers only".to_owned()),
        "a storage texture"
    );
}

#[test]
fn a_kernel_may_bind_nothing() {
    assert_eq!(
        bindings_of("@compute @workgroup_size(1)\nfn main() {}\n", "main"),
        Ok(Vec::new()),
        "no binding"
    );
}

#[test]
fn a_fixed_size_takes_exactly_its_bytes() {
    let binding = only_binding(
        "@group(0) @binding(0) var<storage, read_write> data: array<u32, 3>;
@compute @workgroup_size(1)
fn main() { data[0] = 1u; }
",
    );
    assert_eq!(binding.size(), Size::Fixed(12), "three words");
    assert_eq!(
        binding.refuses(12, Some(Scalar::U32)),
        None,
        "exactly its bytes"
    );
    assert_eq!(binding.refuses(12, None), None, "as bytes too");
    for wrong in [0, 8, 11, 13, 16] {
        assert_eq!(
            binding.refuses(wrong, None),
            Some(format!("{wrong} bytes given, 12 expected")),
            "{wrong} bytes"
        );
    }
}

#[test]
fn a_runtime_size_takes_its_base_then_whole_elements() {
    let binding = only_binding(
        "struct Data { first: vec4<f32>, rest: array<vec4<f32>> }
@group(0) @binding(0) var<storage, read_write> data: Data;
@compute @workgroup_size(1)
fn main() { data.rest[0] = data.first; }
",
    );
    assert_eq!(
        binding.size(),
        Size::Runtime {
            base: 16,
            stride: 16,
            least: 32
        },
        "a header, then elements, one at least"
    );
    for right in [32, 48, 16 + 16 * 1000] {
        assert_eq!(
            binding.refuses(right, Some(Scalar::F32)),
            None,
            "{right} bytes"
        );
    }
    for wrong in [0, 15, 16, 20, 33, 40] {
        assert_eq!(
            binding.refuses(wrong, None),
            Some(format!(
                "{wrong} bytes given, 16 then a positive multiple of 16 expected"
            )),
            "{wrong} bytes: below the header, the header alone, or a part of an element"
        );
    }
}

#[test]
fn a_structure_aligned_past_its_header_and_one_element_takes_its_span_at_least() {
    // The header's alignment pads the structure past the header and one element: WebGPU's
    // minimum binding size is the span, 32, not 16 + 4 (finding A1-5 of the second deep
    // review of WGSL block 1).
    let binding = only_binding(
        "struct Data { head: vec4<f32>, rest: array<f32> }
@group(0) @binding(0) var<storage, read_write> data: Data;
@compute @workgroup_size(1)
fn main() { data.rest[0] = data.head.x; }
",
    );
    assert_eq!(
        binding.size(),
        Size::Runtime {
            base: 16,
            stride: 4,
            least: 32
        },
        "a header of 16, elements of 4, the span of 32"
    );
    for right in [32, 36, 16 + 4 * 1000] {
        assert_eq!(binding.refuses(right, None), None, "{right} bytes");
    }
    for short in [20, 24, 28] {
        assert_eq!(
            binding.refuses(short, None),
            Some(format!(
                "{short} bytes given, at least 32 expected (its size with one element)"
            )),
            "{short} bytes: the header then whole elements, below the span"
        );
    }
    for wrong in [16, 22, 34] {
        assert_eq!(
            binding.refuses(wrong, None),
            Some(format!(
                "{wrong} bytes given, 16 then a positive multiple of 4 expected"
            )),
            "{wrong} bytes: the header alone, or a part of an element, said as such first"
        );
    }
}

#[test]
fn a_size_with_no_stride_takes_nothing() {
    let size = Size::Runtime {
        base: 0,
        stride: 0,
        least: 0,
    };
    assert_eq!(
        size.refuses(4),
        Some("4 bytes given, 0 then a positive multiple of 0 expected".to_owned()),
        "a stride of zero divides nothing"
    );
}

#[test]
fn the_values_given_must_be_of_the_shader_s_scalar() {
    let binding = only_binding(
        "@group(0) @binding(0) var<storage, read_write> data: array<i32>;
@compute @workgroup_size(1)
fn main() { data[0] = 1; }
",
    );
    assert_eq!(binding.refuses(4, Some(Scalar::I32)), None, "its scalar");
    for (given, name) in [(Scalar::U32, "u32"), (Scalar::F32, "f32")] {
        assert_eq!(
            binding.refuses(4, Some(given)),
            Some(format!("{name} values given, the shader declares i32")),
            "{name} values"
        );
    }
    assert_eq!(
        binding.refuses(6, Some(Scalar::I32)),
        Some("6 bytes given, 0 then a positive multiple of 4 expected".to_owned()),
        "the size is checked once the scalar fits"
    );
}

#[test]
fn a_structure_of_mixed_members_takes_bytes_only() {
    let binding = only_binding(
        "struct Mixed { count: u32, scale: f32 }
@group(0) @binding(0) var<storage, read_write> data: Mixed;
@compute @workgroup_size(1)
fn main() { data.count = 1u; }
",
    );
    assert_eq!(binding.scalar(), None, "several kinds");
    assert_eq!(binding.refuses(8, None), None, "bytes");
    assert_eq!(
        binding.refuses(8, Some(Scalar::U32)),
        Some(
            "u32 values given, the shader declares values of several kinds: give bytes".to_owned()
        ),
        "values of one kind"
    );
}

#[test]
fn a_packed_structure_of_one_scalar_takes_its_values() {
    let binding = only_binding(
        "struct Same { position: vec3<f32>, weight: f32 }
@group(0) @binding(0) var<storage, read_write> data: Same;
@compute @workgroup_size(1)
fn main() { data.weight = 1.0; }
",
    );
    assert_eq!(binding.scalar(), Some(Scalar::F32), "four f32, no gap");
    assert_eq!(binding.size(), Size::Fixed(16), "the structure's span");
    assert_eq!(binding.refuses(16, Some(Scalar::F32)), None, "as values");
}

#[test]
fn a_layout_with_padding_takes_bytes_only() {
    for (declared, size) in [
        (
            "struct Gap { low: u32, high: vec2<u32> }",
            "var<storage, read_write> data: Gap;",
        ),
        (
            "struct Tail { position: vec3<f32> }",
            "var<storage, read_write> data: Tail;",
        ),
        ("", "var<storage, read_write> data: array<vec3<f32>>;"),
        ("", "var<storage, read_write> data: mat3x3<f32>;"),
        ("", "var<storage, read_write> data: array<mat2x3<f32>, 2>;"),
    ] {
        let source = format!(
            "{declared}\n@group(0) @binding(0) {size}\n@compute @workgroup_size(1)\nfn main() {{ _ = &data; }}\n"
        );
        let binding = only_binding(&source);
        assert_eq!(binding.scalar(), None, "{size}: padding between its values");
        let bytes = match binding.size() {
            Size::Fixed(bytes) => bytes,
            Size::Runtime { stride, .. } => stride,
        };
        let given = if size.contains("u32") {
            Scalar::U32
        } else {
            Scalar::F32
        };
        assert_eq!(
            binding.refuses(bytes, Some(given)),
            Some(format!(
                "{given} values given, the shader lays its values out with padding between them: give bytes, padding included"
            )),
            "{size}"
        );
        assert_eq!(binding.refuses(bytes, None), None, "{size}: as bytes");
    }
}

#[test]
fn a_layout_with_no_padding_takes_its_values() {
    for size in [
        "var<storage, read_write> data: array<vec4<f32>>;",
        "var<storage, read_write> data: array<vec2<f32>, 3>;",
        "var<storage, read_write> data: mat4x2<f32>;",
        "var<storage, read_write> data: array<mat3x2<f32>, 2>;",
        "var<storage, read_write> data: array<mat2x4<f32>, 2>;",
    ] {
        let source = format!(
            "@group(0) @binding(0) {size}\n@compute @workgroup_size(1)\nfn main() {{ _ = &data; }}\n"
        );
        assert_eq!(
            only_binding(&source).scalar(),
            Some(Scalar::F32),
            "{size}: no padding"
        );
    }
}

#[test]
fn a_scalar_other_than_the_three_has_none() {
    for (kind, width) in [
        (ScalarKind::Float, 2),
        (ScalarKind::Float, 8),
        (ScalarKind::Uint, 8),
        (ScalarKind::Sint, 8),
        (ScalarKind::Bool, 1),
    ] {
        assert_eq!(Scalar::of(kind, width), None, "{kind:?} of {width} bytes");
    }
}

#[test]
fn names_each_scalar() {
    assert_eq!(
        [Scalar::U32, Scalar::I32, Scalar::F32].map(|scalar| scalar.to_string()),
        ["u32", "i32", "f32"],
        "the names WGSL gives them"
    );
}

#[test]
fn a_type_of_another_module_has_no_size_nor_scalar() {
    let (module, _) = validated(
        "@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(1)
fn main() { data[0] = 1u; }
",
        crate::Depth::DEFAULT,
        crate::Breadth::DEFAULT,
    )
    .expect("a valid shader");
    let (_, global) = module.global_variables.iter().next().expect("a global");
    let empty = naga::Module::default();
    assert_eq!(
        facts_of(&type_facts(&empty), global.ty),
        Facts {
            scalar: None,
            packed: false,
            size: Size::Fixed(0)
        },
        "no such type"
    );
}

#[test]
fn reads_as_bytes_a_type_held_before_one_it_is_made_of() {
    // A module naga has not validated: `replace` puts the array where the u32 was, before
    // the f32 it is made of, which one pass in the arena's order reads before it knows it.
    let scalar = |scalar| naga::Type {
        name: None,
        inner: naga::TypeInner::Scalar(scalar),
    };
    let mut module = naga::Module::default();
    let first = module
        .types
        .insert(scalar(naga::Scalar::U32), naga::Span::UNDEFINED);
    let element = module
        .types
        .insert(scalar(naga::Scalar::F32), naga::Span::UNDEFINED);
    module.types.replace(
        first,
        naga::Type {
            name: None,
            inner: naga::TypeInner::Array {
                base: element,
                size: naga::ArraySize::Dynamic,
                stride: 4,
            },
        },
    );
    assert_eq!(
        (first.index(), element.index()),
        (0, 1),
        "the array before its element"
    );
    assert_eq!(
        type_facts(&module),
        vec![
            Facts {
                scalar: None,
                packed: false,
                size: Size::Runtime {
                    base: 0,
                    stride: 4,
                    least: 4
                }
            },
            Facts {
                scalar: Some(Scalar::F32),
                packed: true,
                size: Size::Fixed(4)
            }
        ],
        "the array read as bytes, never as values it may not hold, its size its own; its \
         element as f32"
    );
}

#[test]
fn a_type_that_is_no_buffer_has_no_scalar() {
    let (module, _) = parsed(
        "@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var pick: sampler;
@compute @workgroup_size(1)
fn main() {}
",
    );
    for (_, global) in module.global_variables.iter() {
        assert_eq!(
            type_facts(&module).get(global.ty.index()),
            Some(&Facts::BYTES),
            "{:?}",
            global.name
        );
    }
}

#[test]
fn a_layout_of_mixed_members_with_padding_says_its_kinds() {
    let binding = only_binding(
        "struct Mixed { count: u32, offset: vec2<f32> }
@group(0) @binding(0) var<storage, read_write> data: Mixed;
@compute @workgroup_size(1)
fn main() { data.count = 1u; }
",
    );
    assert_eq!(binding.scalar(), None, "two kinds, and a gap");
    assert_eq!(
        binding.refuses(16, Some(Scalar::U32)),
        Some(
            "u32 values given, the shader declares values of several kinds: give bytes".to_owned()
        ),
        "the kinds, the first reason values cannot be given"
    );
}

/// A storage buffer of `S{levels}`, where `S0` holds one `u32` and each `S{n}` two of
/// `S{n - 1}`: `2^levels` values, each structure shared by both members of the next.
fn doubled(levels: u32) -> String {
    let structures = (1..=levels).fold(String::new(), |mut text, level| {
        let below = level.saturating_sub(1);
        // Writing to a String cannot fail.
        let _written = writeln!(text, "struct S{level} {{ a: S{below}, b: S{below} }}");
        text
    });
    format!(
        "struct S0 {{ a: u32 }}\n{structures}\
         @group(0) @binding(0) var<storage, read_write> data: S{levels};\n\
         @compute @workgroup_size(1)\nfn main() {{ data.a = data.b; }}\n"
    )
}

#[test]
fn reads_the_deepest_doubling_naga_accepts() {
    // 2^LEVELS values of 4 bytes, the largest buffer type naga lays out, read right. That
    // each type is read once is held by construction, not by this test: `type_facts` is one
    // loop over naga's arena, reading only the entries before, and no function of
    // `layout.rs` calls itself, so a walk of each structure's tree, which would visit every
    // one of the 2^LEVELS values, cannot come back without rewriting that loop (finding
    // A5-6 of the second deep review of WGSL block 1). The module is parsed, not validated:
    // naga's validation of a doubling grows with its values (on the maintainer's Mac,
    // 2026-11-25: 0.17 s at 20 levels, 40 s at 28), a cost every mutant of the crate would
    // pay again, and what the harness reads of a type needs its declarations only.
    const LEVELS: u32 = 28;
    let module = naga::front::wgsl::parse_str(&doubled(LEVELS)).expect("the deepest doubling");
    let (_, global) = module.global_variables.iter().next().expect("its binding");
    assert_eq!(
        type_facts(&module).get(global.ty.index()),
        Some(&Facts {
            scalar: Some(Scalar::U32),
            packed: true,
            size: Size::Fixed(4_u64 << LEVELS),
        }),
        "one scalar, packed, every one of its 2^{LEVELS} values"
    );
    assert_eq!(
        validated(
            &doubled(LEVELS.saturating_add(1)),
            crate::Depth::DEFAULT,
            crate::Breadth::DEFAULT
        )
        .map(drop)
        .map_err(|refused| refused.to_string()),
        // Its line 30 declares S29, the structure too large: naga refuses it as it parses.
        Err("30:1: parse error: type is too large".to_owned()),
        "one doubling more is past what naga lays out"
    );
}
