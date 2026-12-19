//! Tests of naga's height: known trees measured exactly, chains of `if` along `else`
//! branches told from other nestings, trees taller than any recursion would hold, and the
//! refusals of `validate` passed on.

use core::fmt::Write as _;

use super::{NagaHeight, Past, held, naga_height, naga_height_within};
use crate::depth::{Construct, Counted, Deep};
use crate::tests::{STORAGE, chain, returning};
use crate::{Breadth, Depth};

/// The heights of `source`, which must be valid.
fn height(source: &str) -> NagaHeight {
    naga_height(source).expect("a valid source")
}

#[test]
fn measures_each_expression_as_naga_lowers_it() {
    assert_eq!(
        height("fn f() -> u32 { return 1u; }").tallest_expression(),
        1,
        "a literal"
    );
    assert_eq!(
        height("fn f(x: u32) -> u32 { return x + x; }").tallest_expression(),
        2,
        "an addition"
    );
    assert_eq!(
        height("fn f(x: u32) -> u32 { return x + x + x; }").tallest_expression(),
        3,
        "a chain, left to right"
    );
    // Nested indices on a storage array: a load of an access each, 2n + 1 tall (finding M05 of the
    // fourth deep review of the WGSL proof suite, its probe: 8 gave 17, 32 gave 65).
    for (count, tall) in [(1_usize, 3_u32), (8, 17), (32, 65)] {
        let nested = format!("{}0u{}", "o[".repeat(count), "]".repeat(count));
        assert_eq!(
            height(&format!("{STORAGE}fn f() -> u32 {{ return {nested}; }}")).tallest_expression(),
            tall,
            "{count} nested indices"
        );
    }
    // The tallest of every function and entry point.
    assert_eq!(
        height(
            "fn f(x: u32) -> u32 { return x; }\n\
             @compute @workgroup_size(1) fn main() { var x = 1u; x = x + x + x + x; }"
        )
        .tallest_expression(),
        5,
        "an entry point's own expressions: a load of x, three additions, the store's value"
    );
}

#[test]
fn counts_the_chains_of_if_along_their_else_branches_alone() {
    let body = |statements: &str| format!("fn f(x: u32) {{ {statements} }}");
    assert_eq!(height(&body("var y = x;")).if_chain(), 0, "no if");
    assert_eq!(height(&body("if x == 0u { }")).if_chain(), 1, "an if alone");
    assert_eq!(
        height(&body(
            "if x == 0u { } else if x == 1u { } else if x == 2u { }"
        ))
        .if_chain(),
        3,
        "a chain of two else if"
    );
    assert_eq!(
        height(&body(
            "if x == 0u { } else { if x == 1u { } else { if x == 2u { } } }"
        ))
        .if_chain(),
        3,
        "the same chain written with braces, which naga's tree does not tell apart"
    );
    assert_eq!(
        height(&body("if x == 0u { if x == 1u { if x == 2u { } } }")).if_chain(),
        1,
        "nested in the branches taken, no chain"
    );
    assert_eq!(
        height(&body(
            "loop { if x == 0u { break; } else if x == 1u { break; } }"
        ))
        .if_chain(),
        2,
        "a chain inside a loop, which starts none"
    );
}

#[test]
fn counts_the_levels_naga_inserts_that_no_token_writes() {
    // Findings C4b-04 and C4b-77 of the fourth deep review of the WGSL proof suite: naga lowers `x
    // op= e` to an operation over a load of `x`, and wraps the scalar of a vector's `+ - / %` in a
    // splat, levels no token of the source wrote, so that the scan, counting such an operator one
    // level and an assignment by one none, accepted at a depth trees taller than it by more than
    // the load of a variable (heights from the review's probe). Counted two levels each, the least
    // depth accepted rises with them, and naga's tree stays within two of it, the room a load of a
    // variable takes.
    let least = |source: &str| {
        (1..=16_u32).find(|&depth| crate::depth::counted(source, depth, Breadth::MOST).is_ok())
    };
    let vectors = "fn f(v: vec2<f32>, s: f32) -> f32 { return ";
    for (what, source, depth, tall) in [
        // `+` two, a `dot` bracket one, around the inner `+`'s two: 2 + (1 + 2), and the
        // outer bracket's one, 6; the signature's 3 within it.
        (
            "one round of a splat",
            format!("{vectors}dot(v + dot(v + s, v), v); }}"),
            6,
            7,
        ),
        // One round more: 2 + (1 + 6), 9.
        (
            "two rounds of a splat",
            format!("{vectors}dot(v + dot(v + dot(v + s, v), v), v); }}"),
            9,
            10,
        ),
        // `+=` two and `+` two.
        (
            "an assignment by an operator",
            "fn f() { var x = 1u; x += x + x; }".to_owned(),
            4,
            4,
        ),
        // Three `+`, two each.
        (
            "the loads of a variable",
            "@compute @workgroup_size(1) fn main() { var x = 1u; x = x + x + x + x; }".to_owned(),
            6,
            5,
        ),
    ] {
        assert_eq!(
            least(&source),
            Some(depth),
            "{what}: the least depth accepted"
        );
        let measured = height(&source).tallest_expression();
        assert_eq!(measured, tall, "{what}: naga's tree");
        assert!(
            measured <= depth + 2,
            "{what}: {measured} within {depth} + 2"
        );
    }
}

