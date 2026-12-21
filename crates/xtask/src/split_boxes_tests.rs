//! Tests of the split boxes gate.

use super::{DISPATCH, split_boxes_gate};
use crate::steps::Failure;

/// The reviewed dispatch impls, each in its own file, as the library writes them: the
/// sources every verdict below is given beside its fixture.
fn dispatch() -> Vec<(String, String)> {
    vec![
        (
            "crates/audio-core/src/object.rs".to_owned(),
            "impl<S: Sample, const N: usize, T: Object<S, N> + ?Sized> Object<S, N> for Box<T> {}\n\
             impl<S: Sample, const N: usize, T: Object<S, N>> Driven<S, N, 0> for T {}\n\
             impl<S: Sample, const N: usize, I: Object<S, N>, const K: usize> Object<S, N> \
             for Typed<I, K> {}\n"
                .to_owned(),
        ),
        (
            "crates/audio-core/src/split.rs".to_owned(),
            "impl<T: Split<S, N>, S: Sample, const N: usize> Object<S, N> for Parts<T, S, N> {}\n"
                .to_owned(),
        ),
        (
            "crates/audio-boxes/src/lib.rs".to_owned(),
            "impl<S: Sample, const N: usize> Object<S, N> for BuiltIn<S, N> {}\n".to_owned(),
        ),
    ]
}

/// The gate's verdict on the dispatch impls and `fixture`, one source at `path`.
fn verdict_with(path: &str, fixture: &str) -> Result<(), Failure> {
    let mut sources = dispatch();
    sources.push((path.to_owned(), fixture.to_owned()));
    split_boxes_gate(&sources)
}

/// The problem of `name` implemented on a box type, at `line` of `path`.
fn on_itself(path: &str, line: usize, name: &str) -> String {
    format!(
        "{path}:{line}: `{name}` implemented on a box type itself: write it as its parts \
         (`audio_core::Split`), so that only its state changes after it is built \
         (spec/engine-design.md, decision 14)"
    )
}

/// The path of a box crate's source the fixtures are written in.
const BOX_SOURCE: &str = "crates/audio-boxes/src/osc.rs";

#[test]
fn accepts_the_library_with_its_boxes_written_as_their_parts() {
    assert_eq!(split_boxes_gate(&dispatch()), Ok(()));
    for fixture in [
        // A box written as its parts, and the traits it may implement on itself.
        "impl<S: Sample, const N: usize> Split<S, N> for Osc {}\n\
         impl<S: Sample, const N: usize> SplitDriven<S, N, 1> for Osc {}\n\
         impl Create<1> for Osc {}\n\
         impl fmt::Debug for Osc {}\n\
         impl Osc { fn of() {} }\n",
        // `for` in a bound of the impl's generics (a higher-ranked one) is not its `for`.
        "impl<F: for<'a> Fn(&'a u8)> Split<f32, 4> for Wrapped<F> {}\n",
        // A word `Object` that is not the trait an impl implements.
        "impl<T: Object<S, N>> Split<S, N> for Holder<T> {}\n\
         impl Holder<Object> {}\n",
    ] {
        assert_eq!(verdict_with(BOX_SOURCE, fixture), Ok(()), "{fixture}");
    }
}

