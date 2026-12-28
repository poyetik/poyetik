//! Tests of the split boxes gate.

use super::{ATOMICS, DISPATCH, split_boxes_gate};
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
            "impl<T: Split<S, N>, S: Sample, const N: usize> Object<S, N> for Parts<T, S, N> {}\n\
             impl<T: SplitDriven<S, N, 1>, S: Sample, const N: usize> Driven<S, N, 1> \
             for Parts<T, S, N> {}\n"
                .to_owned(),
        ),
        (
            "crates/audio-boxes/src/lib.rs".to_owned(),
            "impl<S: Sample, const N: usize> Object<S, N> for BuiltIn<S, N> {}\n".to_owned(),
        ),
        (
            "crates/audio-core/src/state.rs".to_owned(),
            STATE_MACRO.to_owned(),
        ),
    ]
}

/// The impls `audio_core::box_state!` writes, as its definition spells them.
const STATE_MACRO: &str = "macro_rules! box_state {\n\
     ($name:ident) => {\n\
     impl $crate::state::__box_state::StateSeal for $name {}\n\
     impl $crate::state::StateFields for $name {}\n\
     };\n\
     }\n";

/// The problem of `name`, a state's trait, implemented by hand at `line` of `path`.
fn by_hand(path: &str, line: usize, name: &str) -> String {
    format!(
        "{path}:{line}: `{name}` implemented by hand: write the state with \
         `audio_core::box_state!`, its one field list, so that no field is missing from its \
         bytes (spec/engine-design.md, decision 14)"
    )
}

/// The problem of the macro's impl of `name` not read.
fn macro_unread(name: &str) -> String {
    format!(
        "crates/audio-core/src/state.rs: no impl of `{name}` on a macro's state \
         (`audio_core::box_state!`): the macro's impl was not read"
    )
}

/// The gate's verdict on the dispatch impls and `fixture`, one source at `path`.
fn verdict_with(path: &str, fixture: &str) -> Result<(), Failure> {
    let mut sources = dispatch();
    sources.push((path.to_owned(), fixture.to_owned()));
    split_boxes_gate(&sources)
}

/// The problem of `name` implemented on `word`, no reviewed dispatch type, at `line` of
/// `path`.
fn on_itself(path: &str, line: usize, name: &str, word: &str) -> String {
    format!(
        "{path}:{line}: `{name}` implemented on `{word}`, no reviewed dispatch type: write a box \
         type as its parts (`audio_core::Split`), so that only its state changes after it is \
         built (spec/engine-design.md, decision 14), or review a dispatch impl in \
         `split_boxes::DISPATCH`"
    )
}

/// The problem of `name` implemented on a self type the gate cannot read, at `line` of
/// `path`.
fn unread_self(path: &str, line: usize, name: &str) -> String {
    format!(
        "{path}:{line}: `{name}` implemented on a self type that does not open with a word (a \
         macro's `$name`, a reference, a tuple, a qualified path), which the gate cannot read: \
         implement `audio_core::Split` on the box type instead, or name a reviewed dispatch \
         type (`split_boxes::DISPATCH`)"
    )
}

/// The problem of `name` implemented on `word`, a reviewed dispatch type of `file`, at
/// `line` of `path`, another file.
fn outside(path: &str, line: usize, name: &str, word: &str, file: &str) -> String {
    format!(
        "{path}:{line}: `{name}` implemented on `{word}`, a reviewed dispatch type of `{file}`, \
         outside that file: move the impl back, or review its row in `split_boxes::DISPATCH`"
    )
}

/// The problem of the reviewed dispatch row of `name` on `kind` in `path` that no impl
/// uses.
fn stale(path: &str, name: &str, kind: &str) -> String {
    format!(
        "{path}: no impl of `{name}` on `{kind}`: its reviewed dispatch row is stale, or the \
         source was not read"
    )
}