#[test]
fn measures_trees_taller_than_a_recursion_would_hold() {
    // At the default depth's limit, as tall as naga builds them, the module made and dropped on a
    // large thread and measured on one of `WALKED`, where a recursive walk of the same trees
    // overflows (the controls of `tests/depth.rs`, `a_recursive_walk_of_naga_s_*`): finding C4b-33
    // of the fourth deep review of the WGSL proof suite.
    let measured = |source: String| {
        std::thread::Builder::new()
            .stack_size(64 << 20_u32)
            .spawn(move || {
                let module = naga::front::wgsl::parse_str(&source).expect("a source naga parses");
                std::thread::scope(|scope| {
                    std::thread::Builder::new()
                        .stack_size(WALKED)
                        .spawn_scoped(scope, || super::of(&module))
                        .expect("a thread")
                        .join()
                        .expect("no panic")
                })
            })
            .expect("a thread")
            .join()
            .expect("no panic")
    };
    // The default depth and its links pinned as literals before they size the sources, so
    // that a change of either fails here, naming it, and never shrinks the trees unseen.
    let levels = Depth::DEFAULT.levels();
    assert_eq!(levels, 4_096, "the default depth");
    let within = crate::depth::links_within(levels);
    assert_eq!(within, 1_024, "the links the default depth allows");
    let (products, links) = (
        usize::try_from(levels).expect("a count"),
        usize::try_from(within).expect("a count"),
    );
    let chain = returning(&chain(products));
    assert_eq!(
        measured(chain).tallest_expression(),
        4_097,
        "4,096 products"
    );
    let blocks = " else if x == 1u { }".repeat(links);
    assert_eq!(
        measured(format!("fn f(x: u32) {{ if x == 0u {{ }}{blocks} }}")).if_chain(),
        1_025,
        "1,024 links"
    );
}

/// The stack the walk is measured on, explicit so that no `RUST_MIN_STACK` changes it: the
/// size `tests/depth.rs` gives its recursive walk, which overflows it.
const WALKED: usize = 64 << 10_u32;

#[test]
fn reaches_a_chain_inside_each_statement_that_holds_a_block() {
    // A chain of two `if` read inside each block naga's statements hold, through the one classifier
    // of them (finding C4b-35 of the fourth deep review of the WGSL proof suite): a block that walk
    // skipped leaves 1 or none.
    let pair = "if x == 0u { } else if x == 1u { }";
    for (what, body) in [
        ("a bare block", format!("{{ {pair} }}")),
        ("a case", format!("switch x {{ default {{ {pair} }} }}")),
        ("a loop's body", format!("loop {{ {pair} break; }}")),
        (
            "a loop's continuing block",
            format!("loop {{ if x == 2u {{ break; }} continuing {{ {pair} }} }}"),
        ),
        ("an accept block", format!("if x == 3u {{ {pair} }}")),
    ] {
        assert_eq!(
            height(&format!("fn f(x: u32) {{ {body} }}")).if_chain(),
            2,
            "{what}"
        );
    }
}

