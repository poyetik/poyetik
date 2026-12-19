//! Tests of the depth scan: each construct counted at its limit and one past it, what is
//! flat or hidden never counted, and the place of the first excess.

use core::fmt::Write as _;

use super::{BLANKS, BRACES, Breadth, Construct, Counted, Deep, Depth, LINE_BREAKS, counted};
use crate::NagaHeight;
use crate::Stage;
use crate::height::Past;
use crate::tests::{LINUX_FIXED, MEASURED, STORAGE, returning};

/// The levels of stack `source` reaches within `depth` and `breadth` ([`counted`]), what most of
/// these tests read of the scan.
fn scan(source: &str, depth: u32, breadth: Breadth) -> Result<u32, Deep> {
    counted(source, depth, breadth).map(|counted| counted.reached)
}

/// The scan of `source` under a depth of 8: expressions 8, `else if` 2, declarations 8.
fn at8(source: &str) -> Result<(), Deep> {
    scan(source, 8, Breadth::MOST).map(drop)
}

/// The construct `source` passes its limit with under a depth of 8.
fn passed(source: &str) -> Construct {
    at8(source).expect_err("past its limit").construct
}

#[test]
fn counts_a_chain_of_binary_operators() {
    let chain = |operator: &str, operators: usize| {
        returning(&format!("x{}", format!(" {operator} x").repeat(operators)))
    };
    // One level each.
    for operator in [
        "*", "&", "|", "^", "<<", ">>", "&&", "||", "==", "!=", "<=", ">=", "<", ">",
    ] {
        assert_eq!(at8(&chain(operator, 8)), Ok(()), "8 {operator}");
        assert_eq!(
            passed(&chain(operator, 9)),
            Construct::Expression,
            "9 {operator}"
        );
    }
    // Two levels each, the operation and the splat naga inserts under it where it mixes a vector
    // and a scalar (finding C4b-77 of the fourth deep review of the WGSL proof suite): four within
    // a depth of 8, refused at the fifth.
    for operator in ["+", "-", "/", "%"] {
        assert_eq!(at8(&chain(operator, 4)), Ok(()), "4 {operator}");
        let past = chain(operator, 5);
        let fifth = past
            .match_indices(&format!(" {operator} "))
            .nth(4)
            .expect("five")
            .0
            .saturating_add(1);
        assert_eq!(
            at8(&past),
            Err(Deep {
                construct: Construct::Expression,
                limit: 8,
                at: fifth
            }),
            "5 {operator}, refused at the fifth"
        );
    }
}

#[test]
fn counts_prefixes_and_postfixes() {
    for chain in [
        "~~~~~~~~~x".to_owned(),
        format!("{}x", "-".repeat(9)),
        "!!!!!!!!!x".to_owned(),
        "*&*&*&*&*x".to_owned(),
    ] {
        assert_eq!(passed(&returning(&chain)), Construct::Expression, "{chain}");
    }
    assert_eq!(
        at8(&returning(&format!("v{}", ".xyzw".repeat(8)))),
        Ok(()),
        "8 swizzles"
    );
    assert_eq!(
        passed(&returning(&format!("v{}", ".xyzw".repeat(9)))),
        Construct::Expression,
        "9 swizzles"
    );
    assert_eq!(
        passed(&returning(&format!("a{}", "[0]".repeat(9)))),
        Construct::Expression,
        "9 indexes"
    );
    assert_eq!(
        passed(&returning(&format!("s{}", ".a".repeat(9)))),
        Construct::Expression,
        "9 members"
    );
}

#[test]
fn adds_the_depth_inside_brackets_to_the_depth_around_them() {
    // A bracket counts one level (naga's call, or the parentheses it holds).
    let inner = format!("({})", "x * ".repeat(4) + "x");
    assert_eq!(
        at8(&returning(&format!("{inner} * {inner} * {inner} * x"))),
        Ok(()),
        "3 around 4, and its parentheses"
    );
    assert_eq!(
        passed(&returning(&format!(
            "{inner} * {inner} * {inner} * {inner} * x"
        ))),
        Construct::Expression,
        "4 around 4, and its parentheses"
    );
    assert_eq!(
        passed(&returning(&format!("f(1, {})", "x * ".repeat(9) + "x"))),
        Construct::Expression,
        "in an argument"
    );
}

#[test]
fn keeps_the_deepest_bracket_of_an_expression() {
    let deep = format!("({})", "x * ".repeat(5) + "x");
    assert_eq!(
        passed(&returning(&format!("{deep} * (x) * x * x * x"))),
        Construct::Expression,
        "5 inside, 4 around, a shallow bracket after the deep one"
    );
}

#[test]
fn counts_a_flat_list_as_one_level() {
    let table = format!("array({})", vec!["1u * 1u"; 10_000].join(", "));
    assert_eq!(
        at8(&returning(&table)),
        Ok(()),
        "10,000 elements of depth 1"
    );
    let statements = "x = x * 1u;\n".repeat(10_000);
    assert_eq!(
        at8(&format!("fn f() {{ var x = 0u;\n{statements}}}")),
        Ok(()),
        "10,000 statements"
    );
}

#[test]
fn never_counts_comments_numbers_or_arrows() {
    let hidden = format!(
        "// {}\n/* {} /* {} */ {} */",
        " + x".repeat(20),
        " + x".repeat(20),
        " - x".repeat(20),
        " * x".repeat(20)
    );
    assert_eq!(
        at8(&format!("{hidden}\n{}", returning("x"))),
        Ok(()),
        "comments"
    );
    let numbers = returning(
        &[
            "1e-5f", "2.5E+3", "0x1p-3f", "0x1.8P+4", "1e-5", "3E-2h", "0X2p+1", "0x1P-1",
        ]
        .join(" * "),
    );
    assert_eq!(at8(&numbers), Ok(()), "signs inside numbers: 7 levels");
    assert_eq!(
        at8(&format!("x{}", " -> x".repeat(20))),
        Ok(()),
        "20 arrows"
    );
}

#[test]
fn counts_a_chain_of_else_if_along_its_nesting() {
    let chain = |links: usize| {
        format!(
            "fn f(x: u32) {{ if x == 0u {{ }}{} }}",
            " else if x == 1u { }".repeat(links)
        )
    };
    assert_eq!(at8(&chain(2)), Ok(()), "2 links");
    assert_eq!(passed(&chain(3)), Construct::ElseIf, "3 links");
    let apart = format!(
        "fn f(x: u32) {{ {} }}",
        "if x == 0u { } else if x == 1u { } else if x == 2u { }\n".repeat(50)
    );
    assert_eq!(at8(&apart), Ok(()), "50 chains of 2, one after another");
    let nested = "fn f(x: u32) { if x == 0u { } else if x == 1u { if x == 2u { } else if x == 3u { } else if x == 4u { } } }";
    assert_eq!(passed(nested), Construct::ElseIf, "2 links inside 1");
}

#[test]
fn counts_declarations_and_type_constructors() {
    let functions = |count: usize| {
        (0..count)
            .map(|index| format!("fn f{index}() {{ }}\n"))
            .collect::<Vec<_>>()
            .concat()
    };
    assert_eq!(at8(&functions(8)), Ok(()), "8 functions");
    assert_eq!(
        passed(&functions(9)),
        Construct::Declarations,
        "9 functions"
    );
    for declaration in [
        "const c = 1u;",
        "override o: u32;",
        "alias A = u32;",
        "struct S { a: u32 }",
        "var<private> v: u32;",
    ] {
        assert_eq!(
            passed(&format!("{declaration}\n").repeat(9)),
            Construct::Declarations,
            "{declaration}"
        );
    }
    let inferred = format!(
        "fn f() {{ let a0 = array(1u); {} }}",
        (1..9_u32)
            .map(|level| format!("let a{level} = array(a{});", level - 1))
            .collect::<Vec<_>>()
            .concat()
    );
    assert_eq!(
        passed(&inferred),
        Construct::Declarations,
        "types nested by inference"
    );
}

#[test]
fn says_where_the_first_limit_is_passed() {
    let source = format!(
        "fn f(x: u32) -> u32 {{\n    return x{};\n}}",
        " * x".repeat(9)
    );
    let deep = at8(&source).expect_err("too deep");
    let ninth = source.match_indices('*').nth(8).expect("nine").0;
    assert_eq!(
        deep,
        Deep {
            construct: Construct::Expression,
            limit: 8,
            at: ninth
        },
        "at the ninth operator"
    );
    assert_eq!(
        scan(&source, 9, Breadth::MOST),
        Ok(12),
        "within a larger depth: nine operators, a brace of two levels and a function, twelve \
         levels added"
    );
}

#[test]
fn states_the_floor_s_margins_over_each_call_as_the_records_and_the_constant_give_them() {
    // Finding M26 of the fourth deep review of the WGSL proof suite: each ratio of `FLOOR` is over
    // the call its record measured, rounded down to tenths: naga's parse and validation on CI's
    // `x86_64` Linux (`LINUX_FIXED`), and `Kernel::new` at depth 0 on an Apple M2 Pro (`MEASURED`'s
    // "depth 0"); `Kernel::new` on Linux is not measured.
    let floor = u64::try_from(super::FLOOR.bytes()).expect("a size");
    let [.., (_, kernel)] = MEASURED;
    let tenths = |over: u64| floor * 10 / over;
    assert_eq!(
        tenths(LINUX_FIXED),
        153,
        "15.3 times naga's parse and validation on Linux"
    );
    assert_eq!(tenths(kernel), 177, "17.7 times Kernel::new on the Mac");
    let doc = include_str!("depth.rs");
    for stated in [
        "and 15.3 times, rounded down to tenths, the\n/// most an ordinary source's parse and validation",
        "17.7 times, rounded down to tenths, the most\n/// `Kernel::new` took at depth 0",
    ] {
        assert!(doc.contains(stated), "the doc states {stated:?}");
    }
}

#[test]
fn reserves_64_kib_of_stack_a_level() {
    // Exact at each end of the domain and at the floor (finding A5-11 of the second deep
    // review of WGSL block 1): a depth is at most 16,384 levels, so no size saturates.
    for (levels, bytes, what) in [
        (1, 65_536, "a level"),
        (
            4_096,
            256_usize << 20_u32,
            "the default depth's levels: 256 MiB",
        ),
        (16_384, 1_usize << 30_u32, "the deepest's levels: 1 GiB"),
    ] {
        assert_eq!(super::Stack(levels).bytes(), bytes, "{what}");
    }
    assert_eq!(super::FLOOR.0, 32, "2 MiB of 64 KiB levels");
    assert_eq!(super::FLOOR.bytes(), 2_usize << 20_u32, "the floor: 2 MiB");
    // A stack's levels have no bound but u32's: its most, 256 TiB, still exact on a 64-bit
    // host.
    assert_eq!(
        super::Stack::of(u32::MAX).bytes(),
        usize::try_from(u64::from(u32::MAX) << 16_u32).unwrap_or(usize::MAX),
        "the most levels"
    );
}

#[test]
fn gives_a_stack_the_levels_reached_at_least_the_floor() {
    for (levels, given) in [(0, 32), (1, 32), (32, 32), (33, 33), (49_406, 49_406)] {
        assert_eq!(super::Stack::of(levels).0, given, "{levels} levels");
    }
}

#[test]
fn states_the_floor_as_2_mib_where_the_docs_name_it() {
    // Finding M27 of the fourth deep review of the WGSL proof suite: the public docs cannot link
    // the crate-private `FLOOR`, so they state its size, which this holds to it.
    assert_eq!(super::FLOOR.bytes(), 2 << 20_u32, "2 MiB");
    for (file, text) in [
        ("depth.rs", include_str!("depth.rs")),
        ("lib.rs", include_str!("lib.rs")),
        ("run.rs", include_str!("run.rs")),
        ("validation.rs", include_str!("validation.rs")),
    ] {
        assert!(text.contains("at least 2 MiB"), "{file} states the floor");
    }
}

#[test]
fn says_a_stack_the_system_will_not_reserve_as_a_refused_thread() {
    // The system's own refusal, not the tests' seam: 256 TiB, more than any address space
    // a test machine gives, is refused as a thread, never an abort, and the work never runs.
    let mut ran = false;
    let refused = super::on_deep_stack(
        super::Stack::of(u32::MAX),
        &mut || ran = true,
        super::spawned,
    );
    assert!(refused.is_err(), "refused: {refused:?}");
    assert!(!ran, "the work never ran");
}

#[test]
fn reaches_the_levels_of_its_constructs_added() {
    // The levels naga's thread is sized from (finding A2-1 of the second deep review of
    // WGSL block 1, summed by #46 step 35): an expression's levels, four a link of `else
    // if`, as their limits count them, the braces and the declarations, added.
    let operators = |count: usize| format!("const a = 1{};", " * 1".repeat(count));
    for count in [1, 5, 9] {
        assert_eq!(
            scan(&operators(count), 9, Breadth::MOST),
            Ok(u32::try_from(count + 1).expect("a count")),
            "{count} operators and their constant"
        );
    }
    let links = |count: usize| {
        format!(
            "fn f() {{ if true {{}}{} }}",
            " else if true {}".repeat(count)
        )
    };
    for count in [1, 2] {
        assert_eq!(
            scan(&links(count), 8, Breadth::MOST),
            Ok(u32::try_from(4 * count + 6).expect("a count")),
            "{count} links of else if, four levels each, the level of `f()`'s parenthesis, two braces of two levels each and a \
             function"
        );
    }
    assert_eq!(
        scan(&format!("{} {}", operators(3), links(2)), 8, Breadth::MOST),
        Ok(17),
        "a mix reaches the sum of its constructs: three operators, two links, two braces of two \
         levels each, two declarations"
    );
}

