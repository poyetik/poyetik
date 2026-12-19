//! Tests of the fuzz targets' oracle: each verdict reached through fakes of naga's two calls,
//! asserted whole, the limits derived from an input's length and bytes at their edges, and the
//! real calls on sources whose verdict is known.

use core::cell::RefCell;

use super::{Broken, Held, Past, chain_bound, else_blocks, holds_with, validate_holds};
use crate::{Breadth, Depth, Invalid};

/// The largest limits the target derives, as `validate_holds` passes them.
const LARGEST: (u32, u32) = (64, 4_096);

/// A refusal of the real `validate`, for the fakes to return.
fn refusal() -> Invalid {
    crate::validate("fn f( {").expect_err("a parse error")
}

/// What a run of [`holds_with`] called its fakes with: the sources `validate` read, and the
/// limits naga's measure was given, each as its levels and tokens.
#[derive(Debug, Default)]
struct Calls {
    /// Each source `validate` was called on.
    validated: RefCell<Vec<String>>,
    /// The depth and breadth of each measure.
    measured: RefCell<Vec<(u32, u32)>>,
}

/// [`holds_with`] over `data` at `largest`, `validate` answering `at_defaults` and the measure
/// `measure`, with the calls it made.
fn run(
    data: &[u8],
    largest: (u32, u32),
    at_defaults: &Result<(), Invalid>,
    measure: &Result<(Result<(), Past>, u32), Invalid>,
) -> (Result<Held, Broken>, Calls) {
    let calls = Calls::default();
    let verdict = holds_with(
        data,
        largest,
        |source| {
            calls.validated.borrow_mut().push(source.to_owned());
            at_defaults.clone()
        },
        |_, depth: Depth, breadth: Breadth| {
            calls
                .measured
                .borrow_mut()
                .push((depth.levels(), breadth.tokens()));
            measure.clone()
        },
    );
    (verdict, calls)
}

#[test]
fn holds_where_naga_s_tree_is_within_the_depth_and_the_defaults_accept() {
    // "abc": a depth of 3 % 64 + 1 = 4, a breadth of (97 + 98 + 99) % 4,096 + 1 = 295.
    let (verdict, calls) = run(b"abc", LARGEST, &Ok(()), &Ok((Ok(()), 2)));
    assert_eq!(
        verdict,
        Ok(Held::Measured),
        "held, and the longest chain allowed"
    );
    assert_eq!(
        *calls.validated.borrow(),
        ["abc"],
        "validated at the defaults"
    );
    assert_eq!(
        *calls.measured.borrow(),
        [(4, 295)],
        "measured within the limits derived"
    );
}

#[test]
fn breaks_where_the_defaults_refuse_what_smaller_limits_accept() {
    let (verdict, _) = run(b"abc", LARGEST, &Err(refusal()), &Ok((Ok(()), 0)));
    assert_eq!(verdict, Err(Broken::RefusedAtDefaults(refusal())));
}

#[test]
fn breaks_where_naga_s_tree_is_past_the_scan_s_counts() {
    let past = Past::Functions {
        height: 6,
        bound: 5,
    };
    let (verdict, _) = run(b"abc", LARGEST, &Ok(()), &Ok((Err(past), 0)));
    assert_eq!(verdict, Err(Broken::Taller(past)));
}

#[test]
fn breaks_where_a_chain_of_if_is_longer_than_the_depth_allows() {
    // A depth of 4 and no `else`: a quarter of it as links and the first `if`, 2; 2 holds
    // (above), 3 breaks.
    let (verdict, _) = run(b"abc", LARGEST, &Ok(()), &Ok((Ok(()), 3)));
    assert_eq!(
        verdict,
        Err(Broken::Longer {
            if_chain: 3,
            bound: 2
        })
    );
}

#[test]
fn says_nothing_of_a_source_refused_within_the_limits() {
    // Refused within the limits, whatever the defaults say: no verdict.
    for at_defaults in [Ok(()), Err(refusal())] {
        let (verdict, calls) = run(b"abc", LARGEST, &at_defaults, &Err(refusal()));
        assert_eq!(verdict, Ok(Held::Refused), "{at_defaults:?}");
        assert_eq!(calls.measured.borrow().len(), 1, "measured once");
    }
}

#[test]
fn reads_nothing_of_an_input_that_is_not_utf_8() {
    let (verdict, calls) = run(
        &[0x61, 0xff],
        LARGEST,
        &Err(refusal()),
        &Ok((
            Err(Past::Functions {
                height: 99,
                bound: 1,
            }),
            999,
        )),
    );
    assert_eq!(verdict, Ok(Held::NotText));
    assert_eq!(calls.validated.borrow().len(), 0, "never validated");
    assert_eq!(calls.measured.borrow().len(), 0, "never measured");
}