#[test]
fn reads_a_let_s_name_as_naga_s_writers_read_it() {
    // The light review of the fixes of the fourth deep review of the WGSL proof suite: naga's `let`
    // keeps its initializer's handle, and each later use reads that handle again, so its arena
    // alone makes a chain of n lets n + 1 tall; naga's writers print a name a `let` gives where it
    // is read, a leaf, which is the height they recurse over and the one measured. A chain of lets
    // each a product of the one before is 2 tall, accepted at a depth of 1.
    let chain = |lets: usize| {
        let mut body = String::from("let a0 = x * x;");
        for index in 1..lets {
            write!(body, " let a{index} = a{} * a{};", index - 1, index - 1).expect("written");
        }
        format!("fn f(x: u32) -> u32 {{ {body} return a{}; }}", lets - 1)
    };
    let one = Depth::at_most(1).expect("a depth");
    for lets in [1_usize, 3, 100] {
        assert_eq!(
            naga_height_within(&chain(lets), one, Breadth::DEFAULT)
                .map(NagaHeight::tallest_expression),
            Ok(2),
            "a chain of {lets} lets"
        );
    }
    // A name read inside an expression is a leaf of it, and the expression it names keeps
    // its own height: three additions over a `let` of two.
    assert_eq!(
        height("fn f(x: u32) -> u32 { let a = x + x + x; return a + a + a + a; }")
            .tallest_expression(),
        4,
        "a let's own height, and three additions over its name"
    );
}

/// A sampled texture and a sampler, for the image operands' tests.
const IMAGES: &str = "@group(0) @binding(0) var t: texture_2d<f32>;\n\
                      @group(0) @binding(1) var s: sampler;\n";

#[test]
fn measures_every_operand_an_image_expression_holds() {
    // Finding C4b-06 of the fourth deep review of the WGSL proof suite: the level of a sample and
    // of a size query stood behind `..`, never measured. Each operand here is three operations
    // tall, so that the image expression over it is 4.
    for (what, body) in [
        (
            "a size query's level",
            "fn f(x: u32) -> vec2<u32> { return textureDimensions(t, x + x + x); }",
        ),
        (
            "a sample's exact level",
            "fn f(c: vec2<f32>, x: f32) -> vec4<f32> { return textureSampleLevel(t, s, c, x + x + x); }",
        ),
        (
            "a sample's bias",
            "@fragment fn f(@location(0) c: vec2<f32>, @location(1) x: f32) -> @location(0) vec4<f32> \
             { return textureSampleBias(t, s, c, x + x + x); }",
        ),
        (
            "a sample's gradient in x",
            "fn f(c: vec2<f32>, g: vec2<f32>, d: vec2<f32>) -> vec4<f32> \
             { return textureSampleGrad(t, s, c, g + g + g, d); }",
        ),
        (
            "a sample's gradient in y",
            "fn f(c: vec2<f32>, g: vec2<f32>, d: vec2<f32>) -> vec4<f32> \
             { return textureSampleGrad(t, s, c, d, g + g + g); }",
        ),
    ] {
        assert_eq!(
            height(&format!("{IMAGES}{body}")).tallest_expression(),
            4,
            "{what}"
        );
    }
}