#[test]
fn runs_its_work_on_a_thread_of_its_own_and_passes_on_a_panic() {
    // The stack's size is `Stack::bytes`', asserted by the tests above: no thread of the
    // standard library says its own.
    let mut ran_on = None;
    let started = super::on_deep_stack(
        super::FLOOR,
        &mut || {
            ran_on = std::thread::current().name().map(str::to_owned);
        },
        super::spawned,
    );
    assert_eq!(started, Ok(()), "started");
    assert_eq!(
        ran_on.as_deref(),
        Some("wgsl-test naga"),
        "on its own thread"
    );
    let panicked = std::panic::catch_unwind(|| {
        drop(super::on_deep_stack(
            super::FLOOR,
            &mut || panic!("naga panicked"),
            super::spawned,
        ));
    });
    assert_eq!(
        panicked.map_err(|payload| payload.downcast_ref::<&str>().copied()),
        Err(Some("naga panicked")),
        "the panic goes on to the caller, its own"
    );
}

#[test]
fn a_depth_is_from_one_level_to_the_most() {
    assert_eq!(Depth::at_most(0), None, "no level");
    assert_eq!(Depth::at_most(1).map(Depth::levels), Some(1), "one");
    assert_eq!(Depth::at_most(16_384), Some(Depth::MOST), "the most");
    assert_eq!(Depth::at_most(16_385), None, "past the most");
    assert_eq!(Depth::at_most(u32::MAX), None, "far past it");
    assert_eq!(Depth::DEFAULT.levels(), 4_096, "by default");
    assert_eq!(Depth::default(), Depth::DEFAULT, "the default");
}

/// The mixes whose stack was measured (2026-11-30, the same build and machine as
/// [`MEASURED`](crate::tests::MEASURED); the WGSL tools workspace's README, "Stack a level, by
/// construct", cites this table): their braces, operators and links of `else if`, nested in one
/// source, and the stack `Kernel::new` read them on, in bytes.
const MIXES: [(u64, u64, u64, u64); 2] = [(125, 127, 31, 6_430_000), (32, 32, 8, 1_750_000)];

#[test]
fn derives_each_weight_and_the_floor_from_the_measured_table() {
    // Finding S3 of the review of the WGSL proof suite's stack sizing (#46 step 35): a construct
    // counts as many levels as keep it within half of each, ⌈2·bytes / 64 KiB⌉, a link's per one of
    // its four levels; the floor is at least twice the most fixed cost measured, on the Mac and on
    // Linux.
    let level = u64::try_from(super::STACK_PER_LEVEL).expect("a size");
    let weight = |bytes: u64, levels: u64| (2 * bytes).div_ceil(level * levels);
    let [
        (_, expression),
        (_, link),
        (_, brace),
        (_, declaration),
        (_, fixed),
    ] = MEASURED;
    assert_eq!(
        [
            weight(expression, 1),
            weight(link, 4),
            weight(brace, 1),
            weight(declaration, 1),
        ],
        [
            super::WEIGHT_EXPRESSION,
            super::WEIGHT_LINK_LEVEL,
            super::WEIGHT_BRACE,
            super::WEIGHT_DECLARATION,
        ]
        .map(u64::from),
        "each weight, from its measured bytes"
    );
    // Finding B5 of the deep review of the WGSL proof suite's tier and stack sizing (#46 steps 35
    // and 46) and finding M25 of the fourth deep review of the WGSL proof suite: every margin the
    // docs state, from `MIXES`, each the stack given over the stack read, in tenths rounded down:
    // given the sum of the constructs' levels, a brace at one level and at the code's
    // `WEIGHT_BRACE`, and given the levels of the largest construct alone, both ways.
    let margin = |levels: u64, read: u64| levels * level * 10 / read;
    let margins = MIXES.map(|(braces, operators, links, read)| {
        let chain = links * u64::from(super::LEVELS_A_LINK);
        let weighed = braces * u64::from(super::WEIGHT_BRACE);
        [
            margin(braces + operators + chain, read),
            margin(weighed + operators + chain, read),
            margin(operators.max(braces).max(chain), read),
            margin(operators.max(weighed).max(chain), read),
        ]
    });
    assert_eq!(margins, [[38, 51, 12, 25], [35, 47, 11, 23]], "the margins");
    let doc_text = include_str!("depth.rs");
    for stated in [
        "(margins of 3.8 and 3.5 with a brace counting one level, 5.1 and 4.7 under",
        "would leave 1.2 and\n/// 1.1 with a brace counting one level, 2.5 and 2.3 under [`WEIGHT_BRACE`], each rounded\n/// down to tenths.",
    ] {
        assert!(doc_text.contains(stated), "the doc states {stated:?}");
    }
    let floor = u64::try_from(super::FLOOR.bytes()).expect("a size");
    assert!(floor >= 2 * fixed, "twice the Mac's fixed cost");
    assert!(floor >= 2 * LINUX_FIXED, "twice Linux's");
    let doc = include_str!("depth.rs");
    for (construct, bytes) in MEASURED {
        let digits = bytes.to_string();
        let (thousands, units) = digits.split_at(digits.len() - 3);
        let stated = format!("{thousands},{units}");
        assert!(
            doc.contains(&stated),
            "the doc states {construct}'s {stated}"
        );
    }
}

#[test]
fn gives_no_accepted_source_more_than_its_depth_s_ceiling() {
    // Finding B3 of the deep review of the WGSL proof suite's tier and stack sizing (#46 steps 35
    // and 46): `Depth::stack` promises the most a source within the depth is given. Sources mixing
    // declarations, braces, a chain of `else if` and an expression, each at random up to the depth,
    // are scanned at it, and every one accepted reaches at most `Stack::ceiling`; the control
    // counts those accepted, those reaching above twice the depth, the regime of mixes, and those
    // holding more than 40 braces, up to the `BRACES` the ceiling reserves (the light review of the
    // fixes of the fourth deep review of the WGSL proof suite).
    let mut choices = Choices(0x5eed_ce11_ab0e_d2d2);
    let (mut accepted, mut mixed, mut past_forty) = (0_u32, 0_u32, 0_u32);
    let most_braces = usize::try_from(BRACES).expect("a count");
    for _ in 0..400_u32 {
        let depth = 4 + choices.below(160);
        let functions = choices.below(depth);
        let braces = choices.below(depth.min(most_braces) + 1);
        let links = choices.below(depth / 4 + 1);
        let operators = choices.below(depth);
        let mut source = String::new();
        for index in 0..functions {
            writeln!(source, "fn g{index}() -> u32 {{ return 1u; }}").expect("written");
        }
        source.push_str("fn f(x: u32) -> u32 { var y = x; ");
        source.push_str(&"{ ".repeat(braces));
        source.push_str("if y == 0u { y = 1u; }");
        for link in 0..links {
            write!(source, " else if y == {link}u {{ y = 2u; }}").expect("written");
        }
        write!(source, " y = y{};", " * y".repeat(operators)).expect("written");
        source.push_str(&" }".repeat(braces));
        source.push_str(" return y; }\n");
        let depth = u32::try_from(depth).expect("a depth");
        if let Ok(levels) = scan(&source, depth, Breadth::MOST) {
            accepted += 1;
            if levels > 2 * depth {
                mixed += 1;
            }
            past_forty += u32::from(braces > 40);
            assert!(
                levels <= super::Stack::ceiling(depth).0,
                "{levels} levels at depth {depth}, above its ceiling: {source:?}"
            );
        }
    }
    assert!(accepted >= 100, "{accepted} sources accepted, of 400");
    assert!(mixed >= 20, "{mixed} reached above twice their depth");
    assert!(
        past_forty >= 100,
        "{past_forty} accepted with more than 40 braces"
    );
}

#[test]
fn gives_a_depth_the_stack_of_every_limit_at_once() {
    // Findings S1 and S2 of the review of the WGSL proof suite's stack sizing (#46 step 35): the
    // ceiling computed here from the limits and the weights, apart from `Stack::ceiling`, and the
    // figures the docs state. An expression and declarations at the depth, a chain of a quarter of
    // it at four levels a link, and naga's 127 braces at two levels each.
    let ceiling = |depth: u32| {
        depth * super::WEIGHT_EXPRESSION
            + depth / 4 * 4 * super::WEIGHT_LINK_LEVEL
            + 127 * super::WEIGHT_BRACE
            + depth * super::WEIGHT_DECLARATION
    };
    for (depth, levels) in [(1, 256), (5, 268), (4_096, 12_542), (16_384, 49_406)] {
        assert_eq!(ceiling(depth), levels, "the ceiling of {depth} by hand");
        assert_eq!(
            super::Stack::ceiling(depth).0,
            levels,
            "the ceiling of {depth}"
        );
    }
    assert_eq!(
        super::Stack::ceiling(0).0,
        254,
        "braces alone, above the floor"
    );
    assert_eq!(Depth::DEFAULT.stack(), 821_952_512, "about 784 MiB");
    assert_eq!(Depth::MOST.stack(), 3_237_871_616, "about 3 GiB");
    assert_eq!(
        Depth::at_most(1).expect("a depth").stack(),
        16_777_216,
        "16 MiB at a depth of 1"
    );
    // The docs' figures, rounded as they say: 784 MiB and 3 GiB.
    assert_eq!(821_952_512_usize >> 20_u32, 783, "783.9 MiB, about 784");
    assert_eq!(3_237_871_616_usize >> 30_u32, 3, "about 3 GiB");
    let doc = include_str!("depth.rs");
    assert!(
        doc.contains("about 784 MiB at [`Depth::DEFAULT`] and 3 GiB at\n/// [`Depth::MOST`]"),
        "the doc states both"
    );
}

/// A source at every limit of `depth` at once, with `more` of each construct past it: `depth`
/// declarations (`f` and constants), an expression of `depth` levels (one an operator), a
/// chain of a quarter of `depth` links of `else if`, and naga's 127 braces open at once
/// (`f`'s body, 125 blocks and the chain's own block).
fn at_every_limit(depth: usize, more: [usize; 4]) -> String {
    let [expression, declarations, links, braces] = more;
    let mut source = String::new();
    for index in 1..depth.saturating_add(declarations) {
        writeln!(source, "const c{index} = 1u;").expect("written");
    }
    source.push_str("fn f() { ");
    source.push_str(&"{ ".repeat(braces.saturating_add(125)));
    let operators = " * 1u".repeat(depth.saturating_add(expression));
    write!(source, "let y = 1u{operators};").expect("written");
    source.push_str(" if true {}");
    source.push_str(&" else if true {}".repeat((depth / 4).saturating_add(links)));
    source.push_str(&" }".repeat(braces.saturating_add(125)));
    source.push_str(" }\n");
    source
}

#[test]
fn reaches_its_ceiling_with_every_limit_at_once_and_no_more() {
    // Finding M24 of the fourth deep review of the WGSL proof suite: `Stack::ceiling` and the
    // levels a scan reaches are one weighing, so a source at every limit at once reaches the
    // ceiling exactly (the levels by hand: `gives_a_depth_the_stack_of_every_limit_at_once`), and
    // one more of any construct is refused as that construct; a weight added to the levels reached
    // alone fails here, and so does the failing version of the sizing (finding C9 of the deep
    // review of the WGSL proof suite's tier and stack sizing (#46 steps 35 and 46)), by its largest
    // construct alone, which gives 254, 254 and 4,096 levels at these depths; that the stack of the
    // largest construct alone still holds the measured mixes is their margins' test,
    // `derives_each_weight_and_the_floor_from_the_measured_table`.
    for (depth, ceiling) in [(1_usize, 256_u32), (5, 268), (4_096, 12_542)] {
        let at = u32::try_from(depth).expect("a depth");
        assert_eq!(
            scan(&at_every_limit(depth, [0; 4]), at, Breadth::MOST),
            Ok(ceiling),
            "every limit at once at depth {depth}"
        );
        assert_eq!(
            super::Stack::ceiling(at).0,
            ceiling,
            "the ceiling of {depth}"
        );
        for (more, construct) in [
            ([1, 0, 0, 0], Construct::Expression),
            ([0, 1, 0, 0], Construct::Declarations),
            ([0, 0, 1, 0], Construct::ElseIf),
            ([0, 0, 0, 1], Construct::Braces),
        ] {
            assert_eq!(
                scan(&at_every_limit(depth, more), at, Breadth::MOST)
                    .map_err(|deep| deep.construct),
                Err(construct),
                "one more past every limit at depth {depth}"
            );
        }
    }
}

/// A deterministic source of choices for the law below: xorshift64, seeded, so that a
/// failing case is the same on every run and every machine.
struct Choices(u64);

impl Choices {
    /// The next of `count` choices, from 0.
    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13_u32;
        self.0 ^= self.0 >> 7_u32;
        self.0 ^= self.0 << 17_u32;
        let count = u64::try_from(count).expect("a count");
        usize::try_from(self.0.checked_rem(count).expect("a count above 0")).expect("an index")
    }

    /// One of `items`.
    fn of<'item>(&mut self, items: &[&'item str]) -> &'item str {
        items[self.below(items.len())]
    }
}

/// What may stand between two tokens of WGSL, each as the WGSL specification defines it:
/// its 11 blank characters (`Pattern_White_Space`), a line comment ended by each of its 7 line
/// breaks, and block comments, nested ones included.
const TRIVIA: [&str; 22] = [
    " ",
    "\t",
    "\n",
    "\u{b}",
    "\u{c}",
    "\r",
    "\u{85}",
    "\u{200e}",
    "\u{200f}",
    "\u{2028}",
    "\u{2029}",
    "// c\n",
    "// c\r",
    "// c\u{b}",
    "// c\u{c}",
    "// c\u{85}",
    "// c\u{2028}",
    "// c\u{2029}",
    "/* c */",
    "/* a /* b */ c */",
    "/*/ c */",
    "/**/",
];

