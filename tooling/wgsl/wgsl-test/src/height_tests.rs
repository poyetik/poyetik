//! Tests of naga's height: known trees measured exactly, chains of `if` along `else`
//! branches told from other nestings, trees taller than any recursion would hold, and the
//! refusals of `validate` passed on.

use core::fmt::Write as _;

use super::{NagaHeight, naga_height, naga_height_within};
use crate::{Breadth, Depth, Stage};

/// The heights of `source`, which must be valid.
fn height(source: &str) -> (u32, u32) {
    let measured: NagaHeight = naga_height(source).expect("a valid source");
    (measured.expressions(), measured.branches())
}

/// A storage array the kernels index.
const STORAGE: &str = "@group(0) @binding(0) var<storage, read_write> o: array<u32>;\n";

#[test]
fn measures_each_expression_as_naga_lowers_it() {
    assert_eq!(height("fn f() -> u32 { return 1u; }").0, 1, "a literal");
    assert_eq!(
        height("fn f(x: u32) -> u32 { return x + x; }").0,
        2,
        "an addition"
    );
    assert_eq!(
        height("fn f(x: u32) -> u32 { return x + x + x; }").0,
        3,
        "a chain, left to right"
    );
    // Nested indices on a storage array: a load of an access each, 2n + 1 tall (finding M05
    // of the fourth catch-up deep review of the WGSL trains, its probe: 8 gave 17, 32 gave 65).
    for (count, tall) in [(1_usize, 3_u32), (8, 17), (32, 65)] {
        let nested = format!("{}0u{}", "o[".repeat(count), "]".repeat(count));
        assert_eq!(
            height(&format!("{STORAGE}fn f() -> u32 {{ return {nested}; }}")).0,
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
        .0,
        5,
        "an entry point's own expressions: a load of x, three additions, the store's value"
    );
}

#[test]
fn counts_the_chains_of_if_along_their_else_branches_alone() {
    let body = |statements: &str| format!("fn f(x: u32) {{ {statements} }}");
    assert_eq!(height(&body("var y = x;")).1, 0, "no if");
    assert_eq!(height(&body("if x == 0u { }")).1, 1, "an if alone");
    assert_eq!(
        height(&body(
            "if x == 0u { } else if x == 1u { } else if x == 2u { }"
        ))
        .1,
        3,
        "a chain of two else if"
    );
    assert_eq!(
        height(&body(
            "if x == 0u { } else { if x == 1u { } else { if x == 2u { } } }"
        ))
        .1,
        3,
        "the same chain written with braces, which naga's tree does not tell apart"
    );
    assert_eq!(
        height(&body("if x == 0u { if x == 1u { if x == 2u { } } }")).1,
        1,
        "nested in the branches taken, no chain"
    );
    assert_eq!(
        height(&body(
            "loop { if x == 0u { break; } else if x == 1u { break; } }"
        ))
        .1,
        2,
        "a chain inside a loop, which starts none"
    );
}

#[test]
fn counts_the_levels_naga_inserts_that_no_token_writes() {
    // Findings C4b-04 and C4b-77 of pass 4b of the fourth deep review of the WGSL trains'
    // catch-up: naga lowers `x op= e` to an operation over a load of `x`, and wraps the scalar
    // of a vector's `+ - / %` in a splat, levels no token of the source wrote, so that the
    // scan, counting such an operator one level and an assignment by one none, accepted at a
    // depth trees taller than it by more than the load of a variable (heights from the
    // review's probe). Counted two levels each, the least depth accepted rises with them, and
    // naga's tree stays within two of it, the room a load of a variable takes.
    let least = |source: &str| {
        (1..=16_u32).find(|&depth| crate::depth::scan(source, depth, Breadth::MOST).is_ok())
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
        let measured = height(&source).0;
        assert_eq!(measured, tall, "{what}: naga's tree");
        assert!(
            measured <= depth + 2,
            "{what}: {measured} within {depth} + 2"
        );
    }
}

#[test]
fn measures_trees_taller_than_a_recursion_would_hold() {
    // At the default depth's limit, as tall as naga builds them, measured on naga's own
    // thread, which the source's levels size, where the module is dropped too.
    let chain = format!(
        "fn f(x: u32) -> u32 {{ return x{}; }}",
        " * x".repeat(4_096)
    );
    assert_eq!(height(&chain).0, 4_097, "4,096 products");
    let links = " else if x == 1u { }".repeat(1_024);
    assert_eq!(
        height(&format!("fn f(x: u32) {{ if x == 0u {{ }}{links} }}")).1,
        1_025,
        "1,024 links"
    );
}

#[test]
fn reads_a_let_s_name_as_naga_s_writers_read_it() {
    // Finding L4-1 of the light review of the fourth catch-up review's fixes of the WGSL
    // trains: naga's `let` keeps its initializer's handle, and each later use reads that
    // handle again, so its arena alone makes a chain of n lets n + 1 tall; naga's writers
    // print a name a `let` gives where it is read, a leaf, which is the height they recurse
    // over and the one measured. A chain of lets each a product of the one before is 2 tall,
    // accepted at a depth of 1.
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
            naga_height_within(&chain(lets), one, Breadth::DEFAULT).map(NagaHeight::expressions),
            Ok(2),
            "a chain of {lets} lets"
        );
    }
    // A name read inside an expression is a leaf of it, and the expression it names keeps
    // its own height: three additions over a `let` of two.
    assert_eq!(
        height("fn f(x: u32) -> u32 { let a = x + x + x; return a + a + a + a; }").0,
        4,
        "a let's own height, and three additions over its name"
    );
}