#[test]
fn measures_each_arm_as_naga_lowers_it() {
    // Finding C4b-09 of the fourth deep review of the WGSL proof suite: one row per arm of
    // `operands` and `blocks` no other test reaches, each height derived by hand from naga's
    // lowering (an argument or a global 1, each operation one more than its tallest operand), never
    // read from the code.
    let images = "@group(0) @binding(0) var t: texture_2d<f32>;\n\
                  @group(0) @binding(1) var s: sampler;\n\
                  @group(0) @binding(2) var d: texture_depth_2d;\n\
                  @group(0) @binding(3) var sc: sampler_comparison;\n\
                  @group(0) @binding(4) var ta: texture_2d_array<f32>;\n";
    for (what, body, expected) in [
        // x + x is 2, the vector over it 3, its component 4.
        (
            "a vector built",
            "fn f(x: u32) -> u32 { return vec2(x, x + x).y; }",
            (4, 0),
        ),
        (
            "a vector splat",
            "fn f(x: u32) -> u32 { return vec2<u32>(x + x).y; }",
            (4, 0),
        ),
        // The vector 2, its swizzle 3, a component of that 4.
        (
            "a swizzle",
            "fn f(x: u32) -> u32 { return vec2(x, x).yx.x; }",
            (4, 0),
        ),
        // x + x and x == 0u are 2, the selection over them 3.
        (
            "a selection",
            "fn f(x: u32) -> u32 { return select(x, x + x, x == 0u); }",
            (3, 0),
        ),
        // The coordinate 2, the level 3, the load over them 4.
        (
            "a texel load's level",
            "fn f(i: i32) -> vec4<f32> { return textureLoad(t, vec2<i32>(i, i), i + i + i); }",
            (4, 0),
        ),
        // A query of the texture alone: the texture 1, the query 2.
        (
            "a query of levels",
            "fn f() -> u32 { return textureNumLevels(t); }",
            (2, 0),
        ),
        (
            "a size query without a level",
            "fn f() -> vec2<u32> { return textureDimensions(t); }",
            (2, 0),
        ),
        // The coordinate 3, the sample 4: a sample at the base level.
        (
            "a sample at level zero",
            "fn f(c: vec2<f32>) -> vec4<f32> { return textureSampleBaseClampToEdge(t, s, c + c + c); }",
            (4, 0),
        ),
        (
            "a sample's automatic level",
            "@fragment fn f(@location(0) c: vec2<f32>) -> @location(0) vec4<f32> \
             { return textureSample(t, s, c + c + c); }",
            (4, 0),
        ),
        (
            "a sample's depth reference",
            "fn f(c: vec2<f32>, r: f32) -> f32 { return textureSampleCompareLevel(d, sc, c, r + r + r); }",
            (4, 0),
        ),
        (
            "a sample's array index",
            "fn f(c: vec2<f32>, i: i32) -> vec4<f32> { return textureSampleLevel(ta, s, c, i + i + i, 0.0); }",
            (4, 0),
        ),
        // An `if` in a bare block of an `else` starts a chain of its own: 1, not 2, as an
        // `else if` would be.
        (
            "a bare block",
            "fn f(x: u32) -> u32 { if x == 0u { return 1u; } else { { if x == 1u { return 2u; } } } \
             return x; }",
            (2, 1),
        ),
        // So does an `if` in a case of a `switch` in an `else`.
        (
            "a switch",
            "fn f(x: u32) -> u32 { if x == 0u { return 1u; } else { switch x { default { \
             if x == 1u { return 2u; } } } } return x; }",
            (2, 1),
        ),
    ] {
        let found = height(&format!("{images}{body}"));
        let tallest = found.tallest_expression();
        assert_eq!((tallest, found.if_chain()), expected, "{what}");
    }
    // The cooperative matrices, which validation refuses without their capability, read from
    // the front end's module: a pointer `&a[0]` is 2, a stride x + x + x 3, a load over them
    // 4, a load with its stride inferred (a literal) 3, and their product over three loads 5.
    let matrices = "enable wgpu_cooperative_matrix;\n\
                    @group(0) @binding(0) var<storage, read_write> a: array<f32>;\n";
    for (what, body, expected) in [
        (
            "a cooperative load",
            "fn f(x: u32) { let m = coopLoad<coop_mat8x8<f32, A>>(&a[0], x + x + x); }",
            4,
        ),
        (
            "a cooperative product",
            "fn f(x: u32) { let m = coopMultiplyAdd(coopLoad<coop_mat8x8<f32, A>>(&a[0], x + x + x), \
             coopLoad<coop_mat8x8<f32, B>>(&a[0]), coopLoad<coop_mat8x8<f32, C>>(&a[0])); }",
            5,
        ),
    ] {
        let module = naga::front::wgsl::parse_str(&format!("{matrices}{body}"))
            .unwrap_or_else(|error| panic!("{what}: {error}"));
        assert_eq!(super::of(&module).tallest_expression(), expected, "{what}");
    }
}

#[test]
fn holds_each_part_to_its_bound_at_its_edge() {
    // Counts of a deepest expression of 3 and one declaration: values at most 1 + 5, the
    // module's own at most 3 + the larger of 1 and the values', a function's at most 3 + the
    // larger of 2 and the values'; each larger taken on both of its sides.
    let counted = Counted {
        reached: 0,
        expression: 3,
        declared: 1,
    };
    let at = |tallest_expression, globals, values| NagaHeight {
        tallest_expression,
        globals,
        values,
        if_chain: 0,
    };
    assert_eq!(
        held(at(9, 9, 6), counted),
        Ok(()),
        "each at its bound, values 6"
    );
    assert_eq!(
        held(at(5, 4, 1), counted),
        Ok(()),
        "at 3 + 2 and 3 + 1, values 1"
    );
    assert_eq!(
        held(at(9, 9, 7), counted),
        Err(Past::Values {
            height: 7,
            bound: 6
        })
    );
    assert_eq!(
        held(at(9, 10, 6), counted),
        Err(Past::Globals {
            height: 10,
            bound: 9
        })
    );
    assert_eq!(
        held(at(5, 5, 1), counted),
        Err(Past::Globals {
            height: 5,
            bound: 4
        })
    );
    assert_eq!(
        held(at(10, 9, 6), counted),
        Err(Past::Functions {
            height: 10,
            bound: 9
        })
    );
    assert_eq!(
        held(at(6, 4, 1), counted),
        Err(Past::Functions {
            height: 6,
            bound: 5
        })
    );
}