#[test]
fn refuses_a_box_trait_implemented_on_a_box_type_in_every_spelling() {
    for (fixture, name) in [
        (
            "\nimpl<S: Sample, const N: usize> Object<S, N> for Osc {}\n",
            "Object",
        ),
        (
            "\nimpl<S: Sample, const N: usize> Driven<S, N, 1> for Osc {}\n",
            "Driven",
        ),
        (
            "\nimpl<S: Sample, const N: usize> audio_core::Object<S, N> for Osc {}\n",
            "Object",
        ),
        ("\nimpl Object<Binary64, 64> for Osc {}\n", "Object"),
        (
            "\nimpl<S> ::audio_core::Driven<S, 8, 2> for Lfo<S> {}\n",
            "Driven",
        ),
        // A macro's impl, whose self type opens with `$`.
        (
            "macro_rules! boxes { ($name:ident) => {\nimpl Object<f32, 4> for $name {}\n} }\n",
            "Object",
        ),
        // A reviewed dispatch type's name, in another file than its own.
        ("\nimpl Object<f32, 4> for Parts<A, f32, 4> {}\n", "Object"),
        // An impl the source ends inside, before its body: its header runs to the end.
        ("\nimpl Object<f32, 4> for Osc", "Object"),
    ] {
        assert_eq!(
            verdict_with(BOX_SOURCE, fixture),
            Err(Failure::from(on_itself(BOX_SOURCE, 2, name))),
            "{fixture}"
        );
    }
}

#[test]
fn reads_every_source_of_the_library_and_none_of_its_tests() {
    let fixture = "\nimpl Object<f32, 4> for Fake {}\n";
    let library = [
        "crates/audio-core/src/plan.rs",
        "crates/audio-boxes/src/dac.rs",
        "crates/audio-patch/src/lib.rs",
        "crates/audio-hash/src/lib.rs",
    ];
    for path in library {
        assert_eq!(
            verdict_with(path, fixture),
            Err(Failure::from(on_itself(path, 2, "Object"))),
            "{path}"
        );
    }
    for path in [
        "crates/audio-core/src/plan_tests.rs",
        "crates/audio-testkit/src/laws.rs",
        "crates/audio-core/tests/laws.rs",
        "crates/audio-boxes/benches/boxes.rs",
        "crates/audio-cli/src/lib.rs",
        "crates/audio-boxes/src/notes.md",
        "crates/audio-core-x/src/lib.rs",
    ] {
        assert_eq!(verdict_with(path, fixture), Ok(()), "{path}");
    }
}

#[test]
fn reports_every_impl_on_a_box_type_with_its_line() {
    let mut sources = dispatch();
    sources.push((
        BOX_SOURCE.to_owned(),
        "impl Object<f32, 4> for A {}\n\nimpl Driven<f32, 4, 1> for A {}\n".to_owned(),
    ));
    assert_eq!(
        split_boxes_gate(&sources),
        Err(Failure {
            summary: "2 problems, listed above".to_owned(),
            details: vec![
                on_itself(BOX_SOURCE, 1, "Object"),
                on_itself(BOX_SOURCE, 3, "Driven")
            ],
            usage: false,
        })
    );
}

#[test]
fn reads_each_impl_up_to_its_own_body_or_semicolon() {
    // An inherent impl, then an `impl Trait` type ended by `;`, each with no `for` of its
    // own before the box trait's impl that follows: read past its end, either would take
    // that impl's `for` and be reported at its own line.
    let fixture = "impl Osc { fn of() {} }\n\
                   type Body = impl Object<f32, 4>;\n\
                   impl Object<f32, 4> for A {}\n";
    assert_eq!(
        verdict_with(BOX_SOURCE, fixture),
        Err(Failure::from(on_itself(BOX_SOURCE, 3, "Object")))
    );
}

#[test]
fn accepts_the_library_whatever_dispatch_impls_it_holds() {
    for (path, kind) in DISPATCH {
        let sources: Vec<(String, String)> = dispatch()
            .into_iter()
            .filter(|(file, _)| file != path)
            .collect();
        assert_eq!(split_boxes_gate(&sources), Ok(()), "{path} {kind}");
    }
    assert_eq!(split_boxes_gate(&[]), Ok(()), "no source of the library");
}

#[test]
fn refuses_a_source_that_does_not_lex() {
    assert_eq!(
        verdict_with(BOX_SOURCE, "impl Object for {"),
        Err(Failure::from(format!(
            "{BOX_SOURCE}:1: does not lex as Rust (cannot parse string into token stream): \
             the gates read the tokens of every Rust source"
        )))
    );
}