/// A sampled texture and a sampler, for the image operands' tests.
const IMAGES: &str = "@group(0) @binding(0) var t: texture_2d<f32>;\n\
                      @group(0) @binding(1) var s: sampler;\n";

#[test]
fn measures_every_operand_an_image_expression_holds() {
    // Finding C4b-06 of pass 4b of the fourth deep review of the WGSL trains' catch-up: the
    // level of a sample and of a size query stood behind `..`, never measured. Each operand
    // here is three operations tall, so that the image expression over it is 4.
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
        assert_eq!(height(&format!("{IMAGES}{body}")).0, 4, "{what}");
    }
}

#[test]
fn measures_each_arm_as_naga_lowers_it() {
    // Finding C4b-09 of pass 4b of the fourth deep review of the WGSL trains' catch-up: one
    // row per arm of `operands` and `blocks` no other test reaches, each height derived by
    // hand from naga's lowering (an argument or a global 1, each operation one more than its
    // tallest operand), never read from the code.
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
        assert_eq!(height(&format!("{images}{body}")), expected, "{what}");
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
        assert_eq!(super::of(&module).expressions(), expected, "{what}");
    }
}

#[test]
fn measures_the_module_s_own_expressions() {
    // Finding C4b-11 of the same pass: an override's initializer stays in the module's own
    // arena, which was never measured. Five additions over an override: 6, whether a
    // function reads it or not.
    let overrides = "override a: u32 = 1u;\noverride b: u32 = a + a + a + a + a + a;\n";
    for main in [
        "@compute @workgroup_size(1) fn main() { }",
        "@compute @workgroup_size(1) fn main() { _ = b; }",
    ] {
        assert_eq!(height(&format!("{overrides}{main}")).0, 6, "{main}");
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
    assert_eq!(super::arena_height(&arena, |_| false), 3);
}

#[test]
fn passes_on_what_validation_refuses() {
    let refused = |source: &str| naga_height(source).map_err(|invalid| invalid.stage());
    assert_eq!(refused("fn f( {"), Err(Stage::Parse), "a parse error");
    assert_eq!(
        refused("fn f() { loop { } }"),
        Err(Stage::Validation),
        "a rule broken: a loop with no way out"
    );
    let eight = Depth::at_most(8).expect("a depth");
    assert_eq!(
        naga_height_within(
            &format!("fn f(x: u32) -> u32 {{ return x{}; }}", " * x".repeat(9)),
            eight,
            Breadth::DEFAULT
        )
        .map_err(|invalid| invalid.stage()),
        Err(Stage::Depth),
        "too deep for the depth given"
    );
    assert_eq!(
        naga_height_within(
            &format!("fn f(x: u32) -> u32 {{ return x{}; }}", " * x".repeat(8)),
            eight,
            Breadth::DEFAULT
        )
        .map(NagaHeight::expressions),
        Ok(9),
        "within it, measured"
    );
}

#[test]
fn bounds_the_chains_by_the_links_of_the_depth_and_naga_s_braces() {
    // `Depth::branches`, from the scan's own constants: a quarter of the depth as `else if`,
    // the first `if`, and one more a brace naga nests.
    for levels in [1_u32, 4, 16, 4_096, Depth::MOST.levels()] {
        let depth = Depth::at_most(levels).expect("a depth");
        assert_eq!(
            depth.branches(),
            levels / 4 + 1 + crate::depth::BRACES,
            "at {levels} levels"
        );
    }
    // Why the braces count (finding D16-n4 of the fourth catch-up deep review of the WGSL
    // trains, its bound widened): naga's tree cannot tell `else { if … }` from `else if`,
    // and the scan bounds the first by its braces, not its links. A chain of 10 written so is
    // accepted within a depth of 16, whose quarter alone would allow 5 `if`.
    let sixteen = Depth::at_most(16).expect("a depth");
    let mut chain = String::from("x = 0u;");
    for link in 0..10_u32 {
        chain = format!("if x == {link}u {{ x = 1u; }} else {{ {chain} }}");
    }
    let source = format!("fn f(y: u32) -> u32 {{ var x = y; {chain} return x; }}");
    let measured = naga_height_within(&source, sixteen, Breadth::DEFAULT).map(NagaHeight::branches);
    assert_eq!(measured, Ok(10), "accepted, a chain of 10");
    assert_eq!(
        (16_u32 / 4 + 1 < 10, 10_u32 <= sixteen.branches()),
        (true, true),
        "past a quarter of the depth, within the bound"
    );
}