#[test]
fn holds_the_trees_the_old_bound_did_not() {
    // Findings C4b-04 and C4b-05 of the fourth deep review of the WGSL proof suite: a variable's
    // load, and a constant's value copied into the function that reads it, taller than the scan's
    // count and one. Each is held to the scan's counts of it, and passed the old bound, the deepest
    // count and one. Heights and counts derived by hand: `x * x * x * x` three products over loads
    // of `x`, 2 tall, so 5, the scan's 3 levels; `c[i]` an access of a copy of `c`'s abstract
    // value, a vector of a vector of a vector of a literal, so 5, the index's 2 levels and its
    // bracket; `let t = e` a copy of a value of four arrays over a vector of literals, so 6, the
    // scan's 1 level; `array(c)[x].a.a` two members of an access of an array of a copy of
    // `S2(S1(1i))`, so 7, the scan's 5 levels.
    for (what, source, tall, value, deepest) in [
        (
            "a variable's loads",
            "@compute @workgroup_size(1) fn main() { var x = 1u; x = x * x * x * x; }",
            5,
            1,
            3,
        ),
        (
            "an abstract vector of vectors, indexed",
            "const c = vec4(vec3(vec2(1.0, 2.0), 3.0), 4.0);\n\
             fn f(i: i32) -> f32 { return c[i]; }",
            5,
            4,
            3,
        ),
        (
            "an abstract array of arrays, each a declaration",
            "const a = vec2(1.0, 2.0);\nconst b = array(a, a);\nconst c = array(b, b);\n\
             const d = array(c, c);\nconst e = array(d, d);\n\
             fn f() -> f32 { let t = e; return 0.0; }",
            6,
            6,
            1,
        ),
        (
            "a constant structure of a structure, in a constant expression",
            "struct S1 { a: i32 }\nstruct S2 { a: S1 }\nconst c = S2(S1(1i));\n\
             fn f(x: i32) -> i32 { return array(c)[x].a.a; }",
            7,
            4,
            5,
        ),
    ] {
        let module = naga::front::wgsl::parse_str(source).expect("a source naga lowers");
        let measured = super::of(&module);
        let counted = crate::depth::counted(source, Depth::MOST.levels(), Breadth::MOST)
            .expect("within the most depth");
        assert_eq!(
            (
                measured.tallest_expression(),
                measured.values(),
                counted.expression
            ),
            (tall, value, deepest),
            "{what}: naga's tree, its tallest value, the scan's deepest count"
        );
        assert_eq!(held(measured, counted), Ok(()), "{what}: held");
        assert!(tall > deepest + 1, "{what}: past the old bound");
    }
}

#[test]
fn holds_the_deepest_value_no_declaration_pays_for() {
    // A matrix's column of a vector of a vector of a vector of a literal: five levels of a
    // value whose only declaration is its `const`, `UNPAID`, abstract (copied into the
    // function) and concrete (in the module's own arena) alike.
    for matrix in ["mat4x4", "mat4x4f"] {
        let source = format!(
            "const m = {matrix}(vec4(vec3(vec2(1.0, 2.0), 3.0), 4.0), vec4(1.0), vec4(1.0), \
             vec4(1.0));\nfn f(i: i32) -> f32 {{ return m[i][i]; }}"
        );
        let module = naga::front::wgsl::parse_str(&source).expect("a source naga lowers");
        let measured = super::of(&module);
        let counted = crate::depth::counted(&source, Depth::MOST.levels(), Breadth::MOST)
            .expect("within the most depth");
        assert_eq!(
            (measured.values(), counted.declared, super::UNPAID),
            (5, 2, 5),
            "{matrix}: its value, its declarations (`const` and `fn`), the levels unpaid"
        );
        assert_eq!(held(measured, counted), Ok(()), "{matrix}");
    }
}

#[test]
fn measures_the_module_s_own_expressions() {
    // Finding C4b-11 of the same pass: an override's initializer stays in the module's own
    // arena, which was never measured. Five additions over an override: 6, apart from the
    // functions' and the constants', whether a
    // function reads it or not.
    let overrides = "override a: u32 = 1u;\noverride b: u32 = a + a + a + a + a + a;\n";
    for main in [
        "@compute @workgroup_size(1) fn main() { }",
        "@compute @workgroup_size(1) fn main() { _ = b; }",
    ] {
        let measured = naga_height(&format!("{overrides}{main}")).expect("a valid source");
        assert_eq!(
            (measured.globals(), measured.values()),
            (6, 1),
            "{main}: the module's own, no value but a literal"
        );
    }
}