#[test]
fn derives_the_least_limits_from_a_length_and_a_sum_their_largest_divides() {
    // 64 bytes of `@` (64): a length of 64 and a sum of 4,096, each a multiple of its
    // largest, so the least limits, 1 and 1.
    let data = [b'@'; 64];
    let (_, calls) = run(&data, LARGEST, &Ok(()), &Ok((Ok(()), 0)));
    assert_eq!(*calls.measured.borrow(), [(1, 1)]);
}

#[test]
fn derives_the_breadth_from_a_sum_that_wraps() {
    // 33,818,641 bytes of DEL (127): a sum of 4,294,967,407, past u32::MAX by 112, which
    // wraps to 111, so a breadth of 112 (a sum held at u32::MAX would give 4,096); a length
    // of 33,818,641 = 64 × 528,416 + 17, so a depth of 18.
    let data = vec![0x7f_u8; 33_818_641];
    let (_, calls) = run(&data, LARGEST, &Ok(()), &Ok((Ok(()), 0)));
    assert_eq!(*calls.measured.borrow(), [(18, 112)]);
}

#[test]
fn tries_no_limits_where_none_is_derived() {
    // A largest of 0 derives no limit, and a limit past what the type allows is none: the
    // defaults are still validated, nothing is measured.
    assert_eq!(
        Depth::MOST.levels(),
        16_384,
        "the depth the input is sized from"
    );
    let past = Depth::MOST.levels() + 1;
    for largest in [(0, 4_096), (64, 0), (past, 4_096)] {
        let data = vec![b' '; usize::try_from(past - 1).expect("a length")];
        let (verdict, calls) = run(
            &data,
            largest,
            &Err(refusal()),
            &Ok((
                Err(Past::Functions {
                    height: 99,
                    bound: 1,
                }),
                999,
            )),
        );
        assert_eq!(verdict, Ok(Held::Unlimited), "{largest:?}");
        assert_eq!(calls.validated.borrow().len(), 1, "{largest:?}: validated");
        assert_eq!(
            calls.measured.borrow().len(),
            0,
            "{largest:?}: never measured"
        );
    }
}

#[test]
fn holds_through_naga_on_sources_within_their_bound() {
    // Through the real calls: an empty input, a shader, and a chain of `let`s each a product of the
    // one before (the light review of the fixes of the fourth deep review of the WGSL proof suite:
    // 2 tall, as naga's writers read a name).
    let lets = "fn f(x: u32) -> u32 { let a = x * x; let b = a * a; let c = b * b; return c; }";
    for source in ["", "@compute @workgroup_size(1) fn main() { }", lets] {
        assert_eq!(
            validate_holds(source.as_bytes()),
            Ok(Held::Measured),
            "{source}"
        );
    }
    // What it could not measure, said: bytes that are not UTF-8, and a source naga refuses.
    assert_eq!(validate_holds(&[0x61, 0xff]), Ok(Held::NotText));
    assert_eq!(validate_holds(b"fn"), Ok(Held::Refused));
    // At a depth of 1 (a largest of 1), and a breadth of the bytes' sum and one: held, with no
    // chain of `if`.
    let measured = RefCell::new(Vec::new());
    assert_eq!(
        holds_with(
            lets.as_bytes(),
            (1, Breadth::MOST.tokens()),
            crate::validate,
            |source, depth, breadth| {
                let height = crate::height::naga_held_within(source, depth, breadth)
                    .map(|(height, held)| (held, height.if_chain()));
                measured.borrow_mut().push(height.clone());
                height
            }
        ),
        Ok(Held::Measured),
        "at a depth of 1"
    );
    assert_eq!(
        *measured.borrow(),
        [Ok((Ok(()), 0))],
        "measured, not refused"
    );
}

#[test]
fn says_what_broke_in_words() {
    assert_eq!(
        Broken::Taller(Past::Functions {
            height: 6,
            bound: 5
        })
        .to_string(),
        "naga's tree of a function's expressions, 6 tall, past the 5 the source's counts allow"
    );
    assert_eq!(
        Broken::Longer {
            if_chain: 130,
            bound: 129
        }
        .to_string(),
        "a chain of 130 if past the 129 its depth allows"
    );
    assert_eq!(
        Broken::RefusedAtDefaults(refusal()).to_string(),
        format!(
            "accepted within smaller limits, refused at the defaults: {}",
            refusal()
        )
    );
}