/// The families of the law's cases, each a way the scan has read WGSL otherwise than naga
/// (findings C6 and K1 of the deep reviews of WGSL block 1 (#46)), counted so that the law
/// cannot pass by never reaching one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Family {
    /// A deep argument before a comma.
    ArgumentBeforeComma,
    /// A comma of a template list inside a chain.
    TemplateComma,
    /// A member chain on a literal.
    LiteralMember,
    /// A line comment ended by a break other than `\n`.
    LineBreak,
    /// A nested block comment.
    NestedComment,
    /// A blank other than ASCII between `else` and `if`.
    ElseBlank,
    /// A template list on a name naga reads as a word, though no character of it but the first need
    /// be alphanumeric (finding M04 of the fourth deep review of the WGSL proof suite).
    NonAsciiWord,
}

/// The names the law puts a template list on: one naga resolves, then words naga's lexer
/// reads as identifiers (`XID_Start` or `_`, then `XID_Continue`) though a test of
/// `char::is_alphanumeric` would not: `℘` (U+2118, an `Other_ID_Start`), a letter and a
/// combining accent (U+0301), a name joined by `‿` (U+203F, connector punctuation), and a
/// Greek letter, alphanumeric, the control among them.
const TEMPLATE_NAMES: [&str; 5] = ["array", "\u{2118}", "e\u{301}", "a\u{203f}b", "\u{3bb}"];