#[test]
fn bounds_an_operand_not_yet_measured_by_the_arena_s_length() {
    // Finding C4b-44 of the same pass: an operand after what reads it, which naga's
    // validator refuses and its front end never writes, counted 0, the one direction that
    // hides a scan's undercount. Counted as the arena's length, a height none in it passes:
    // an addition over the second of two expressions is 2 + 1.
    let mut other = naga::Arena::new();
    let _first = other.append(
        naga::Expression::Literal(naga::Literal::U32(1)),
        naga::Span::UNDEFINED,
    );
    let later = other.append(
        naga::Expression::Literal(naga::Literal::U32(2)),
        naga::Span::UNDEFINED,
    );
    let mut arena = naga::Arena::new();
    let _sum = arena.append(
        naga::Expression::Binary {
            op: naga::BinaryOperator::Add,
            left: later,
            right: later,
        },
        naga::Span::UNDEFINED,
    );
    let _literal = arena.append(
        naga::Expression::Literal(naga::Literal::U32(3)),
        naga::Span::UNDEFINED,
    );
    assert_eq!(super::arena_height(&arena, &[]), 3);
    // And a value's tree, which the same fallback holds (the targeted review of the fixes of
    // the fourth deep review of the WGSL proof suite found it counted 0 there): a splat over
    // the second of two expressions is 2 + 1.
    let mut values = naga::Arena::new();
    let _splat = values.append(
        naga::Expression::Splat {
            size: naga::VectorSize::Bi,
            value: later,
        },
        naga::Span::UNDEFINED,
    );
    let _value = values.append(
        naga::Expression::Literal(naga::Literal::U32(3)),
        naga::Span::UNDEFINED,
    );
    assert_eq!(super::value_height(&values), 3);
}

#[test]
fn passes_on_what_validation_refuses() {
    // Each refusal whole, as validation gives it (finding C4b-41 of the fourth deep review of the
    // WGSL proof suite): equal to `validate_within`'s for the same source and bounds, the
    // documented promise, and its line as the user reads it, so that a wrapper re-wrapping,
    // truncating or re-staging it fails.
    let eight = Depth::at_most(8).expect("a depth");
    let narrow = Breadth::at_most(8).expect("a breadth");
    let products = |count: usize| returning(&chain(count));
    for (what, source, depth, breadth, line) in [
        (
            "a parse error",
            "fn f( {".to_owned(),
            Depth::DEFAULT,
            Breadth::DEFAULT,
            "1:7: parse error: expected identifier, found \"{\"",
        ),
        (
            "a rule broken: a loop with no way out",
            "fn f() { loop { } }".to_owned(),
            Depth::DEFAULT,
            Breadth::DEFAULT,
            "1:10: invalid: a loop with no way out (no break of its own, break if or return), \
             which WGSL refuses as obviously infinite",
        ),
        (
            "too deep for the depth given",
            products(9),
            eight,
            Breadth::DEFAULT,
            "1:64: too deep: an expression deeper than 8 levels, past which naga may exhaust its \
             stack",
        ),
        (
            "too broad for the breadth given",
            products(9),
            Depth::DEFAULT,
            narrow,
            "1:42: too broad: more tokens in one function's body or in the module outside every \
             function than 8, past which naga's parse slows with the square of them",
        ),
    ] {
        let measured = naga_height_within(&source, depth, breadth);
        assert_eq!(
            measured.clone().map(drop),
            crate::validate_within(&source, depth, breadth),
            "{what}: what validation returns"
        );
        assert_eq!(
            measured.map_err(|invalid| invalid.to_string()),
            Err(line.to_owned()),
            "{what}"
        );
    }
    assert_eq!(
        naga_height("fn f( {").map(drop),
        crate::validate("fn f( {"),
        "at the default bounds"
    );
    assert_eq!(
        naga_height_within(&products(8), eight, Breadth::DEFAULT)
            .map(NagaHeight::tallest_expression),
        Ok(9),
        "within it, measured"
    );
}