#[test]
fn counts_each_else_that_opens_no_link() {
    // An `else` before the word `if`, past ASCII blanks, is a link; every other is a block,
    // where naga reads one or not, so that the count is never less than naga's.
    for (source, blocks) in [
        ("if a { } else if b { }", 0_u32),
        ("if a { } else\n\t if b { }", 0),
        ("if a { } else { }", 1),
        ("if a { } else{ if b { } }", 1),
        ("if a { } else ifx { }", 1),
        ("if a { } else if_b { }", 1),
        ("if a { } else /* */ if b { }", 1),
        ("if a { } else\u{b}if b { }", 1),
        ("let elsewhere = 1; // else", 2),
        ("else", 1),
        ("", 0),
    ] {
        assert_eq!(else_blocks(source), blocks, "{source:?}");
    }
}

#[test]
fn bounds_a_source_s_chain_by_its_else_blocks_at_most_as_the_depth() {
    // The depth's links, the first `if`, and one `if` a block, at most the depth's bound.
    let depth = |levels| Depth::at_most(levels).expect("a depth");
    for (source, levels, bound) in [
        ("", 1_u32, 1_u32),
        ("", 4, 2),
        ("", 7, 2),
        ("", 8, 3),
        ("else else", 8, 5),
        ("else if", 64, 17),
    ] {
        assert_eq!(
            chain_bound(source, depth(levels)),
            bound,
            "{source:?} at {levels}"
        );
    }
    // 125 blocks and the innermost: 126, the most; one more counts nothing.
    for (blocks, bound) in [(125_usize, 127_u32), (126, 128), (127, 128), (400, 128)] {
        let source = "else { ".repeat(blocks);
        assert_eq!(chain_bound(&source, depth(4)), bound, "{blocks} blocks");
        assert!(
            bound <= crate::tests::if_chain_within(depth(4)),
            "within the depth's bound"
        );
    }
}

#[test]
fn refuses_a_chain_its_derived_depth_does_not_pay_for() {
    // 68 bytes: a depth of 68 % 64 + 1 = 5, which pays for one link of `else if`; the source holds
    // three. The scan refuses it, so the oracle measures nothing; a scan allowing a link a level
    // would accept it, and the oracle, its bound 5 / 4 + 1 and no `else` block, 2, breaks on naga's
    // chain of 4 (finding C4b-39 of the fourth deep review of the WGSL proof suite, planted).
    let source = "fn f(p: bool) { if p { } else if p { } else if p { } else if p { } }";
    let data = format!("{source}{}", " ".repeat(68 - source.len()));
    assert_eq!(validate_holds(data.as_bytes()), Ok(Held::Refused));
}

#[test]
fn measures_the_seeds_written_for_the_validate_target() {
    // The targeted review of the fixes of the fourth deep review of the WGSL proof suite
    // found the seeds read by the binary alone: each is measured by the target's oracle, and
    // the chains seed holds each form of chain it names, its chain of `if` and its `else`
    // blocks derived by hand: 5 `if` (`if p`, `else if q`, `if p && q` and `if p || q` each
    // in an `else` block, and the short-circuit of the innermost, which naga lowers to an
    // `if`); 6 `else` read as blocks, the 3 of its code and the 3 words `else` of its leading
    // comment, which `else_blocks`, reading the text alone, counts too.
    let chains = include_str!("../tests/fixtures/chains.wgsl");
    for (name, seed) in [
        ("chains.wgsl", chains),
        (
            "let-chain.wgsl",
            include_str!("../tests/fixtures/let-chain.wgsl"),
        ),
        (
            "nested-index.wgsl",
            include_str!("../tests/fixtures/nested-index.wgsl"),
        ),
        (
            "xid-word.wgsl",
            include_str!("../tests/fixtures/xid-word.wgsl"),
        ),
        (
            "matrix-elements.wgsl",
            include_str!("../tests/fixtures/matrix-elements.wgsl"),
        ),
        ("valid.wgsl", include_str!("../tests/fixtures/valid.wgsl")),
    ] {
        assert_eq!(
            validate_holds(seed.as_bytes()),
            Ok(Held::Measured),
            "{name}"
        );
    }
    assert_eq!(
        (
            crate::naga_height(chains).map(crate::NagaHeight::if_chain),
            else_blocks(chains)
        ),
        (Ok(5), 6),
        "the chains seed's chain of `if` and its `else` blocks"
    );
}