/// The problem of an impl at `line` of `path` whose trait is the macro fragment `$fragment`.
fn unread(path: &str, line: usize, fragment: &str) -> String {
    format!(
        "{path}:{line}: an impl of the macro fragment `${fragment}`, a trait the gate cannot \
         read: name the trait in the macro, so that a box trait implemented on a box type is \
         seen (spec/engine-design.md, decision 14)"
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
    let object = "crates/audio-core/src/object.rs";
    let split = "crates/audio-core/src/split.rs";
    for (fixture, expected) in [
        (
            "\nimpl<S: Sample, const N: usize> Object<S, N> for Osc {}\n",
            on_itself(BOX_SOURCE, 2, "Object", "Osc"),
        ),
        (
            "\nimpl<S: Sample, const N: usize> Driven<S, N, 1> for Osc {}\n",
            on_itself(BOX_SOURCE, 2, "Driven", "Osc"),
        ),
        (
            "\nimpl<S: Sample, const N: usize> audio_core::Object<S, N> for Osc {}\n",
            on_itself(BOX_SOURCE, 2, "Object", "Osc"),
        ),
        (
            "\nimpl Object<Binary64, 64> for Osc {}\n",
            on_itself(BOX_SOURCE, 2, "Object", "Osc"),
        ),
        (
            "\nimpl<S> ::audio_core::Driven<S, 8, 2> for Lfo<S> {}\n",
            on_itself(BOX_SOURCE, 2, "Driven", "Lfo"),
        ),
        // An impl the source ends inside, before its body: its header runs to the end.
        (
            "\nimpl Object<f32, 4> for Osc",
            on_itself(BOX_SOURCE, 2, "Object", "Osc"),
        ),
        // A return type's arrow among the trait's arguments closes no angle bracket.
        (
            "\nimpl Object<fn() -> u8, 4> for Osc {}\n",
            on_itself(BOX_SOURCE, 2, "Object", "Osc"),
        ),
        // Self types that do not open with a word: a macro's, a reference, a tuple, a
        // qualified path.
        (
            "macro_rules! boxes { ($name:ident) => {\nimpl Object<f32, 4> for $name {}\n} }\n",
            unread_self(BOX_SOURCE, 2, "Object"),
        ),
        (
            "\nimpl Object<f32, 4> for &Osc {}\n",
            unread_self(BOX_SOURCE, 2, "Object"),
        ),
        (
            "\nimpl Object<f32, 4> for (A, B) {}\n",
            unread_self(BOX_SOURCE, 2, "Object"),
        ),
        (
            "\nimpl Object<f32, 4> for <A as B>::C {}\n",
            unread_self(BOX_SOURCE, 2, "Object"),
        ),
        // A reviewed dispatch type, outside its own file.
        (
            "\nimpl Object<f32, 4> for Parts<A, f32, 4> {}\n",
            outside(BOX_SOURCE, 2, "Object", "Parts", split),
        ),
        (
            "\nimpl<T: Object<f32, 4>> Driven<f32, 4, 0> for T {}\n",
            outside(BOX_SOURCE, 2, "Driven", "T", object),
        ),
    ] {
        assert_eq!(
            verdict_with(BOX_SOURCE, fixture),
            Err(Failure::from(expected)),
            "{fixture}"
        );
    }
    // A dispatch impl moved to a module of its own file.
    let moved = "crates/audio-core/src/object/boxed.rs";
    assert_eq!(
        verdict_with(moved, "\nimpl<T: ?Sized> Object<S, N> for Box<T> {}\n"),
        Err(Failure::from(outside(moved, 2, "Object", "Box", object)))
    );
    // A type no row names, in a file that holds reviewed dispatch impls.
    for file in [object, split] {
        assert_eq!(
            verdict_with(file, "\nimpl Object<f32, 4> for Fake {}\n"),
            Err(Failure::from(on_itself(file, 2, "Object", "Fake"))),
            "{file}"
        );
    }
}

#[test]
fn refuses_an_impl_whose_trait_is_a_macro_fragment() {
    for (fixture, fragment) in [
        (
            "macro_rules! boxes { ($t:path) => {\nimpl $t<f32, 4> for Osc {}\n} }\n",
            "t",
        ),
        (
            "macro_rules! boxes { ($t:ident) => {\nimpl<S> audio_core::$t for Osc<S> {}\n} }\n",
            "t",
        ),
    ] {
        assert_eq!(
            verdict_with(BOX_SOURCE, fixture),
            Err(Failure::from(unread(BOX_SOURCE, 2, fragment))),
            "{fixture}"
        );
    }
    // A trait the macro names, its path opened by `$crate` (a state's trait, in the macro's
    // own file, the one place it is accepted), and a fragment among the trait's arguments
    // are read.
    for (path, fixture) in [
        (
            "crates/audio-core/src/state.rs",
            "macro_rules! record { ($name:ident) => {\nimpl $crate::state::StateFields for $name {}\n} }\n",
        ),
        (
            BOX_SOURCE,
            "macro_rules! fields { ($integer:ty) => {\nimpl Field<$integer> for Exact {}\n} }\n",
        ),
    ] {
        assert_eq!(verdict_with(path, fixture), Ok(()), "{fixture}");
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
            Err(Failure::from(on_itself(path, 2, "Object", "Fake"))),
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
        "impl Object<f32, 4> for A {}\n\nimpl Driven<f32, 4, 1> for A {}\n\
         impl Object<f32, 4> for &A {}\nimpl Object<f32, 4> for BuiltIn<f32, 4> {}\n"
            .to_owned(),
    ));
    assert_eq!(
        split_boxes_gate(&sources),
        Err(Failure {
            summary: "4 problems, listed above".to_owned(),
            details: vec![
                on_itself(BOX_SOURCE, 1, "Object", "A"),
                on_itself(BOX_SOURCE, 3, "Driven", "A"),
                unread_self(BOX_SOURCE, 4, "Object"),
                outside(
                    BOX_SOURCE,
                    5,
                    "Object",
                    "BuiltIn",
                    "crates/audio-boxes/src/lib.rs"
                ),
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
        Err(Failure::from(on_itself(BOX_SOURCE, 3, "Object", "A")))
    );
}

#[test]
fn refuses_each_dispatch_row_no_impl_uses() {
    for (path, _, _) in DISPATCH {
        let sources: Vec<(String, String)> = dispatch()
            .into_iter()
            .filter(|(file, _)| file != path)
            .collect();
        let rows: Vec<String> = DISPATCH
            .iter()
            .filter(|(file, _, _)| file == &path)
            .map(|(file, name, kind)| stale(file, name, kind))
            .collect();
        let expected = match rows.as_slice() {
            [only] => Failure::from(only.clone()),
            _ => Failure {
                summary: format!("{} problems, listed above", rows.len()),
                details: rows.clone(),
                usage: false,
            },
        };
        assert_eq!(split_boxes_gate(&sources), Err(expected), "{path}");
    }
    assert_eq!(
        split_boxes_gate(&[]),
        Err(Failure {
            summary: "8 problems, listed above".to_owned(),
            details: vec![
                stale("crates/audio-core/src/object.rs", "Object", "Box"),
                stale("crates/audio-core/src/object.rs", "Driven", "T"),
                stale("crates/audio-core/src/object.rs", "Object", "Typed"),
                stale("crates/audio-core/src/split.rs", "Object", "Parts"),
                stale("crates/audio-core/src/split.rs", "Driven", "Parts"),
                stale("crates/audio-boxes/src/lib.rs", "Object", "BuiltIn"),
                macro_unread("StateFields"),
                macro_unread("StateSeal"),
            ],
            usage: false,
        }),
        "no source of the library read"
    );
}

#[test]
fn refuses_a_dispatch_row_whose_type_was_renamed() {
    let sources: Vec<(String, String)> = dispatch()
        .into_iter()
        .map(|(path, text)| (path, text.replace("Typed", "Tagged")))
        .collect();
    let object = "crates/audio-core/src/object.rs";
    assert_eq!(
        split_boxes_gate(&sources),
        Err(Failure {
            summary: "2 problems, listed above".to_owned(),
            details: vec![
                on_itself(object, 3, "Object", "Tagged"),
                stale(object, "Object", "Typed"),
            ],
            usage: false,
        })
    );
}

#[test]
fn refuses_a_box_trait_other_than_the_row_s_on_its_type() {
    let mut sources = dispatch();
    let object = "crates/audio-core/src/object.rs";
    for (path, text) in &mut sources {
        if path == object {
            text.push_str("impl<S: Sample, const N: usize> Object<S, N> for T {}\n");
        }
    }
    // `T` is a reviewed dispatch type of this file, for `Driven`: the message says its rows
    // review another trait, never that it is no reviewed dispatch type (finding M4 of the
    // second light review of the fixes, 2026-12-28 block 15).
    assert_eq!(
        split_boxes_gate(&sources),
        Err(Failure::from(format!(
            "{object}:4: `Object` implemented on `T`, a reviewed dispatch type of this file for \
             another trait: review its dispatch of `Object` in `split_boxes::DISPATCH`, or write \
             a box type as its parts (`audio_core::Split`), so that only its state changes after \
             it is built (spec/engine-design.md, decision 14)"
        )))
    );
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

#[test]
fn refuses_a_state_s_trait_implemented_by_hand_in_every_spelling() {
    // A state written by hand could hold a field missing from its bytes: the record and its
    // seal are the macro's alone (finding C02 of the deep review of block 8 part 1).
    for (path, fixture, name) in [
        (BOX_SOURCE, "impl StateFields for Phase {}\n", "StateFields"),
        (
            BOX_SOURCE,
            "impl audio_core::state::StateFields for Phase {}\n",
            "StateFields",
        ),
        (
            BOX_SOURCE,
            "impl<T> StateFields for Ring<T> {}\n",
            "StateFields",
        ),
        (
            BOX_SOURCE,
            "impl audio_core::state::__box_state::StateSeal for Phase {}\n",
            "StateSeal",
        ),
        // A macro's state outside the macro's own file.
        (BOX_SOURCE, "impl StateFields for $name {}\n", "StateFields"),
        // A state by hand in the macro's own file, on a named type.
        (
            "crates/audio-core/src/state.rs",
            "impl StateFields for Mine {}\n",
            "StateFields",
        ),
    ] {
        let mut sources: Vec<(String, String)> = dispatch()
            .into_iter()
            .map(|(file, text)| {
                if file == path {
                    (file, format!("{text}{fixture}"))
                } else {
                    (file, text)
                }
            })
            .collect();
        if !sources.iter().any(|(file, _)| file == path) {
            sources.push((path.to_owned(), fixture.to_owned()));
        }
        let line = if path == BOX_SOURCE {
            1
        } else {
            STATE_MACRO.lines().count() + 1
        };
        assert_eq!(
            split_boxes_gate(&sources),
            Err(Failure::from(by_hand(path, line, name))),
            "{fixture}"
        );
    }
}

#[test]
fn refuses_each_impl_of_the_macro_it_did_not_read() {
    // The macro's own impls are each read: one missing shows the gate did not read the
    // macro's file, or the macro changed.
    for (kept, lost) in [
        (
            "impl $crate::state::StateFields for $name {}\n",
            "StateSeal",
        ),
        (
            "impl $crate::state::__box_state::StateSeal for $name {}\n",
            "StateFields",
        ),
    ] {
        let sources: Vec<(String, String)> = dispatch()
            .into_iter()
            .map(|(file, text)| {
                if file == "crates/audio-core/src/state.rs" {
                    (file, kept.to_owned())
                } else {
                    (file, text)
                }
            })
            .collect();
        assert_eq!(
            split_boxes_gate(&sources),
            Err(Failure::from(macro_unread(lost))),
            "{kept}"
        );
    }
}

#[test]
fn refuses_every_atomic_type_in_the_library_s_sources() {
    // An atomic in a box's configuration changes through a shared reference, which its
    // `Sync` bound admits: each member of the family is refused, in a configuration, a
    // static or a path (finding C01 of the deep review of block 8 part 1).
    for atomic in ATOMICS {
        for fixture in [
            format!("struct Tuning {{ cached: {atomic} }}\n"),
            format!("static COUNT: core::sync::atomic::{atomic} = 0;\n"),
            format!("use core::sync::atomic::{atomic};\n"),
        ] {
            assert_eq!(
                verdict_with(BOX_SOURCE, &fixture),
                Err(Failure::from(format!(
                    "{BOX_SOURCE}:1: `{atomic}`, a value changed through a shared reference, \
                     which the `Sync` bound of a box's configuration admits: keep every value a \
                     box changes in its state (`audio_core::Split::State`, \
                     spec/engine-design.md, decision 14)"
                ))),
                "{fixture}"
            );
        }
    }
    // A word that only opens like one, and the module's name, are not refused.
    for fixture in [
        "struct Atomics;\n",
        "use core::sync::atomic;\n",
        "fn atomic_u64() {}\n",
    ] {
        assert_eq!(verdict_with(BOX_SOURCE, fixture), Ok(()), "{fixture}");
    }
    // Every atomic type of `core::sync::atomic` at this toolchain, as its documentation
    // lists them, written apart from the table.
    let listed = [
        "AtomicBool",
        "AtomicI16",
        "AtomicI32",
        "AtomicI64",
        "AtomicI8",
        "AtomicIsize",
        "AtomicPtr",
        "AtomicU16",
        "AtomicU32",
        "AtomicU64",
        "AtomicU8",
        "AtomicUsize",
    ];
    let mut table = ATOMICS.to_vec();
    table.sort_unstable();
    assert_eq!(table, listed);
}