#[test]
fn reaches_the_longest_chain_a_depth_allows() {
    // Finding C4b-07 of the fourth deep review of the WGSL proof suite: the longest chain naga's
    // tree of a source within a depth holds is the depth's links, its quarter, then 127: the first
    // `if` in the function's body (a brace open), 125 `else` blocks nested in turn (naga nests 127
    // braces, the body's and the innermost's apart), and in the innermost a short-circuit `&&`,
    // which naga lowers to one `if` more.
    let chain = |blocks: usize, links: usize| {
        let mut inner = format!(
            "if p {{ }} {}else {{ let t = p && q; }}",
            "else if q { } ".repeat(links)
        );
        for _ in 0..blocks {
            inner = format!("if p {{ }} else {{ {inner} }}");
        }
        format!("fn f(p: bool, q: bool) {{ {inner} }}")
    };
    for (levels, links, longest) in [(1_u32, 0, 127_u32), (4, 1, 128), (8, 2, 129)] {
        let depth = Depth::at_most(levels).expect("a depth");
        assert_eq!(
            (
                naga_height_within(&chain(125, links), depth, Breadth::DEFAULT)
                    .map(NagaHeight::if_chain),
                crate::tests::if_chain_within(depth),
            ),
            (Ok(longest), longest),
            "at {levels} levels: reached, and the bound"
        );
    }
    // One `else` block more: refused by the scan at the brace that opens a 128th level.
    let past = chain(126, 1);
    let mut open = 0_u32;
    let brace = past
        .char_indices()
        .find(|&(_, character)| {
            match character {
                '{' => open += 1,
                '}' => open -= 1,
                _ => {}
            }
            open == 128
        })
        .map(|(at, _)| at)
        .expect("a brace opening a 128th level");
    assert_eq!(
        crate::depth::counted(&past, 4, Breadth::DEFAULT).map(|counted| counted.reached),
        Err(Deep {
            construct: Construct::Braces,
            limit: 127,
            at: brace,
        }),
        "one block more"
    );
}

#[test]
fn bounds_the_chains_by_the_links_of_the_depth_and_naga_s_braces() {
    // `if_chain_within`: a quarter of the depth, rounded down, as `else if`, and 127 (the
    // first `if`, 125 `else` blocks, a short-circuit), at every residue of four and at both
    // ends, typed as derived.
    for (levels, longest) in [
        (1_u32, 127_u32),
        (2, 127),
        (3, 127),
        (4, 128),
        (5, 128),
        (7, 128),
        (8, 129),
        (16, 131),
        (4_096, 1_151),
        (16_384, 4_223),
    ] {
        let depth = Depth::at_most(levels).expect("a depth");
        assert_eq!(
            crate::tests::if_chain_within(depth),
            longest,
            "at {levels} levels"
        );
    }
    // Why the braces count (finding D16-n4 of the fourth deep review of the WGSL proof suite, its
    // bound widened): naga's tree cannot tell `else { if … }` from `else if`, and the scan bounds
    // the first by its braces, not its links. A chain of 10 written so is accepted within a depth
    // of 16, whose quarter alone would allow 5 `if`.
    let sixteen = Depth::at_most(16).expect("a depth");
    let mut chain = String::from("x = 0u;");
    for link in 0..10_u32 {
        chain = format!("if x == {link}u {{ x = 1u; }} else {{ {chain} }}");
    }
    let source = format!("fn f(y: u32) -> u32 {{ var x = y; {chain} return x; }}");
    let measured = naga_height_within(&source, sixteen, Breadth::DEFAULT).map(NagaHeight::if_chain);
    assert_eq!(measured, Ok(10), "accepted, a chain of 10");
    assert_eq!(
        (
            crate::depth::links_within(16),
            10_u32 <= crate::tests::if_chain_within(sixteen)
        ),
        (4, true),
        "past a quarter of the depth, within the bound"
    );
}

#[test]
fn says_which_part_of_naga_s_tree_is_past_its_bound() {
    for (past, said) in [
        (
            Past::Values {
                height: 7,
                bound: 6,
            },
            "naga's tree of a value, 7 tall, past the 6 the source's counts allow",
        ),
        (
            Past::Globals {
                height: 9,
                bound: 8,
            },
            "naga's tree of the module's own expressions, 9 tall, past the 8 the source's counts \
             allow",
        ),
        (
            Past::Functions {
                height: 11,
                bound: 10,
            },
            "naga's tree of a function's expressions, 11 tall, past the 10 the source's counts \
             allow",
        ),
    ] {
        assert_eq!(past.to_string(), said);
    }
}

#[test]
fn gives_0_for_a_module_whose_functions_hold_no_expression() {
    for (source, why) in [
        ("", "no function"),
        ("const c = 1u;", "a constant alone"),
        ("fn f() {}", "a function with no expression"),
    ] {
        assert_eq!(height(source).tallest_expression(), 0, "{why}");
    }
}