/// An expression the law renders, which knows the height naga's tree of it has: a leaf is 1,
/// and each operation one more than its tallest operand; parentheses make none.
///
/// The height is tied to naga's own tree only where naga lowers the source: on the typed
/// twin of the generator ([`typed`]), whose operations are those of [`expression`] on `u32`
/// values and vectors of them (`ties_the_model_to_naga_s_tree_where_naga_lowers_it`). The
/// families [`expression`] alone draws, members on scalars, operands of mixed types and
/// template lists on words that name no type, are invalid by design, so naga builds no tree
/// of them: for those, this model is the only reference.
#[derive(Debug, Clone)]
enum Expr {
    /// A parameter or a literal.
    Leaf(&'static str),
    /// Operands joined by one operator, left to right.
    Chain(&'static str, Vec<Self>),
    /// A prefix.
    Prefix(&'static str, Box<Self>),
    /// A member of a vector, or a swizzle.
    Member(Box<Self>),
    /// An index.
    Index(Box<Self>),
    /// A built-in call.
    Call(&'static str, Vec<Self>),
    /// A template list on a name, then a call: `<name><u32, 1>(...)`.
    Template(&'static str, Box<Self>),
    /// Parentheses.
    Paren(Box<Self>),
}

impl Expr {
    /// naga's height of it.
    fn height(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Chain(_, operands) => operands.iter().fold(0, |left, operand| {
                if left == 0 {
                    operand.height()
                } else {
                    left.max(operand.height()).saturating_add(1)
                }
            }),
            Self::Prefix(_, inner)
            | Self::Member(inner)
            | Self::Index(inner)
            | Self::Template(_, inner) => inner.height().saturating_add(1),
            Self::Call(_, arguments) => arguments
                .iter()
                .map(Self::height)
                .max()
                .unwrap_or(0)
                .saturating_add(1),
            Self::Paren(inner) => inner.height(),
        }
    }

    /// Whether it needs parentheses as an operand.
    const fn compound(&self) -> bool {
        matches!(self, Self::Chain(..) | Self::Prefix(..))
    }

    /// Its tokens.
    fn tokens(&self, out: &mut Vec<String>) {
        let operand = |inner: &Self, into: &mut Vec<String>| {
            if inner.compound() {
                into.push("(".to_owned());
                inner.tokens(into);
                into.push(")".to_owned());
            } else {
                inner.tokens(into);
            }
        };
        match self {
            Self::Leaf(leaf) => out.push((*leaf).to_owned()),
            Self::Chain(operator, operands) => {
                for (index, inner) in operands.iter().enumerate() {
                    if index > 0 {
                        out.push((*operator).to_owned());
                    }
                    operand(inner, out);
                }
            }
            Self::Prefix(prefix, inner) => {
                out.push((*prefix).to_owned());
                operand(inner, out);
            }
            Self::Member(inner) => {
                operand(inner, out);
                out.push(".".to_owned());
                out.push("x".to_owned());
            }
            Self::Index(inner) => {
                operand(inner, out);
                out.push("[".to_owned());
                out.push("0".to_owned());
                out.push("]".to_owned());
            }
            Self::Call(name, arguments) => {
                out.push((*name).to_owned());
                out.push("(".to_owned());
                for (index, inner) in arguments.iter().enumerate() {
                    if index > 0 {
                        out.push(",".to_owned());
                    }
                    inner.tokens(out);
                }
                out.push(")".to_owned());
            }
            Self::Template(name, inner) => {
                for token in [*name, "<", "u32", ",", "1", ">", "("] {
                    out.push(token.to_owned());
                }
                inner.tokens(out);
                out.push(")".to_owned());
            }
            Self::Paren(inner) => {
                out.push("(".to_owned());
                inner.tokens(out);
                out.push(")".to_owned());
            }
        }
    }
}

/// An expression at most `budget` levels tall, drawn from `choices`, of the operations
/// naga lowers on `u32` values: the parameters `x` and `y` as leaves, never a literal,
/// which naga would fold with its neighbors into a constant; `~` the one prefix; an index
/// and a member on a vector, `vec2(a, b)`; no template list. The twin of [`expression`].
fn typed(choices: &mut Choices, budget: usize) -> Expr {
    if budget <= 1 {
        return Expr::Leaf(choices.of(&["x", "y"]));
    }
    let below = budget.saturating_sub(1);
    let vector =
        |drawn: &mut Choices| Expr::Call("vec2", typed_operands(drawn, 2, below.saturating_sub(1)));
    match choices.below(7) {
        0 => {
            let count = choices.below(4).saturating_add(2);
            Expr::Chain(
                choices.of(&["+", "*", "&", "|", "^"]),
                (0..count)
                    .map(|_| {
                        let shorter = choices.below(budget).min(below);
                        typed(choices, budget.saturating_sub(shorter))
                    })
                    .collect(),
            )
        }
        1 => Expr::Prefix("~", Box::new(typed(choices, below))),
        2 => Expr::Member(Box::new(vector(choices))),
        3 => Expr::Index(Box::new(vector(choices))),
        4 => {
            let (name, count) = [("max", 2), ("min", 2), ("abs", 1)][choices.below(3)];
            Expr::Call(name, typed_operands(choices, count, below))
        }
        5 => Expr::Paren(Box::new(typed(choices, budget))),
        _ => Expr::Chain("+", typed_operands(choices, 2, below)),
    }
}

/// `count` operands of [`typed`]: one as tall as `budget` allows, the others leaves, so that
/// the tree grows by about one operand a level, as [`expression`]'s does, and not twice.
fn typed_operands(choices: &mut Choices, count: usize, budget: usize) -> Vec<Expr> {
    let tall = choices.below(count);
    (0..count)
        .map(|index| {
            if index == tall {
                typed(choices, budget)
            } else {
                Expr::Leaf(choices.of(&["x", "y"]))
            }
        })
        .collect()
}

/// How many operations of each kind `expression` holds, in the order Chain, Prefix, Call,
/// Paren, Index, Member.
fn operations(expression: &Expr, counts: &mut [usize; 6]) {
    let (slot, inner): (usize, Vec<&Expr>) = match expression {
        Expr::Leaf(_) => return,
        Expr::Chain(_, operands) => (0, operands.iter().collect()),
        Expr::Prefix(_, inner) => (1, vec![&**inner]),
        Expr::Call(_, arguments) => (2, arguments.iter().collect()),
        Expr::Paren(inner) => (3, vec![&**inner]),
        Expr::Index(inner) => (4, vec![&**inner]),
        Expr::Member(inner) | Expr::Template(_, inner) => (5, vec![&**inner]),
    };
    if let Some(count) = counts.get_mut(slot) {
        *count = count.saturating_add(1);
    }
    for each in inner {
        operations(each, counts);
    }
}

/// An expression at most `budget` levels tall, drawn from `choices`.
fn expression(choices: &mut Choices, budget: usize) -> Expr {
    if budget <= 1 {
        return Expr::Leaf(choices.of(&["x", "1u", "0x1u", "2u", "y"]));
    }
    let below = budget.saturating_sub(1);
    match choices.below(8) {
        0 => {
            let operands = choices.below(4).saturating_add(2);
            Expr::Chain(
                choices.of(&["+", "*", "&", "|", "^"]),
                (0..operands)
                    .map(|_| {
                        let shorter = choices.below(budget).min(below);
                        expression(choices, budget.saturating_sub(shorter))
                    })
                    .collect(),
            )
        }
        1 => Expr::Prefix(
            choices.of(&["-", "~", "!"]),
            Box::new(expression(choices, below)),
        ),
        2 => Expr::Member(Box::new(if choices.below(2) == 0 {
            Expr::Leaf(choices.of(&["1u", "1i", "1.5"]))
        } else {
            expression(choices, below)
        })),
        3 => Expr::Index(Box::new(expression(choices, below))),
        4 => {
            let (name, count) =
                [("max", 2), ("min", 2), ("select", 3), ("abs", 1)][choices.below(4)];
            Expr::Call(
                name,
                (0..count).map(|_| expression(choices, below)).collect(),
            )
        }
        5 => Expr::Template(
            choices.of(&TEMPLATE_NAMES),
            Box::new(expression(choices, below)),
        ),
        6 => Expr::Paren(Box::new(expression(choices, budget))),
        _ => Expr::Chain(
            "+",
            vec![expression(choices, below), expression(choices, below)],
        ),
    }
}

/// `tokens` joined by trivia drawn from `choices`, and the families of trivia it holds.
fn rendered(tokens: &[String], choices: &mut Choices, families: &mut Vec<Family>) -> String {
    let mut source = String::new();
    for token in tokens {
        let trivia = choices.of(&TRIVIA);
        if trivia.starts_with("//") && !trivia.ends_with('\n') {
            families.push(Family::LineBreak);
        }
        if trivia.starts_with("/* a /*") {
            families.push(Family::NestedComment);
        }
        source.push_str(trivia);
        source.push_str(token);
    }
    source
}

/// The families an expression reaches by its structure.
fn structural(expression: &Expr, families: &mut Vec<Family>) {
    match expression {
        Expr::Leaf(_) => {}
        Expr::Chain(_, operands) => {
            for inner in operands {
                structural(inner, families);
            }
        }
        Expr::Call(_, arguments) => {
            if arguments.len() > 1 && arguments.iter().any(|inner| inner.height() > 1) {
                families.push(Family::ArgumentBeforeComma);
            }
            for inner in arguments {
                structural(inner, families);
            }
        }
        Expr::Member(inner) => {
            if matches!(**inner, Expr::Leaf(_)) {
                families.push(Family::LiteralMember);
            }
            structural(inner, families);
        }
        Expr::Template(name, inner) => {
            families.push(Family::TemplateComma);
            if !name.is_ascii() {
                families.push(Family::NonAsciiWord);
            }
            structural(inner, families);
        }
        Expr::Prefix(_, inner) | Expr::Index(inner) | Expr::Paren(inner) => {
            structural(inner, families);
        }
    }
}

/// The law: for every expression drawn, naga's height is at most the scan's count plus one,
/// so that the scan refuses it under a depth two below that height, whatever trivia stands
/// between its tokens; and every chain of `else if`, whatever blank stands between `else` and
/// `if`, is refused under a depth whose quarter is below its length. Seeded, so that a failure
/// is the same on every run; each family of the known divergences is counted, so that the law
/// cannot pass by never reaching one.
#[test]
fn never_counts_less_than_naga_recurses_whatever_the_source() {
    let mut choices = Choices(0x9e37_79b9_7f4a_7c15);
    let mut families = Vec::new();
    let mut failures = Vec::new();
    let mut failing: alloc::collections::BTreeMap<Family, usize> =
        alloc::collections::BTreeMap::new();
    let tally = |found: &[Family], into: &mut alloc::collections::BTreeMap<Family, usize>| {
        for family in found {
            let count = into.entry(*family).or_default();
            *count = count.saturating_add(1);
        }
    };
    for _ in 0..2_000_u32 {
        let start = families.len();
        let budget = 3 + choices.below(30);
        let tree = Expr::Chain("+", vec![expression(&mut choices, budget), Expr::Leaf("x")]);
        let height = tree.height();
        structural(&tree, &mut families);
        let mut tokens = vec![
            "fn", "f", "(", "x", ":", "u32", ")", "->", "u32", "{", "return",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
        tree.tokens(&mut tokens);
        tokens.push(";".to_owned());
        tokens.push("}".to_owned());
        let source = rendered(&tokens, &mut choices, &mut families);
        let depth = u32::try_from(height - 2).expect("a depth");
        if scan(&source, depth, Breadth::MOST).map(drop) == Ok(()) {
            failures.push(format!(
                "height {height} accepted at depth {depth}: {source:?}"
            ));
            tally(&families[start..], &mut failing);
        }
    }
    for _ in 0..500_u32 {
        let start = families.len();
        let links = 2 + choices.below(12);
        let mut tokens = vec![
            "fn", "f", "(", "x", ":", "u32", ")", "{", "if", "x", "{", "}",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
        let mut blanks = Vec::new();
        for _ in 0..links {
            tokens.extend(["else", "if", "x", "{", "}"].map(str::to_owned));
            blanks.push(choices.below(TRIVIA.len()));
        }
        tokens.push("}".to_owned());
        let mut source = String::new();
        let mut gap = blanks.iter();
        for (index, token) in tokens.iter().enumerate() {
            let trivia = if token == "if" && index > 8 {
                let blank = TRIVIA[*gap.next().expect("a gap")];
                if !blank.is_ascii() {
                    families.push(Family::ElseBlank);
                }
                blank
            } else {
                choices.of(&TRIVIA)
            };
            source.push_str(trivia);
            source.push_str(token);
        }
        let depth = u32::try_from(4 * (links - 1)).expect("a depth");
        if scan(&source, depth, Breadth::MOST).map(drop) == Ok(()) {
            failures.push(format!(
                "{links} links accepted at depth {depth}: {source:?}"
            ));
            tally(&families[start..], &mut failing);
        }
    }
    let counted = |family| families.iter().filter(|&&found| found == family).count();
    for family in [
        Family::ArgumentBeforeComma,
        Family::TemplateComma,
        Family::LiteralMember,
        Family::LineBreak,
        Family::NestedComment,
        Family::ElseBlank,
        Family::NonAsciiWord,
    ] {
        assert!(
            counted(family) >= 50,
            "{family:?} reached {} times",
            counted(family)
        );
    }
    let shown: Vec<&String> = failures.iter().take(5).collect();
    assert_eq!(
        failures.len(),
        0,
        "{} failures, by family {failing:?}, the first: {shown:#?}",
        failures.len()
    );
}

#[test]
fn ties_the_model_to_naga_s_tree_where_naga_lowers_it() {
    // The model's heights are naga's own on the sources naga lowers, the typed twin's (finding
    // C4b-36 of the fourth deep review of the WGSL proof suite): naga lowers each source the twin
    // draws (measured 2026-12-18 at this seed: 1,000 of 1,000), and each kind of operation is
    // reached, so that a model wrong on any of them fails.
    let mut choices = Choices(0x9e37_79b9_7f4a_7c15);
    let mut reached = [0_usize; 6];
    let mut parsed = 0_u32;
    let mut failures = Vec::new();
    let mut trivia = Vec::new();
    for _ in 0..1_000_u32 {
        let budget = 3 + choices.below(30);
        let tree = Expr::Chain("+", vec![typed(&mut choices, budget), Expr::Leaf("x")]);
        operations(&tree, &mut reached);
        let mut tokens = vec![
            "fn", "f", "(", "x", ":", "u32", ",", "y", ":", "u32", ")", "->", "u32", "{", "return",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
        tree.tokens(&mut tokens);
        tokens.push(";".to_owned());
        tokens.push("}".to_owned());
        let source = rendered(&tokens, &mut choices, &mut trivia);
        let Ok(module) = naga::front::wgsl::parse_str(&source) else {
            continue;
        };
        parsed += 1;
        let lowered = crate::height::of(&module).tallest_expression();
        let height = tree.height();
        if usize::try_from(lowered).ok() != Some(height) {
            failures.push(format!(
                "the model's {height}, naga's {lowered}: {source:?}"
            ));
        }
    }
    assert!(
        parsed >= 900,
        "naga lowered {parsed} of the 1,000 sources drawn"
    );
    let short: Vec<(&str, usize)> = ["Chain", "Prefix", "Call", "Paren", "Index", "Member"]
        .into_iter()
        .zip(reached)
        .filter(|&(_, count)| count < 50)
        .collect();
    assert_eq!(short, [], "operations reached fewer than 50 times");
    let shown: Vec<&String> = failures.iter().take(5).collect();
    assert_eq!(
        failures.len(),
        0,
        "{} of {parsed} differ, the first: {shown:#?}",
        failures.len()
    );
}

#[test]
fn refuses_each_divergence_the_deep_reviews_found() {
    // Each source is 9 or more levels deep for naga, so past a depth of 8, and was accepted
    // by the scan as it read WGSL otherwise than naga (findings K1 and C6 of the deep reviews
    // of WGSL block 1 (#46)).
    let chain = |operators: usize| format!("x{}", " * x".repeat(operators));
    let mut sources = Vec::new();
    for line_break in ["\r", "\u{b}", "\u{c}", "\u{85}", "\u{2028}", "\u{2029}"] {
        sources.push((
            format!("a line comment ended by {line_break:?}"),
            returning(&format!("// c{line_break}{}", chain(9))),
        ));
    }
    sources.extend([
        (
            "a member chain on a literal".to_owned(),
            returning(&format!("1u{}", ".x".repeat(9))),
        ),
        (
            "a deep argument before a comma".to_owned(),
            returning(&format!("max({}, x) * {}", chain(5), chain(5))),
        ),
        (
            "a template comma inside a chain".to_owned(),
            returning(&format!(
                "{} * array<u32, 1>(x)[0] * {}",
                chain(5),
                chain(5)
            )),
        ),
        (
            "nested calls".to_owned(),
            returning(&format!("{}x{}", "abs(".repeat(9), ")".repeat(9))),
        ),
        (
            "a nested block comment before a chain".to_owned(),
            returning(&format!("/* a /* b */ c */ {}", chain(9))),
        ),
    ]);
    for (what, source) in &sources {
        assert_eq!(passed(source), Construct::Expression, "{what}");
    }
    for blank in ["\u{200e}", "\u{200f}"] {
        // A chain of 3 links, past the 2 a depth of 8 allows.
        let source = format!(
            "fn f(x: u32) {{ if x {{}}{} }}",
            format!(" else{blank} if x {{}}").repeat(3)
        );
        assert_eq!(
            passed(&source),
            Construct::ElseIf,
            "{blank:?} between else and if"
        );
    }
}

#[test]
fn bounds_what_it_holds_by_the_depth_and_naga_s_braces() {
    // Brackets nested count as levels, so that the stack of brackets never holds more than the
    // depth: refused, as soon as it opens, at the ninth `(` under a depth of 8, and at the fifth
    // `[`, an index counting two (finding M05 of the fourth deep review of the WGSL proof suite).
    for (open, counted) in [("(", 8), ("[", 4)] {
        let source = returning(&format!("{}x", open.repeat(9)));
        assert_eq!(
            at8(&source),
            Err(Deep {
                construct: Construct::Expression,
                limit: 8,
                // The bracket of the nesting that passes the depth.
                at: source.find(&open.repeat(9)).expect("the nesting") + counted,
            }),
            "{open} nested"
        );
    }
    // Braces past naga's own limit, which naga refuses too.
    let deepest = format!("fn f() {}{}", "{".repeat(127), "}".repeat(127));
    assert_eq!(
        scan(&deepest, 8, Breadth::MOST).map(drop),
        Ok(()),
        "naga's deepest braces"
    );
    let past = format!("fn f() {}{}", "{".repeat(128), "}".repeat(128));
    assert_eq!(
        scan(&past, 8, Breadth::MOST),
        Err(Deep {
            construct: Construct::Braces,
            limit: BRACES,
            at: past.find('{').expect("a brace") + 127,
        }),
        "one brace more"
    );
}

#[test]
fn folds_arguments_by_their_deepest_outside_any_template_list() {
    let chain = |operators: usize| format!("x{}", " * x".repeat(operators));
    // Each argument as deep as its own chain: the call one level more than the deepest.
    assert_eq!(
        at8(&returning(&format!("max({}, {})", chain(6), chain(6)))),
        Ok(()),
        "arguments folded by their deepest"
    );
    // After a `<` that may open a template list, a comma may be the list's, so the
    // arguments add up.
    assert_eq!(
        passed(&returning(&format!("f(a < {}, {})", chain(4), chain(4)))),
        Construct::Expression,
        "summed after an open `<`"
    );
    // A flat table keeps one level an element, however long (finding C6's decision: the
    // depth, never the number of operators of a statement).
    let table = format!(
        "const t = array({});",
        vec!["vec2<f32>(1.0, 2.0)"; 10_000].join(", ")
    );
    assert_eq!(at8(&table), Ok(()), "a flat table of 10,000 elements");
}

#[test]
fn ends_a_line_comment_at_naga_s_line_breaks_exactly() {
    // Every code point, read by naga in one source, a line each: a constant after a line
    // comment ended by the code point exists in naga's module exactly when naga ends the
    // comment there. naga declares only those constants: a constant on every line makes its
    // parse grow with the square of the lines (32,768 of them took 12 s in a debug build on
    // the maintainer's Mac, 2026-11-26).
    let points: Vec<(u32, char)> = (0..0x11_0000_u32)
        .filter_map(|point| char::from_u32(point).map(|found| (point, found)))
        .collect();
    let source = points
        .iter()
        .fold(String::new(), |mut text, (point, found)| {
            // Writing to a String cannot fail.
            let _written = writeln!(text, "//{found}const b{point} = 2u;");
            text
        });
    let module = naga::front::wgsl::parse_str(&source).expect("every line parses");
    let named: alloc::collections::BTreeSet<&str> = module
        .constants
        .iter()
        .filter_map(|(_, constant)| constant.name.as_deref())
        .collect();
    let differ: Vec<String> = points
        .iter()
        .filter(|(point, found)| {
            named.contains(format!("b{point}").as_str()) != LINE_BREAKS.contains(found)
        })
        .map(|(point, _)| format!("U+{point:04X}"))
        .collect();
    assert_eq!(
        differ,
        Vec::<String>::new(),
        "the scan's line breaks against naga's"
    );
}

#[test]
fn reads_naga_s_blanks_as_blanks() {
    for blank in BLANKS {
        assert!(
            naga::front::wgsl::parse_str(&format!("const a = 1u;{blank}const b = 2u;")).is_ok(),
            "{blank:?} between two declarations"
        );
        assert_eq!(
            naga::front::wgsl::parse_str(&format!("const x{blank}y = 1u;"))
                .map(drop)
                .map_err(|refused| refused.message().to_owned()),
            Err("expected operation (`=`), found \"y\"".to_owned()),
            "{blank:?} parts two words"
        );
    }
}

#[test]
fn holds_naga_s_brace_limit() {
    let braces = |count: usize| format!("fn f() {}{}", "{".repeat(count), "}".repeat(count));
    let limit = usize::try_from(BRACES).expect("a count");
    assert!(
        naga::front::wgsl::parse_str(&braces(limit)).is_ok(),
        "naga reads {limit} braces nested"
    );
    assert_eq!(
        naga::front::wgsl::parse_str(&braces(limit + 1))
            .map(drop)
            .map_err(|refused| refused.message().to_owned()),
        Err("brace nesting limit reached".to_owned()),
        "and refuses one more"
    );
}

#[test]
fn counts_each_operator_its_tokens_and_words_exactly() {
    // At the limit and one past it, each counted exactly: a double operator as one level, an
    // assignment by an operator as two (naga's operation over a load of what it assigns, and the
    // splat it may insert: finding C4b-04 of the fourth deep review of the WGSL proof suite), a
    // number of any spelling as none.
    for operator in ["&&", "||", "<<", ">>"] {
        let at = |operators: usize| {
            returning(&format!("x{}", format!(" {operator} x").repeat(operators)))
        };
        assert_eq!(at8(&at(8)), Ok(()), "8 {operator}");
        assert_eq!(passed(&at(9)), Construct::Expression, "9 {operator}");
    }
    for assigning in ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="] {
        let body = |operators: usize| {
            format!(
                "fn f(x: u32) {{ var y = x; y {assigning} x{}; }}",
                " * x".repeat(operators)
            )
        };
        assert_eq!(at8(&body(6)), Ok(()), "{assigning} counts two, then 6");
        assert_eq!(
            passed(&body(7)),
            Construct::Expression,
            "{assigning} then 7"
        );
    }
    for number in [
        ".5f",
        "1.5e+10f",
        "2e-3f",
        "0x1p+2f",
        "0x1.8p-1f",
        "1e5",
        "0xfu",
    ] {
        let chain = |operators: usize| {
            returning(&format!(
                "{number}{}",
                format!(" * {number}").repeat(operators)
            ))
        };
        assert_eq!(at8(&chain(8)), Ok(()), "8 products of {number}");
        assert_eq!(
            passed(&chain(9)),
            Construct::Expression,
            "9 products of {number}"
        );
    }
    // Numbers with no blank around the operators: each sign an operator's two levels, not a
    // number's.
    assert_eq!(at8(&returning("1+2+3+4+5")), Ok(()), "4 signs");
    assert_eq!(
        passed(&returning("1+2+3+4+5+6")),
        Construct::Expression,
        "5 signs"
    );
    // Words of letters, digits and `_`, and words that only begin like `else` or `if`.
    assert_eq!(
        at8(&returning(
            "x_1 * y2 * x_1 * y2 * x_1 * y2 * x_1 * y2 * x_1"
        )),
        Ok(()),
        "8"
    );
    assert_eq!(
        at8("fn f(x: u32) { if x {} else_x {} elsex {} else ifx {} }"),
        Ok(()),
        "no chain of else if"
    );
    // A character no token starts with stands for nothing.
    let unknown = |operators: usize| returning(&format!("x{}", " $ * # x".repeat(operators)));
    assert_eq!(at8(&unknown(8)), Ok(()), "8 among unknown characters");
    assert_eq!(passed(&unknown(9)), Construct::Expression, "9 among them");
}

#[test]
fn keeps_a_bracket_s_own_level_across_a_for_header_s_statements() {
    // A `for` header's parts are ended by `;` inside its bracket, whose own level stays.
    let header = |operators: usize| {
        let chain = " * x".repeat(operators);
        format!("fn f(x: u32) {{ for (var i = 0u; x{chain}; i++) {{}} }}")
    };
    assert_eq!(at8(&header(7)), Ok(()), "7 in its bracket's level");
    assert_eq!(
        passed(&header(8)),
        Construct::Expression,
        "8 and its bracket's level"
    );
}

#[test]
fn reads_every_token_of_a_source_of_one_byte_tokens() {
    // The scan reads at most as many tokens as the source has bytes: a source whose every
    // byte is a token is read to its last byte, which passes the limit.
    for (open, construct) in [("(", Construct::Expression), ("~", Construct::Expression)] {
        let source = open.repeat(9);
        assert_eq!(
            at8(&source),
            Err(Deep {
                construct,
                limit: 8,
                at: 8
            }),
            "the ninth of 9 {open}"
        );
        assert_eq!(at8(&open.repeat(8)), Ok(()), "8 {open}");
    }
    // A `-` of two levels: four within the depth, the fifth refused at its byte.
    assert_eq!(
        at8(&"-".repeat(5)),
        Err(Deep {
            construct: Construct::Expression,
            limit: 8,
            at: 4
        }),
        "the fifth of 5 -"
    );
    assert_eq!(at8(&"-".repeat(4)), Ok(()), "4 -");
}

#[test]
fn says_a_refused_thread_without_running_the_work() {
    let refuse: super::Spawn = |_, _, _| Err(std::io::Error::other("refused"));
    let mut ran = false;
    let refused = super::on_deep_stack(super::Stack::of(3), &mut || ran = true, refuse);
    assert_eq!(refused, Err("refused".to_owned()), "the refusal as said");
    assert!(!ran, "the work never ran");
}

#[test]
fn a_breadth_is_from_one_token_to_the_most() {
    assert_eq!(Breadth::at_most(0), None, "no token");
    let one = Breadth::at_most(1).expect("one token");
    assert_eq!(
        (one.tokens(), one.functions()),
        (1, 1),
        "a function at least"
    );
    let tokens = |breadth: u32| Breadth::at_most(breadth).expect("a breadth").functions();
    assert_eq!(
        (tokens(64), tokens(65), tokens(128)),
        (1, 2, 2),
        "64 tokens a function"
    );
    assert_eq!(
        (Breadth::DEFAULT.tokens(), Breadth::DEFAULT.functions()),
        (65_536, 1_024),
        "the default"
    );
    assert_eq!(
        (Breadth::MOST.tokens(), Breadth::MOST.functions()),
        (262_144, 4_096),
        "the most"
    );
    assert_eq!(
        Breadth::at_most(262_144),
        Some(Breadth::MOST),
        "the most itself"
    );
    assert_eq!(Breadth::at_most(262_145), None, "one past it");
    assert_eq!(
        Breadth::default(),
        Breadth::DEFAULT,
        "the default by default"
    );
}

/// The breadth of `tokens` tokens, scanned as deep as allowed.
fn broad(source: &str, tokens: u32) -> Result<(), Deep> {
    scan(
        source,
        Depth::MOST.levels(),
        Breadth::at_most(tokens).expect("a breadth"),
    )
    .map(drop)
}

#[test]
fn counts_the_tokens_of_each_function_s_body_apart() {
    // A body is its `{` and its tokens: `{` and 31 statements of two are 63 tokens; the 32nd
    // statement's `;` is the 65th.
    let body = |statements: usize| format!("fn f() {{{}}}", " x;".repeat(statements));
    assert_eq!(broad(&body(31), 64), Ok(()), "63 tokens");
    let past = body(32);
    assert_eq!(
        broad(&past, 64),
        Err(Deep {
            construct: Construct::Tokens,
            limit: 64,
            at: past.rfind(';').expect("a statement"),
        }),
        "65 tokens, refused at the 65th"
    );
    // Two bodies of 63 each, 126 in all: each counted apart, the module's tokens apart too.
    let two = format!("{}\n{}", body(31), body(31).replace("fn f", "fn g"));
    assert_eq!(broad(&two, 128), Ok(()), "each body within 128");
    assert_eq!(
        broad(&two, 64).map_err(|deep| deep.construct),
        Err(Construct::Functions),
        "two functions where one is allowed"
    );
}

#[test]
fn counts_the_tokens_of_the_module_outside_every_function() {
    // `const c = 1u;` is four tokens to the scan (the `=` is none): 16 lines are 64.
    let module = |lines: usize| "const c = 1u;\n".repeat(lines);
    assert_eq!(broad(&module(16), 64), Ok(()), "64 tokens");
    let past = module(17);
    assert_eq!(
        broad(&past, 64),
        Err(Deep {
            construct: Construct::Tokens,
            limit: 64,
            at: past.rfind("const").expect("a declaration"),
        }),
        "the 65th token, the 17th declaration's first"
    );
    // A function's header and its closing brace belong to the module, its body not.
    let with_function = format!("{}fn f() {{{}}}", module(15), " x;".repeat(31));
    assert_eq!(
        broad(&with_function, 64),
        Err(Deep {
            construct: Construct::Tokens,
            limit: 64,
            at: with_function.rfind('}').expect("the body's end"),
        }),
        "60 tokens, then the header's 4, then the closing brace the 65th of the module"
    );
    assert_eq!(broad(&with_function, 65), Ok(()), "within 65");
}

#[test]
fn counts_functions_named_anywhere() {
    let functions = |count: usize| "fn f() {}\n".repeat(count);
    // 128 tokens allow two functions.
    assert_eq!(broad(&functions(2), 128), Ok(()), "two functions");
    let past = functions(3);
    assert_eq!(
        broad(&past, 128),
        Err(Deep {
            construct: Construct::Functions,
            limit: 2,
            at: past.rfind("fn").expect("a function"),
        }),
        "the third, refused at its name"
    );
}

#[test]
fn counts_the_edges_naga_reads_without_a_bracket_or_a_template() {
    // The branches CI's coverage of the WGSL proof suite's first block found unrun, each
    // compared with a source that must count the same by WGSL's rules, not with a count:
    // a `<` after a number is a comparison, opening no template list, so the comma after it
    // folds its argument as after a plain one; a `)` or a `}` that closes nothing counts
    // nothing; and a block comment never closed makes the rest of the source a comment,
    // however deep.
    let long = "x * x * x * x * x * x";
    let scanned = |source: String| scan(&source, 8, Breadth::MOST);
    assert_eq!(
        scanned(format!(
            "fn f(x: u32) -> u32 {{ return g(1u < x, {long}); }}"
        )),
        scanned(format!("fn f(x: u32) -> u32 {{ return g(1u, {long}); }}")),
        "a comparison after a number, folded at its comma"
    );
    assert_eq!(
        scanned("fn f(x: u32) -> u32 { return x) * x; }".to_owned()),
        scanned("fn f(x: u32) -> u32 { return x * x; }".to_owned()),
        "a `)` that closes no bracket"
    );
    assert_eq!(
        scanned("fn f() {} } fn g() {}".to_owned()),
        scanned("fn f() {} fn g() {}".to_owned()),
        "a `}}` that closes no brace"
    );
    assert_eq!(
        scanned(format!("fn f() {{}} /* never closed {}", "(".repeat(64))),
        scanned("fn f() {}".to_owned()),
        "the rest of the source after a block comment never closed"
    );
    // A number holds its `_` as naga's does, so that what follows it is no word before a
    // `<`; and a number may end the source.
    assert_eq!(
        scanned(format!(
            "fn f(x: u32) -> u32 {{ return g(1_2u < x, {long}); }}"
        )),
        scanned(format!(
            "fn f(x: u32) -> u32 {{ return g(12u < x, {long}); }}"
        )),
        "an underscore inside a number"
    );
    assert_eq!(
        scanned("fn f() {} const N = 7".to_owned()),
        scanned("fn f() {} const N = 7 ".to_owned()),
        "a number at the end of the source"
    );
}

#[test]
fn reads_every_word_naga_reads_however_it_is_written() {
    // Finding M04 of the fourth deep review of the WGSL proof suite: naga's lexer starts a word at
    // `_` or any XID_Start character and continues it with XID_Continue ones. The characters
    // `char::is_alphanumeric` misses there are two of the Other_ID_Start ones naga reads as a
    // word's start (U+2118, U+212E; U+1885 and U+1886, the other two, are alphabetic, read either
    // way), and the marks and connectors of XID_Continue (U+00B7, U+0301, U+203F) inside one. Each
    // word opens a template, `<word><y, z>`, whose comma must not reset the count: 300 segments of
    // 13 products are a chain far past a depth of 16.
    let segments = |word: &str| {
        let segment = format!("{} * {word}<y, z>", " * x".repeat(13));
        format!(
            "fn f(x: u32, y: u32, z: u32) -> u32 {{ return x{}; }}",
            segment.repeat(300)
        )
    };
    // Of the six Other_ID_Start characters, U+309B and U+309C are left out of XID_Start
    // (their compatibility forms begin with a space), so that naga refuses them as it starts a
    // word, and the scan need not read them: the other four. That naga refuses them is held
    // below.
    let mut words: Vec<String> = ['\u{1885}', '\u{1886}', '\u{2118}', '\u{212e}']
        .iter()
        .map(ToString::to_string)
        .collect();
    words.extend(["a\u{b7}b", "e\u{301}", "a\u{203f}b"].map(str::to_owned));
    // Each refusal compared whole, as the ASCII word's, which the scan always read (the light
    // review of the fixes of the fourth deep review of the WGSL proof suite): an expression past
    // 16, at the first product of the second segment, the source's fifteenth `*`, wherever the
    // word's bytes move it, since each word is one leaf.
    let refused_elsewhere: Vec<(String, Result<u32, Deep>)> = words
        .iter()
        .map(String::as_str)
        .chain(["x"])
        .map(|word| (word.to_owned(), segments(word)))
        .filter_map(|(word, source)| {
            let at = source
                .match_indices('*')
                .nth(14)
                .map(|(at, _)| at)
                .expect("a fifteenth product");
            let refused = scan(&source, 16, Breadth::MOST);
            let expected = Err(Deep {
                construct: Construct::Expression,
                limit: 16,
                at,
            });
            (refused != expected).then_some((word, refused))
        })
        .collect();
    assert_eq!(
        refused_elsewhere,
        Vec::new(),
        "every word read as one, every chain refused where the ASCII word's is"
    );
    // U+309B and U+309C, which the scan reads as no word, naga refuses as a word's start, so that
    // no source the scan misreads for them reaches naga's tree (the light review of the fixes of
    // the fourth deep review of the WGSL proof suite).
    for mark in ['\u{309b}', '\u{309c}'] {
        assert_eq!(
            crate::validate(&format!("fn f({mark}: u32) -> u32 {{ return 0u; }}"))
                .map_err(|refused| refused.to_string()),
            Err(format!(
                "1:6: parse error: expected identifier, found \"{mark}\""
            )),
            "{mark:?}"
        );
    }
}

#[test]
fn counts_a_nested_index_as_the_two_levels_naga_builds() {
    // Finding M05 (A16-1) of the fourth deep review of the WGSL proof suite: naga lowers `o[i]` on
    // a storage array to a load of an access, two levels of its tree, so that n nested indices are
    // 2n + 1 tall (the review's probe: 8 gave 17, 32 gave 65), where the scan counted n + 1. Under
    // a depth of 8, four nested indices (counted 8, height 9) are accepted and five (counted 10,
    // height 11) refused, where the scan counted 5 and accepted them; one index alone holds its two
    // levels too.
    let nested = |count: usize| format!("{}0u{}", "o[".repeat(count), "]".repeat(count));
    assert_eq!(at8(&returning(&nested(4))), Ok(()), "four, height 9");
    assert_eq!(
        passed(&returning(&nested(5))),
        Construct::Expression,
        "five, height 11"
    );
    assert_eq!(
        passed(&returning(&format!("o[0u]{}", " * x".repeat(7)))),
        Construct::Expression,
        "an index's two levels and seven products, counted 9, past the depth"
    );
    assert_eq!(
        at8(&returning(&format!("o[0u]{}", " * x".repeat(6)))),
        Ok(()),
        "and six, counted 8, within it"
    );
}

#[test]
fn refuses_ordinary_shaders_under_the_small_depths_its_doc_names() {
    // `Depth`'s doc: below 4 levels any `else if`, and below 5 a kernel binding a storage array and
    // writing to it, its templates and its index (two levels, finding M05 of the fourth deep review
    // of the WGSL proof suite) counted.
    let least =
        |source: &str| (1..=16_u32).find(|&depth| scan(source, depth, Breadth::MOST).is_ok());
    let kernel = &format!(
        "{STORAGE}@compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id: \
         vec3<u32>) {{ o[id.x] = id.x; }}"
    );
    let else_if = "fn f(x: u32) -> u32 { if x == 0u { return 0u; } else if x == 1u { return 1u; } return 2u; }";
    assert_eq!(
        (least(else_if), least(kernel)),
        (Some(4), Some(5)),
        "the least depths"
    );
}

/// What [`lowered_expression`] drew, recorded as it draws, so that the naga-height law counts
/// the cases it reached from the generator's own record, never from the text it wrote.
#[derive(Debug, Clone, Copy, Default)]
struct Lowered {
    /// The indices open where the generator is drawing.
    open: u32,
    /// The deepest nesting of indices drawn, `w[x]` one.
    indices: u32,
    /// The deepest nesting of matrices built from their elements drawn, 0 for none.
    matrices: u32,
    /// The kinds drawn, one bit each ([`Drew::bit`]).
    drew: u8,
}

/// A kind of construct [`lowered_expression`] draws.
#[derive(Debug, Clone, Copy)]
enum Drew {
    /// A word naga reads and `char::is_alphanumeric` misses.
    Word,
    /// A `<` right after such a word.
    Template,
    /// A read of the variable `v`.
    Load,
    /// A copy of the constant `w`.
    Copy,
    /// A vector and a scalar added.
    Splat,
    /// A matrix built through a name `alias` declares.
    Alias,
    /// A read of the name of a `let`.
    Let,
    /// A matrix built through a matrix type's own word.
    Matrix,
}

impl Drew {
    /// Its bit in [`Lowered::drew`].
    const fn bit(self) -> u8 {
        match self {
            Self::Word => 1,
            Self::Template => 2,
            Self::Load => 4,
            Self::Copy => 8,
            Self::Splat => 16,
            Self::Alias => 32,
            Self::Let => 64,
            Self::Matrix => 128,
        }
    }
}

impl Lowered {
    /// Records `kind` drawn, where `drawn`.
    const fn note(&mut self, kind: Drew, drawn: bool) {
        if drawn {
            self.drew |= kind.bit();
        }
    }

    /// Whether `kind` was drawn.
    const fn has(self, kind: Drew) -> bool {
        self.drew & kind.bit() != 0
    }

    /// Opens an index around the drawing of `inner`.
    fn indexed(&mut self, inner: impl FnOnce(&mut Self) -> String) -> String {
        self.open = self.open.saturating_add(1);
        self.indices = self.indices.max(self.open);
        let drawn = inner(self);
        self.open = self.open.saturating_sub(1);
        drawn
    }

    /// What `self` and `other` drew together.
    const fn with(self, other: Self) -> Self {
        Self {
            open: self.open,
            indices: if self.indices > other.indices {
                self.indices
            } else {
                other.indices
            },
            matrices: if self.matrices > other.matrices {
                self.matrices
            } else {
                other.matrices
            },
            drew: self.drew | other.drew,
        }
    }
}

/// An expression of type `u32` drawn from `choices`, at most `budget` levels of the grammar
/// tall, for the naga-height law: parameters named by XID identifiers, literals, the names
/// of the `lets` before it, indices of a storage array, of a local array and through a
/// reference to it, and operators; what it drew added to `drawn`.
fn lowered_expression(
    choices: &mut Choices,
    budget: usize,
    lets: &[&str],
    drawn: &mut Lowered,
) -> String {
    if budget <= 1 {
        // `v` a variable, read as naga's load of it, and `w[x]` an abstract constant indexed at run
        // time, copied whole into the function (findings C4b-04 and C4b-05 of the fourth deep
        // review of the WGSL proof suite).
        let mut leaves = vec![
            "\u{2118}",
            "e\u{301}",
            "a\u{203f}b",
            "x",
            "1u",
            "v",
            "u32(w[x])",
        ];
        leaves.extend_from_slice(lets);
        let leaf = choices.of(&leaves);
        drawn.note(Drew::Word, !leaf.is_ascii());
        drawn.note(Drew::Load, leaf == "v");
        if leaf == "u32(w[x])" {
            drawn.note(Drew::Copy, true);
            drawn.indices = drawn.indices.max(drawn.open.saturating_add(1));
        }
        drawn.note(Drew::Let, lets.contains(&leaf));
        return leaf.to_owned();
    }
    let below = budget.saturating_sub(1);
    let mut words = vec!["\u{2118}", "e\u{301}", "a\u{203f}b", "x"];
    words.extend_from_slice(lets);
    match choices.below(11) {
        0 => {
            let index = drawn.indexed(|drawn| lowered_expression(choices, below, lets, drawn));
            format!("o[{index}]")
        }
        // Matrices built from their elements, nested one to four deep through their
        // determinants: naga's column vectors a level of its tree no token pays for at each,
        // past the room the bound leaves a load from two on. Reduced to a scalar again through
        // a comparison, which no value overflows.
        10 => {
            // `M` and `N` names `alias` declares ([`LAW_ALIASES`]), `N` through `M`.
            let matrix = choices.of(&["mat2x2", "mat2x2f", "mat2x2<f32>", "M", "N"]);
            let mut nested = format!("f32({})", lowered_expression(choices, below, lets, drawn));
            let mut nesting = 0_u32;
            for _ in 0..=choices.below(4) {
                nested = format!("determinant({matrix}({nested}, 1.0, 1.0, 1.0))");
                nesting = nesting.saturating_add(1);
            }
            drawn.matrices = drawn.matrices.max(nesting);
            drawn.note(Drew::Alias, matrix.len() == 1);
            drawn.note(Drew::Matrix, matrix.len() > 1);
            format!("u32({nested} != 0.0)")
        }
        1 => {
            let index = drawn.indexed(|drawn| lowered_expression(choices, below, lets, drawn));
            format!("l[{index} & 3u]")
        }
        2 => {
            let index = drawn.indexed(|drawn| lowered_expression(choices, below, lets, drawn));
            format!("(*p)[{index} & 3u]")
        }
        3 => format!("~({})", lowered_expression(choices, below, lets, drawn)),
        // A `<` right after a word, in an argument list a comma continues and no `>` closes: naga's
        // lexer discovers no template there, and the scan, which keeps a template it may discover
        // open, keeps counting across the comma only if it reads the word as naga does (the same
        // light review).
        5 => {
            let word = choices.of(&words);
            drawn.note(Drew::Word, !word.is_ascii());
            drawn.note(Drew::Template, !word.is_ascii());
            drawn.note(Drew::Let, lets.contains(&word));
            let first = lowered_expression(choices, below, lets, drawn);
            let second = lowered_expression(choices, below, lets, drawn);
            let third = lowered_expression(choices, below, lets, drawn);
            format!("select({first}, {second}, any(vec2<bool>({word} < {third}, true)))")
        }
        6 => format!(
            "bitcast<u32>({})",
            lowered_expression(choices, below, lets, drawn)
        ),
        // A vector and a scalar added, the scalar splat by naga (finding C4b-77 of the fourth deep
        // review of the WGSL proof suite), reduced to a scalar again.
        7 => {
            drawn.note(Drew::Splat, true);
            let vector = lowered_expression(choices, below, lets, drawn);
            let scalar = lowered_expression(choices, below, lets, drawn);
            format!("dot(vec2<u32>({vector}, 1u) + {scalar}, vec2(1u))")
        }
        4 => {
            let first = lowered_expression(choices, below, lets, drawn);
            let second = lowered_expression(choices, below, lets, drawn);
            format!("max({first}, {second})")
        }
        _ => {
            let operator = choices.of(&["+", "*", "&", "|", "^"]);
            let first = lowered_expression(choices, below, lets, drawn);
            let second = lowered_expression(choices, below, lets, drawn);
            format!("({first} {operator} {second})")
        }
    }
}

/// `written`, its pieces (split at its spaces) joined by blanks and comments drawn from
/// [`TRIVIA`] and [`LAW_TRIVIA`].
fn spaced(choices: &mut Choices, written: &str) -> String {
    let mut expression = String::new();
    for piece in written.split(' ') {
        if !expression.is_empty() {
            let gap = choices.below(TRIVIA.len().saturating_add(LAW_TRIVIA.len()));
            expression.push_str(
                TRIVIA
                    .get(gap)
                    .or_else(|| {
                        gap.checked_sub(TRIVIA.len())
                            .and_then(|later| LAW_TRIVIA.get(later))
                    })
                    .expect("a gap"),
            );
        }
        expression.push_str(piece);
    }
    expression
}

/// The blanks and comments the naga-height law puts between tokens: [`TRIVIA`], and comments
/// holding characters no word holds or starts with, which naga skips.
const LAW_TRIVIA: [&str; 2] = [
    "/* \u{b7} \u{203f} \u{b9} \u{301} */",
    "// \u{2118}\u{b7}\n",
];

/// The law against naga itself: for every source drawn, the scan accepts it at the most depth, and
/// naga's own tree of it (lowered, its heights computed in arena order, a `let`'s name a leaf as
/// naga's writers read it) is held to the scan's counts of it ([`held`](crate::height::held): the
/// decided contract of the fourth deep review of the WGSL proof suite); the scan refuses it one
/// level under the depth naga's tree needs, and one level under its own count, accepting it there.
/// Seeded; the sources hold a variable read and assigned by an operator, a constant copied, a
/// vector and a scalar added (findings C4b-04, C4b-05 and C4b-77 of that review), storage bindings,
/// references, nested indices, identifiers `char::is_alphanumeric` misses (findings M04 and M05 of
/// the fourth deep review of the WGSL proof suite), chains of `let`, each reading the ones before,
/// a `<` right after such a word in an argument list a comma continues, a template, matrices built
/// from their elements nested through their determinants, some through names `alias` declares
/// before or after the function that uses them (finding M1 of the fifth deep review of the WGSL
/// proof suite), constants of nested structs a module-scope initializer reads, overrides of
/// products, and blanks and comments, some holding characters no word holds, between every two
/// tokens (the light review of the fourth deep review's fixes), each counted from the generator's
/// own record ([`Lowered`]) so that the law cannot pass by never reaching it.
///
/// The cheats the law catches are kept and run over the same recorded draws ([`law_cheats`]), each
/// asserted to fail the law on at least a floor of its sources: so that a change of the generator
/// that left the law blind to one fails here (finding M2 of the fifth deep review). Its sources are
/// valid, so that it cannot tell a scan reading fewer words than naga's lexer, which counts the
/// same where no template list follows the word it misses: every `<` after a word with a `>` naga
/// would close a template list with is a parse error after a word of the source
/// (`char::is_alphanumeric` to start and continue a word passes it, probed 2026-12-19). The words
/// themselves are held where they are read (`reads_every_word_naga_reads_however_it_is_written`).
#[test]
fn never_counts_less_than_naga_lowers_whatever_the_source() {
    let draws = law_draws();
    let mut reached = Reached::default();
    for draw in &draws {
        reached.read(draw);
    }
    reached.assert_reached();
    let all: Vec<&LawDraw> = draws.iter().collect();
    let failures = law_failures(&all, None, Some(&counted), &crate::height::held);
    let shown: Vec<&String> = failures.iter().take(3).collect();
    assert_eq!(
        failures.len(),
        0,
        "{} failures, the first: {shown:#?}",
        failures.len()
    );
    law_cheats(&draws);
}

/// The scan as the naga-height law runs it: a source, a depth and a breadth to its counts.
type LawScan<'scan> = &'scan dyn Fn(&str, u32, Breadth) -> Result<Counted, Deep>;

/// The bound as the naga-height law holds naga's tree to the scan's counts.
type LawHeld<'held> = &'held dyn Fn(NagaHeight, Counted) -> Result<(), Past>;

/// Asserts that each cheat the naga-height law was written against fails it on at least a floor
/// of the recorded `draws` it runs over, half the count a run of the seeded law gave, rounded
/// down (2026-12-19: 7, 12, 400, 10, 4 and 14): the scan's cheats, which scan again, on every
/// draw reaching their case, and the bound's, which reuse the recorded counts, on every draw but
/// the globals' bound one lower, on the draws only an override's products can raise.
fn law_cheats(draws: &[LawDraw]) {
    let mut cheats = Vec::from(scan_cheats(draws));
    cheats.extend(held_cheats(draws));
    let missed: Vec<String> = cheats
        .iter()
        .filter(|&&(_, failures, floor)| failures < floor)
        .map(|&(cheat, failures, floor)| format!("{cheat}: {failures} failures, under {floor}"))
        .collect();
    assert_eq!(
        missed,
        Vec::<String>::new(),
        "cheats the law no longer catches"
    );
}

/// The scan's cheats of [`law_cheats`], each named, with its failures over `draws` and its floor.
fn scan_cheats(draws: &[LawDraw]) -> [(&'static str, usize, usize); 3] {
    let first = |reaches: fn(&LawDraw) -> bool| -> Vec<&LawDraw> {
        draws.iter().filter(|draw| reaches(draw)).collect()
    };
    let held = &crate::height::held;
    [
        (
            // A matrix type's word counted as any word: the fix of the targeted review of the
            // fixes of the fourth deep review of the WGSL proof suite, reverted.
            "a matrix type's word not counted",
            law_failures(
                &first(|draw| draw.body.has(Drew::Matrix)),
                Some(&|source, depth, breadth| {
                    counted(&source.replace("mat2x2", "mbt2x2"), depth, breadth)
                }),
                Some(&|source, depth, breadth| {
                    counted(&source.replace("mat2x2", "mbt2x2"), depth, breadth)
                }),
                held,
            )
            .len(),
            3,
        ),
        (
            // The names `alias` declares not gathered: finding M1's fix, reverted.
            "a name an alias declares not counted",
            law_failures(
                &first(|draw| draw.body.has(Drew::Alias)),
                Some(&|source, depth, breadth| {
                    counted(&source.replace("alias ", "aliaz "), depth, breadth)
                }),
                Some(&|source, depth, breadth| {
                    counted(&source.replace("alias ", "aliaz "), depth, breadth)
                }),
                held,
            )
            .len(),
            6,
        ),
        (
            // The expression's limit checked a level late, every other limit with it: more than
            // that one defect, so that the law is shown to catch at least it.
            "a limit checked a level late",
            law_failures(
                &first(|_| true),
                Some(&|source, depth, breadth| counted(source, depth.saturating_add(1), breadth)),
                Some(&|source, depth, breadth| counted(source, depth.saturating_add(1), breadth)),
                held,
            )
            .len(),
            200,
        ),
    ]
}

/// The bound's cheats of [`law_cheats`], each named, with its failures over `draws` and its
/// floor.
fn held_cheats(draws: &[LawDraw]) -> [(&'static str, usize, usize); 3] {
    let all: Vec<&LawDraw> = draws.iter().collect();
    // The sources whose module-scope tree only an override's products can raise: no constant of
    // structs read at module scope, so that the cheat's failures are the override's (finding
    // H5-3 of the fifth deep review of the WGSL proof suite).
    let overridden: Vec<&LawDraw> = draws
        .iter()
        .filter(|draw| draw.overrides > 0 && draw.nesting == 0)
        .collect();
    let held = &crate::height::held;
    // A part of naga's tree past `bound`, the cheats' bounds written from the contract.
    let part = |past: fn(u32, u32) -> Past, height: u32, bound: u32| {
        if height > bound {
            Err(past(height, bound))
        } else {
            Ok(())
        }
    };
    let globals = |height, bound| Past::Globals { height, bound };
    let functions = |height, bound| Past::Functions { height, bound };
    [
        (
            // The module's own expressions held to the deepest expression and one, the bound
            // before a constant's value was seen through.
            "the globals' bound the deepest expression and one",
            law_failures(&all, None, None, &|height, counted| {
                held(height, counted).and_then(|()| {
                    part(
                        globals,
                        height.globals(),
                        counted.expression.saturating_add(1),
                    )
                })
            })
            .len(),
            5,
        ),
        (
            "the globals' bound one lower, under an override alone",
            law_failures(&overridden, None, None, &|height, counted| {
                held(height, counted).and_then(|()| {
                    part(
                        globals,
                        height.globals(),
                        counted
                            .expression
                            .saturating_add(height.values().max(1))
                            .saturating_sub(1),
                    )
                })
            })
            .len(),
            2,
        ),
        (
            "the functions' bound one lower",
            law_failures(&all, None, None, &|height, counted| {
                held(height, counted).and_then(|()| {
                    part(
                        functions,
                        height.tallest_expression(),
                        counted
                            .expression
                            .saturating_add(height.values().max(2))
                            .saturating_sub(1),
                    )
                })
            })
            .len(),
            7,
        ),
    ]
}

/// One source the naga-height law drew, what naga built of it and what the scan counted of it,
/// with what its generator drew.
struct LawDraw {
    /// The source.
    source: String,
    /// naga's tree of it.
    height: NagaHeight,
    /// The scan's counts of it at the most depth and breadth.
    counted: Result<Counted, Deep>,
    /// What its `let`s, its assignment and its expression drew together.
    body: Lowered,
    /// What its expression drew alone.
    expression: Lowered,
    /// Whether a `let` reads another.
    chained: bool,
    /// Whether it assigns `v` by an operator.
    assigned: bool,
    /// Its products of loads of `v`.
    products: usize,
    /// How deep its constants of structs nest.
    nesting: usize,
    /// The products of its override, 0 for none.
    overrides: usize,
    /// Whether its aliases are declared after the function.
    aliases_after: bool,
}

/// The naga-height law's seeded sources, each parsed and measured once.
fn law_draws() -> Vec<LawDraw> {
    let mut choices = Choices(0x2545_f491_4f6c_dd1d);
    // A stream of its own for the overrides, so that every other draw stays as it was.
    let mut overriding = Choices(0x9e37_79b9_7f4a_7c15);
    let names = ["k0", "k1", "k2"];
    let mut draws = Vec::new();
    for drawn in 0..400_u32 {
        // A quarter shallow, with no `let` and no assignment by an operator, so that a load or
        // a copy, not a deep expression, decides how far naga's tree passes the scan's count.
        let shallow = choices.below(4) == 0;
        let budget = if shallow {
            choices.below(2).saturating_add(1)
        } else {
            choices.below(12).saturating_add(3)
        };
        let mut lets = String::new();
        let mut body = Lowered::default();
        let count = if shallow {
            0
        } else {
            choices.below(names.len().saturating_add(1))
        };
        for (index, name) in names.iter().enumerate().take(count) {
            let value = lowered_expression(&mut choices, budget, &names[..index], &mut body);
            writeln!(lets, "let {name} = {value};").expect("written");
        }
        // Only the `let`s are drawn so far: a name of a `let` read is one `let` reading another.
        let chained = body.has(Drew::Let);
        // An assignment by an operator, naga's operation over a load of what it assigns, and
        // a product of loads with no parenthesis, each load a level the scan does not count.
        let assigned = !shallow && choices.below(2) == 0;
        if assigned {
            let value = lowered_expression(&mut choices, budget, &names[..count], &mut body);
            writeln!(lets, "v += {value};").expect("written");
        }
        // Up to seven: the storage binding's template lists count 4 levels of one statement,
        // so that four products of loads or more, 6 tall or more, reach the functions' bound
        // where the scan counts them deepest and no value is taller than a load.
        let products = choices.below(8);
        if products > 0 {
            writeln!(lets, "v = v{};", " * v".repeat(products)).expect("written");
        }
        let mut expression = Lowered::default();
        let written = lowered_expression(&mut choices, budget, &names[..count], &mut expression);
        body = body.with(expression);
        let spaced = spaced(&mut choices, &written);
        // Constants of structs nested up to six deep, the last read by a module-scope
        // initializer, through which naga's constant evaluator sees to the value's tree: deep
        // enough that the module's own tree passes the function's deepest expression. None
        // in half the sources, whose values may then stay short enough for their functions'
        // bound to be reached.
        let nesting = if choices.below(2) == 0 {
            0
        } else {
            choices.below(6).saturating_add(1)
        };
        // An override of one to seven products of another in a quarter of the sources, read by
        // no function: the module's own tree as tall as its operators, past its deepest
        // expression and one where the products are the deepest expression (finding H5-3 of the
        // fifth deep review of the WGSL proof suite).
        let overrides = if overriding.below(4) == 0 {
            overriding.below(7).saturating_add(1)
        } else {
            0
        };
        let overridden = if overrides > 0 {
            format!(
                "override o0: u32 = 1u;\noverride o1: u32 = o0{};\n",
                " * o0".repeat(overrides)
            )
        } else {
            String::new()
        };
        // `w` declared only where it is read, so that a source reading no constant has values
        // too short to raise its functions' bound, which it may then reach.
        let constant = if body.has(Drew::Copy) {
            "const w = vec4(vec3(vec2(1, 2), 3), 4);\n"
        } else {
            ""
        };
        // The aliases declared after the function in every other source, used before their
        // declaration there.
        let aliases_after = drawn % 2 == 1;
        let source = law_source(
            &format!("{overridden}{}{constant}", nested_structs(nesting)),
            &lets,
            &spaced,
            aliases_after,
        );
        let module = naga::front::wgsl::parse_str(&source).expect("a source naga lowers");
        draws.push(LawDraw {
            height: crate::height::of(&module),
            counted: counted(&source, Depth::MOST.levels(), Breadth::MOST),
            source,
            body,
            expression,
            chained,
            assigned,
            products,
            nesting,
            overrides,
            aliases_after,
        });
    }
    draws
}

/// The failures of the naga-height law over `draws`, the scan's counts of each from `counts`
/// (the recorded ones where it is `None`) held to naga's tree by `held`, and, where `under` is
/// given, each refused by it one level under the depth naga's tree needs, and one under its own
/// count (the largest of its deepest expression and its declarations, its sources holding no
/// `else`), accepted there.
fn law_failures(
    draws: &[&LawDraw],
    counts: Option<LawScan<'_>>,
    under: Option<LawScan<'_>>,
    held: LawHeld<'_>,
) -> Vec<String> {
    let mut failures = Vec::new();
    for draw in draws {
        let source = &draw.source;
        let scanned = counts.map_or(draw.counted, |scan| {
            scan(source, Depth::MOST.levels(), Breadth::MOST)
        });
        let counted = match scanned {
            Ok(counted) => counted,
            Err(deep) => {
                failures.push(format!("refused at the most depth, {deep:?}: {source:?}"));
                continue;
            }
        };
        if let Err(past) = held(draw.height, counted) {
            failures.push(format!("{past}: {source:?}"));
        }
        let Some(scan) = under else {
            continue;
        };
        // The depth naga's tree needs of the scan's count, the bound read backwards.
        let needs = draw
            .height
            .tallest_expression()
            .saturating_sub(draw.height.values().max(2));
        let below = needs.saturating_sub(1);
        if below > 0 && scan(source, below, Breadth::MOST).is_ok() {
            failures.push(format!(
                "{needs} levels naga's tree needs, accepted at {below}: {source:?}"
            ));
        }
        let own = counted.expression.max(counted.declared);
        if let Err(deep) = scan(source, own, Breadth::MOST) {
            failures.push(format!(
                "refused at its own count {own}, {deep:?}: {source:?}"
            ));
        }
        if own > 1 && scan(source, own.saturating_sub(1), Breadth::MOST).is_ok() {
            failures.push(format!("accepted under its own count {own}: {source:?}"));
        }
    }
    failures
}

/// Counts one more in `slot` when `reached` holds.
fn tally(slot: &mut u32, reached: bool) {
    *slot = slot.saturating_add(u32::from(reached));
}

/// What the naga-height law's sources reached, each counted from the generator's record so
/// that the law cannot pass by never reaching it.
#[derive(Default)]
struct Reached {
    /// Sources with an index.
    indices: u32,
    /// With nested indices.
    nested: u32,
    /// With a word naga reads and `char::is_alphanumeric` misses.
    words: u32,
    /// With a `let` reading another.
    chained: u32,
    /// With a `<` right after such a word.
    templated: u32,
    /// Reading a variable.
    loaded: u32,
    /// Copying a constant.
    copied: u32,
    /// Adding a vector and a scalar.
    splat: u32,
    /// Assigning by an operator.
    assigned: u32,
    /// Building a matrix from its elements.
    matrices: u32,
    /// Three or more of them nested.
    matrices_nested: u32,
    /// Building one through a name `alias` declares before the function.
    aliased: u32,
    /// Through one declared after it.
    aliased_after: u32,
    /// Reading constants of nested structs at module scope.
    seen_through: u32,
    /// With an override of five products or more, the module's own tree at least as tall as
    /// the products naga's expression of six operands builds.
    overrides: u32,
    /// Whose functions' tree needs more than 2 levels of the scan's count.
    refused_below: u32,
    /// Whose deepest expression is more than its declarations, so that its own count is the
    /// expression's limit.
    expression_decides: u32,
}

impl Reached {
    /// Counts what `draw` reached.
    fn read(&mut self, draw: &LawDraw) {
        let (body, expression) = (draw.body, draw.expression);
        tally(&mut self.indices, expression.indices > 0);
        tally(&mut self.nested, expression.indices > 1);
        tally(&mut self.words, expression.has(Drew::Word));
        tally(&mut self.chained, draw.chained);
        tally(&mut self.templated, expression.has(Drew::Template));
        tally(
            &mut self.loaded,
            body.has(Drew::Load) || draw.assigned || draw.products > 0,
        );
        tally(&mut self.copied, body.has(Drew::Copy));
        tally(&mut self.splat, body.has(Drew::Splat));
        tally(&mut self.assigned, draw.assigned);
        tally(&mut self.matrices, body.matrices > 0);
        tally(&mut self.matrices_nested, body.matrices >= 3);
        let aliased = body.has(Drew::Alias);
        tally(&mut self.aliased, aliased && !draw.aliases_after);
        tally(&mut self.aliased_after, aliased && draw.aliases_after);
        tally(&mut self.seen_through, draw.nesting > 1);
        tally(&mut self.overrides, draw.overrides >= 5);
        tally(
            &mut self.refused_below,
            draw.height
                .tallest_expression()
                .saturating_sub(draw.height.values().max(2))
                > 2,
        );
        tally(
            &mut self.expression_decides,
            draw.counted
                .is_ok_and(|counted| counted.expression > counted.declared),
        );
    }

    /// Asserts that the law reached each case it was written for.
    fn assert_reached(&self) {
        assert!(
            self.indices >= 100
                && self.nested >= 50
                && self.words >= 100
                && self.chained >= 50
                && self.templated >= 50
                && self.loaded >= 50
                && self.copied >= 50
                && self.splat >= 50
                && self.assigned >= 50
                && self.matrices >= 50
                && self.matrices_nested >= 20
                && self.aliased >= 60
                && self.aliased_after >= 60
                && self.seen_through >= 50
                && self.overrides >= 19
                && self.refused_below >= 100
                && self.expression_decides >= 147,
            "reached: {} with an index, {} nested, {} with a word naga reads, \
             {} with a let reading another, {} with a < after such a word, \
             {} reading a variable, {} a constant, {} a splat, {} \
             assigning by an operator, {} a matrix built from its elements, \
             {} three or more, {} through an alias before the function, {} after it, \
             {} a module-scope read of nested structs, {} an override of five products or \
             more, {} refused under the depth naga's tree needs, {} whose deepest expression \
             decides its own count",
            self.indices,
            self.nested,
            self.words,
            self.chained,
            self.templated,
            self.loaded,
            self.copied,
            self.splat,
            self.assigned,
            self.matrices,
            self.matrices_nested,
            self.aliased,
            self.aliased_after,
            self.seen_through,
            self.overrides,
            self.refused_below,
            self.expression_decides
        );
    }
}

/// Constants of `nesting` structs nested in each other, the last read by a module-scope
/// initializer (none at 0).
fn nested_structs(nesting: usize) -> String {
    let mut globals = String::new();
    for (previous, level) in (1..=nesting).enumerate() {
        let (field, value) = if previous == 0 {
            ("u32".to_owned(), "1u".to_owned())
        } else {
            (format!("S{previous}"), format!("c{previous}"))
        };
        writeln!(
            globals,
            "struct S{level} {{ s: {field} }}\nconst c{level} = S{level}({value});"
        )
        .expect("written");
    }
    if nesting > 0 {
        writeln!(globals, "var<private> g = array(c{nesting});").expect("written");
    }
    globals
}

/// The law of the chains against naga itself (findings C4b-07 and C4b-39 of the fourth deep review
/// of the WGSL proof suite): for every chain drawn (links of `else if`, `else` blocks holding the
/// next `if`, conditions and bodies with short-circuits, ending in nothing, an empty block or a
/// block holding a short-circuit), accepted at the least depth the scan accepts it at, naga's
/// longest chain is at most a quarter of that depth, the first `if` and one for each `else` block
/// written, counted as drawn, apart from the scan and the oracle; the oracle's bound,
/// `chain_bound`, is that same bound on these sources, which hold no other `else`. Seeded, each
/// family counted, and the bound reached exactly by some. Planted, a scan allowing a link a level
/// fails it.
#[test]
fn never_measures_a_chain_past_its_source_s_bound() {
    let mut choices = Choices(0x9e37_79b9_7f4a_7c15);
    let (mut linked, mut blocked, mut short, mut reached) = (0_u32, 0_u32, 0_u32, 0_u32);
    let mut failures = Vec::new();
    for _ in 0..300_u32 {
        let Drawn {
            chain,
            links,
            blocks,
            short: ends_short,
        } = drawn_chain(&mut choices);
        short += u32::from(ends_short);
        linked += u32::from(links > 0);
        blocked += u32::from(blocks > 0);
        let source = format!("fn f(p: bool, q: bool) {{ {chain} }}");
        let Some(levels) =
            (1..=64_u32).find(|&levels| counted(&source, levels, Breadth::MOST).is_ok())
        else {
            failures.push(format!("refused at 64 levels: {source:?}"));
            continue;
        };
        let depth = Depth::at_most(levels).expect("a depth");
        let bound = levels / 4 + 1 + blocks;
        match crate::height::naga_held_within(&source, depth, Breadth::MOST) {
            Ok((height, _)) if height.if_chain() > bound => failures.push(format!(
                "a chain of {} past {bound} at {levels} levels: {source:?}",
                height.if_chain()
            )),
            Ok((height, _)) => reached += u32::from(height.if_chain() == bound),
            Err(invalid) => failures.push(format!("{invalid}: {source:?}")),
        }
        if crate::fuzzing::chain_bound(&source, depth) != bound {
            failures.push(format!("the oracle's bound is not {bound}: {source:?}"));
        }
    }
    assert!(
        linked >= 100 && blocked >= 100 && short >= 50 && reached >= 50,
        "reached: {linked} with a link, {blocked} with a block, {short} ending in a \
         short-circuit, {reached} at the bound"
    );
    let shown: Vec<&String> = failures.iter().take(3).collect();
    assert_eq!(
        failures.len(),
        0,
        "{} failures, the first: {shown:#?}",
        failures.len()
    );
}

/// A source of the naga-height law: `declared` at module scope after a storage binding, then
/// a function of the words its expressions read, holding an array, a reference to it, a
/// variable `v`, `lets` and returning `expression`; [`LAW_ALIASES`] before `declared`, or
/// after the function where `aliases_after`.
fn law_source(declared: &str, lets: &str, expression: &str, aliases_after: bool) -> String {
    let (before, after) = if aliases_after {
        ("", LAW_ALIASES)
    } else {
        (LAW_ALIASES, "")
    };
    format!(
        "{STORAGE}{before}{declared}\
         fn f(\u{2118}: u32, e\u{301}: u32, a\u{203f}b: u32, x: u32) -> u32 {{\n\
         var l: array<u32, 4>;\nlet p = &l;\nvar v = 1u;\n{lets}return {expression};\n}}\n{after}"
    )
}

/// The names of matrix types the laws' sources declare with `alias`, `N` naming `M` before
/// `M` is declared: naga resolves both to the matrix (finding M1 of the fifth deep review of the
/// WGSL proof suite).
const LAW_ALIASES: &str = "alias N = M;\nalias M = mat2x2f;\n";

/// A chain of `if` along `else` branches [`drawn_chain`] draws, and what it holds.
struct Drawn {
    /// The chain, a statement of a function taking `p` and `q`, both `bool`.
    chain: String,
    /// Its links of `else if`.
    links: u32,
    /// Its `else` blocks.
    blocks: u32,
    /// Whether it ends in an `else` block holding a short-circuit.
    short: bool,
}

/// A chain of `if` along `else` branches in each form naga's tree does not tell apart: links
/// of `else if`, an `if` alone in an `else` block, and a short-circuit.
fn drawn_chain(choices: &mut Choices) -> Drawn {
    let conditions = ["p", "q", "p && q", "!p || q", "(p)"];
    let bodies = ["", "let t = p && q;"];
    let mut blocks = 0_u32;
    let ending = match choices.below(3) {
        0 => "",
        1 => {
            blocks = blocks.saturating_add(1);
            "else { }"
        }
        _ => {
            blocks = blocks.saturating_add(1);
            "else { let t = p && q; }"
        }
    };
    let mut chain = format!(
        "if {} {{ {} }} {ending}",
        choices.of(&conditions),
        choices.of(&bodies)
    );
    let mut links = 0_u32;
    for _ in 0..choices.below(12) {
        let head = format!(
            "if {} {{ {} }}",
            choices.of(&conditions),
            choices.of(&bodies)
        );
        chain = if choices.below(2) == 0 {
            links = links.saturating_add(1);
            format!("{head} else {chain}")
        } else {
            blocks = blocks.saturating_add(1);
            format!("{head} else {{ {chain} }}")
        };
    }
    Drawn {
        chain,
        links,
        blocks,
        short: ending.contains("&&"),
    }
}

#[test]
fn counts_a_matrix_built_by_elements_as_the_column_level_naga_builds() {
    // The targeted review of the fixes of the fourth deep review of the WGSL proof suite found that
    // naga 30.0.2 lowers a matrix built from its elements to a matrix of column vectors (its
    // `front/wgsl/lower/construction.rs`), a level no token pays for. The scan counts a matrix
    // type's word as one level more, its bracket on top; every other word, and a word that only
    // starts like a matrix type, counts none.
    let expression = |written: &str| {
        counted(
            &format!("fn f(x: f32) {{ let m = {written}; }}"),
            Depth::MOST.levels(),
            Breadth::MOST,
        )
        .map(|counted| counted.expression)
    };
    for (written, expected) in [
        ("mat2x2(x, x, x, x)", 2),
        ("mat3x4f(x, x, x, x, x, x, x, x, x, x, x, x)", 2),
        ("mat4x4h(x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x)", 2),
        ("mat2x3(x, x, x, x, x, x)", 2),
        // A template list's `<` and `>` count a level each, as everywhere.
        ("mat2x2<f32>(x, x, x, x)", 4),
        ("vec2(x, x)", 1),
        ("material(x)", 1),
        ("mat2x2a(x)", 1),
        ("mat5x5(x)", 1),
        // One size out of the range alone, at each side and each edge, is no matrix either.
        ("mat2x5(x)", 1),
        ("mat5x2(x)", 1),
        ("mat1x2(x)", 1),
        ("mat4x1(x)", 1),
        ("mat2x2fh(x)", 1),
        ("mat2x(x)", 1),
    ] {
        assert_eq!(expression(written), Ok(expected), "{written}");
    }
}

#[test]
fn gathers_the_names_aliases_declare_only_within_the_breadth() {
    // The first light review of the fixes of the fifth deep review of the WGSL proof suite: the
    // pass gathering the names `alias` declares read the whole source before any limit, so that
    // a source of aliases far past its breadth filled a set the breadth refused it before. It
    // stops where the breadth refuses: 64 tokens of the module, so the 65th, the `alias` of the
    // 17th declaration (four tokens each: `alias`, its name, `f32` and `;`, the `=` read as no
    // token), at byte 262 (ten lines of 16 bytes and six of 17); the names of the first 16
    // gathered, and the scan refusing there.
    let mut source = String::new();
    for index in 0..10_000_u32 {
        writeln!(source, "alias a{index} = f32;").expect("written");
    }
    let breadth = Breadth::at_most(64).expect("a breadth");
    let refused = Deep {
        construct: Construct::Tokens,
        limit: 64,
        at: 262,
    };
    let names: Vec<String> = (0..16_u32).map(|index| format!("a{index}")).collect();
    assert_eq!(
        super::gathered(&source, breadth),
        super::Gathered {
            aliases: names.iter().map(String::as_str).collect(),
            read: 65,
            refused: Some(refused),
        }
    );
    assert_eq!(
        counted(&source, Depth::MOST.levels(), breadth),
        Err(refused)
    );
}

#[test]
fn counts_a_name_alias_declares_as_a_matrix_type_s_word() {
    // Finding M1 of the fifth deep review of the WGSL proof suite: naga 30.0.2 resolves a
    // name `alias` declares to its type, and builds the column level under a matrix built from
    // its elements whatever spells it. Every name `alias` declares counts as a matrix type's
    // word, whatever it names, declared before its use or after it, or naming another alias;
    // a word that is no alias's name, or only near one, counts none. Each use stands in
    // parentheses, three levels with the word's, so that it is deeper than any declaration
    // (the name and the type it names, two at most).
    let expression = |source: &str| {
        counted(source, Depth::MOST.levels(), Breadth::MOST).map(|counted| counted.expression)
    };
    for (source, expected) in [
        ("fn f(x: f32) { let m = (mat2x2(x, x, x, x)); }", 3),
        (
            "alias M = mat2x2f;\nfn f(x: f32) { let m = (M(x, x, x, x)); }",
            3,
        ),
        (
            "fn f(x: f32) { let m = (M(x, x, x, x)); }\nalias M = mat2x2f;",
            3,
        ),
        (
            "alias N = M;\nalias M = mat2x2f;\nfn f(x: f32) { let m = (N(x, x, x, x)); }",
            3,
        ),
        ("alias U = u32;\nfn f(x: u32) { let m = (U(x)); }", 3),
        ("fn f(x: f32) { let m = (M(x, x, x, x)); }", 2),
        (
            "alias M = mat2x2f;\nfn f(x: f32) { let m = (Ma(x, x, x, x)); }",
            2,
        ),
        (
            "alias M = mat2x2f;\nfn f(x: f32) { let alias_m = x; let m = (alias_m(x)); }",
            2,
        ),
    ] {
        assert_eq!(expression(source), Ok(expected), "{source}");
    }
}

#[test]
fn gives_validation_s_verdict_on_every_source_the_laws_draw_and_the_corpus() {
    // Finding C4b-14 of the fourth deep review of the WGSL proof suite: measuring naga's tree
    // of a source gives the verdict validating it gives, refusals compared whole, over the
    // sources both height laws draw, every fixture, each construct at its default limit and
    // a few sources naga cannot parse, at three limits each.
    let mut sources: Vec<String> = [
        include_str!("../tests/fixtures/chains.wgsl"),
        include_str!("../tests/fixtures/endless.wgsl"),
        include_str!("../tests/fixtures/invalid.wgsl"),
        include_str!("../tests/fixtures/let-chain.wgsl"),
        include_str!("../tests/fixtures/matrix-elements.wgsl"),
        include_str!("../tests/fixtures/nested-index.wgsl"),
        include_str!("../tests/fixtures/valid.wgsl"),
        include_str!("../tests/fixtures/xid-word.wgsl"),
        "",
        "fn f( {",
        "fn f() -> u32 { return 1u",
    ]
    .iter()
    .map(|&source| source.to_owned())
    .collect();
    sources.extend(
        crate::tests::at_the_limit()
            .into_iter()
            .map(|(_, source)| source),
    );
    let mut choices = Choices(0x6a09_e667_f3bc_c908);
    for drawn in 0..200_u32 {
        let budget = 1 + choices.below(12);
        let written = lowered_expression(&mut choices, budget, &[], &mut Lowered::default());
        let expression = spaced(&mut choices, &written);
        sources.push(law_source(
            "const w = vec4(vec3(vec2(1, 2), 3), 4);\n",
            "",
            &expression,
            drawn % 2 == 1,
        ));
        let chain = drawn_chain(&mut choices).chain;
        sources.push(format!("fn f(p: bool, q: bool) {{ {chain} }}"));
    }
    let limits = [
        (
            Depth::at_most(1).expect("a depth"),
            Breadth::at_most(8).expect("a breadth"),
        ),
        (Depth::at_most(8).expect("a depth"), Breadth::DEFAULT),
        (Depth::DEFAULT, Breadth::DEFAULT),
    ];
    let mut stages = Vec::new();
    for source in &sources {
        for (depth, breadth) in limits {
            let verdict = crate::validate_within(source, depth, breadth);
            let measured = crate::naga_height_within(source, depth, breadth).map(drop);
            assert_eq!(measured, verdict, "{source:?} at {}", depth.levels());
            let stage = verdict.err().map(|invalid| invalid.stage());
            if !stages.contains(&stage) {
                stages.push(stage);
            }
        }
    }
    // Each verdict reached: accepted, and refused by depth, breadth, parse and validation.
    let missing: Vec<_> = [
        None,
        Some(Stage::Depth),
        Some(Stage::Breadth),
        Some(Stage::Parse),
        Some(Stage::Validation),
    ]
    .into_iter()
    .filter(|stage| !stages.contains(stage))
    .collect();
    assert_eq!(missing, [], "verdicts never given, of {stages:?}");
}