#[test]
fn holds_a_matrix_built_by_elements_to_its_counts() {
    // The two sources with which the targeted review of the fixes of the fourth deep review of
    // the WGSL proof suite found that naga 30.0.2 builds a column level under a matrix built
    // from its elements, which the scan did not count, so that its tree passed the bound its
    // counts gave (4 past 3, and 7 past 6 nested in a determinant).
    // The fifth deep review of the WGSL proof suite found the same column level under a
    // name `alias` declares for a matrix type (its finding M1): naga resolves the name to the
    // matrix, the scan read it as any word, so that the tree passed the bound (4 past 3, 7 past
    // 5, 19 past 14 six deep, and 7 past 6 in the module's own arena). An alias may be used
    // before its declaration, and name another alias.
    let mut nested = "x".to_owned();
    for _ in 0..6_u32 {
        nested = format!("determinant(M({nested}, x, x, x))");
    }
    let six = format!("alias M = mat2x2f;\nfn f(x: f32) -> f32 {{ return {nested}; }}");
    for source in [
        "fn f() { var v = 1.0; let m = mat2x2(v, v, v, v); }",
        "fn f(x: f32) -> f32 { return determinant(mat2x2(determinant(mat2x2(x, x, x, x)), x, x, \
         x)); }",
        "alias M = mat2x2f;\nfn f() { var v = 1.0; let m = M(v, v, v, v); }",
        "alias M = mat2x2f;\nfn f(x: f32) -> f32 { return determinant(M(determinant(M(x, x, x, \
         x)), x, x, x)); }",
        "fn f(x: f32) -> f32 { return determinant(M(determinant(M(x, x, x, x)), x, x, x)); }\nalias \
         M = mat2x2f;",
        "alias N = M;\nalias M = mat2x2<f32>;\nfn f(x: f32) -> f32 { return \
         determinant(N(determinant(N(x, x, x, x)), x, x, x)); }",
        "alias M = mat2x2f;\noverride p: f32 = 1.0;\noverride o: f32 = \
         determinant(M(determinant(M(p, p, p, p)), p, p, p));\n",
        &six,
    ] {
        assert_eq!(
            super::naga_held_within(source, Depth::MOST, Breadth::DEFAULT).map(|(_, held)| held),
            Ok(Ok(())),
            "{source}"
        );
    }
}

#[test]
fn holds_the_module_s_own_expressions_to_the_values_they_see_through_to() {
    // The source with which the targeted review of the fixes of the fourth deep review of
    // the WGSL proof suite found that naga 30.0.2's constant evaluator sees through a constant
    // to its value's tree in the module's own arena (its `proc/constant_evaluator.rs`), so
    // that an initializer reading a constant of nested structs stood 5 tall against a bound
    // of 4, the deepest expression and one.
    let source = "struct A { a: u32 }\nstruct B { b: A }\nstruct C { c: B }\n\
                  const k1 = A(1u);\nconst k2 = B(k1);\nconst k3 = C(k2);\n\
                  var<private> g = array(k3);\n";
    assert_eq!(
        super::naga_held_within(source, Depth::MOST, Breadth::DEFAULT).map(|(_, held)| held),
        Ok(Ok(())),
        "{source}"
    );
}

#[test]
fn leaves_the_values_one_level_below_their_bound_at_the_least() {
    // No value is without its declaration, which the scan counts: the deepest value
    // `UNPAID` names, alone in its source with the `const` it needs, stands one level below
    // the values' bound, the least slack that bound leaves. Concrete: naga keeps an abstract
    // constant only as the copy a function reads (none alone), whose `fn` is one declaration
    // more.
    let measured = |matrix: &str| {
        let source = format!(
            "const m = {matrix}(vec4(vec3(vec2(1.0, 2.0), 3.0), 4.0), vec4(1.0), vec4(1.0), \
             vec4(1.0));\n"
        );
        let module = naga::front::wgsl::parse_str(&source).expect("a source naga lowers");
        let counted = crate::depth::counted(&source, Depth::MOST.levels(), Breadth::MOST)
            .expect("within the most depth");
        (
            super::of(&module).values(),
            counted.declared + super::UNPAID,
        )
    };
    assert_eq!(
        measured("mat4x4f"),
        (5, 6),
        "its value, and its one declaration's bound"
    );
    assert_eq!(
        measured("mat4x4"),
        (0, 6),
        "abstract and read by no function: no value"
    );
}
