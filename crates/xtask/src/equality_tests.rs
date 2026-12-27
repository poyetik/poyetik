//! Tests of the gates of equality over raw floats and of names two crates export.

use crate::tests::parsed;
use crate::{Failure, exported_names_gate, float_equality_gate};

/// A file of audio-core's code.
const CODE: &str = "crates/audio-core/src/a.rs";

/// What the float equality gate says of `problems`.
fn floats_refused(problems: &[&str]) -> Result<(), Failure> {
    crate::steps::verdict(
        "no type derives an equality over raw floats unless reviewed",
        problems.iter().map(|&problem| problem.to_owned()).collect(),
    )
}

/// The float equality gate over one file of audio-core's code, `text`, with `reviewed`.
fn floats(text: &str, reviewed: &str) -> Result<(), Failure> {
    float_equality_gate(&parsed(&[(CODE.to_owned(), text.to_owned())]), reviewed)
}

/// The refusal of the type `name` at `line` of [`CODE`].
fn unreviewed(line: usize, name: &str) -> String {
    format!(
        "{CODE}:{line}: {name} derives PartialEq over raw floats, an IEEE equality (-0 equal to \
         +0, a NaN unequal to itself) the float_cmp lint cannot see: compare its floats by \
         their bits, or review it in float-equality-reviewed.txt with why"
    )
}

#[test]
fn refuses_every_form_of_an_equality_derived_over_raw_floats() {
    for (text, line, name, what) in [
        (
            "#[derive(PartialEq)]\nstruct A { x: f64 }\n",
            2,
            "A",
            "a struct",
        ),
        (
            "#[derive(Debug, PartialEq)]\npub struct A(f32);\n",
            2,
            "A",
            "a tuple struct",
        ),
        (
            "#[derive(PartialEq)]\npub(crate) enum A { B { x: f64 } }\n",
            2,
            "A",
            "an enum",
        ),
        (
            "#[derive(PartialEq)]\nunion A { x: f32, y: u32 }\n",
            2,
            "A",
            "a union",
        ),
        (
            "#[derive(PartialEq)]\nstruct A { x: [f64; 2] }\n",
            2,
            "A",
            "in an array",
        ),
        (
            "#[derive(PartialEq)]\nstruct A { x: Vec<f32> }\n",
            2,
            "A",
            "in a vector",
        ),
        (
            "#[derive(PartialEq)]\nstruct A { x: (u8, f64) }\n",
            2,
            "A",
            "in a tuple",
        ),
        (
            "#[derive(PartialEq)]\n/// A doc.\n#[repr(C)]\nstruct A { x: f64 }\n",
            4,
            "A",
            "beside a doc comment and another attribute",
        ),
        (
            "#[cfg_attr(test, derive(PartialEq))]\nstruct A { x: f64 }\n",
            2,
            "A",
            "through a conditional attribute",
        ),
        (
            "#[derive(core::cmp::PartialEq)]\nstruct A { x: f64 }\n",
            2,
            "A",
            "by its path",
        ),
        (
            "mod m {\n#[derive(PartialEq)]\nstruct A { x: f64 }\n}\n",
            3,
            "A",
            "in a module",
        ),
        (
            "#[derive(PartialEq)]\nstruct A<T> where T: Copy { x: T, y: f64 }\n",
            2,
            "A",
            "generic",
        ),
    ] {
        assert_eq!(
            floats(text, ""),
            floats_refused(&[&unreviewed(line, name)]),
            "{what}"
        );
    }
}

#[test]
fn accepts_what_derives_no_equality_over_raw_floats() {
    for (text, what) in [
        ("#[derive(PartialEq)]\nstruct A { x: u64 }\n", "no float"),
        ("#[derive(Debug)]\nstruct A { x: f64 }\n", "no equality"),
        ("#[derive(PartialEq)]\nstruct A;\n", "a unit struct"),
        (
            "#[derive(PartialEq)]\nstruct A { x: u8 }\nstruct B { y: f64 }\n",
            "the next type's float",
        ),
        ("#[derive(PartialEq)]\nfn f() -> f64 { 0.0 }\n", "no type"),
        (
            "// #[derive(PartialEq)]\nstruct A { x: f64 }\n",
            "a comment",
        ),
        (
            "/// #[derive(PartialEq)]\nstruct A { x: f64 }\n",
            "a doc comment",
        ),
        (
            "#[derive(PartialEq)]\nstruct A { f64_count: u8 }\n",
            "a name holding the word",
        ),
        (
            "m! [PartialEq]\nstruct A { x: f64 }\n",
            "a macro's brackets naming the word",
        ),
        (
            "#[derive(PartialEq)]\nm [x]\nstruct A { x: f64 }\n",
            "an attribute of something else, a struct after it",
        ),
        (
            "#[derive(PartialEq)]\n# struct A { x: f64 }\n",
            "a `#` opening no attribute, which the compiler refuses: no type read",
        ),
    ] {
        assert_eq!(floats(text, ""), Ok(()), "{what}");
    }
    // Test code and code outside the workspace's crates are not read.
    let text = "#[derive(PartialEq)]\nstruct A { x: f64 }\n";
    for path in [
        "crates/audio-core/src/a_tests.rs",
        "crates/audio-core/tests/a.rs",
        "crates/xtask/tests/fixtures/workspace/crates/audio-core/lib.rs",
        "elsewhere/a.rs",
    ] {
        assert_eq!(
            float_equality_gate(&parsed(&[(path.to_owned(), text.to_owned())]), ""),
            Ok(()),
            "{path}"
        );
    }
}

#[test]
fn reads_its_register_only_as_it_is_written() {
    let text = "#[derive(PartialEq)]\nstruct A { x: f64 }\n#[derive(PartialEq)]\nstruct B(f32);\n";
    let both = format!("# Reviewed.\n\n{CODE}: A -- why A\n{CODE}: B -- why B\n");
    assert_eq!(
        floats(text, &both),
        Ok(()),
        "both reviewed, a comment and a blank line apart"
    );
    assert_eq!(
        floats(text, &format!("{CODE}: A -- why A\n")),
        floats_refused(&[&unreviewed(4, "B")]),
        "one left"
    );
    let register = crate::FLOAT_EQUALITY_REVIEWED;
    for (line, problem, what) in [
        (
            format!("{CODE}: C -- why C"),
            format!(
                "{register}:5: reviews {CODE}: C, which derives no PartialEq over raw floats: remove the review"
            ),
            "a stale review",
        ),
        (
            format!("{CODE}: C"),
            format!("{register}:5: not `path: Type -- reason`"),
            "no reason's separator",
        ),
        (
            "crates/audio-core/src/b.rs: A -- why".to_owned(),
            format!(
                "{register}:5: reviews crates/audio-core/src/b.rs: A, which derives no PartialEq over raw floats: remove the review"
            ),
            "another file",
        ),
    ] {
        assert_eq!(
            floats(text, &format!("{both}{line}\n")),
            floats_refused(&[&problem]),
            "{what}"
        );
    }
    assert_eq!(
        floats(text, &format!("{CODE}: A -- \n{CODE}: B -- why B\n")),
        floats_refused(&[
            &format!("{register}:1: not `path: Type -- reason`"),
            &unreviewed(2, "A"),
        ]),
        "an empty reason"
    );
    // The same type written twice in one file is one review.
    assert_eq!(
        floats(
            &format!("{text}mod m {{\n#[derive(PartialEq)]\nstruct A {{ y: f64 }}\n}}\n"),
            &both
        ),
        Ok(()),
        "one review per path and name"
    );
}

/// What the exported names gate says of `problems`.
fn names_refused(problems: &[&str]) -> Result<(), Failure> {
    crate::steps::verdict(
        "no two crates of the audio library export one name",
        problems.iter().map(|&problem| problem.to_owned()).collect(),
    )
}

/// The roots of every crate of the audio library, empty, with `core` and `host` the roots
/// of audio-core and audio-host.
fn roots(core: &str, host: &str) -> Vec<(String, String)> {
    crate::RUST_CRATES
        .iter()
        .filter(|krate| krate.roles.contains(&crate::CrateRole::Library))
        .map(|krate| {
            let text = match krate.name {
                "audio-core" => core,
                "audio-host" => host,
                _ => "",
            };
            (format!("{}/src/lib.rs", krate.dir), text.to_owned())
        })
        .collect()
}

/// The exported names gate over [`roots`].
fn names(core: &str, host: &str) -> Result<(), Failure> {
    exported_names_gate(&parsed(&roots(core, host)), &crate::SHARED_NAMES_REVIEWED)
}

/// The refusal of `name`, exported by audio-core and audio-host.
fn shared(name: &str) -> String {
    format!(
        "`{name}` is exported by audio-core and audio-host: one name, two meanings in a user's \
         code; rename one, or review it in SHARED_NAMES_REVIEWED with why"
    )
}

#[test]
fn refuses_a_name_two_crates_of_the_audio_library_export() {
    for (core, host, name, what) in [
        (
            "pub struct Instance;",
            "pub struct Instance;",
            "Instance",
            "two types",
        ),
        (
            "pub trait Instance {}",
            "pub fn Instance() {}",
            "Instance",
            "a trait and a function",
        ),
        (
            "pub const fn run() {}",
            "pub fn run() {}",
            "run",
            "a const fn",
        ),
        (
            "pub unsafe fn run() {}",
            "pub extern \"C\" fn run() {}",
            "run",
            "qualified functions",
        ),
        (
            "pub const RATE: u32 = 1;",
            "pub static RATE: u32 = 1;",
            "RATE",
            "a constant and a static",
        ),
        ("pub mod host;", "pub enum host {}", "host", "a module"),
        (
            "pub use crate::a::Instance;",
            "pub struct Instance;",
            "Instance",
            "a re-export",
        ),
        (
            "pub use crate::a::{b::C, Instance};",
            "pub type Instance = u8;",
            "Instance",
            "in a group",
        ),
        (
            "pub use crate::a::Engine as Instance;",
            "pub union Instance { x: u8 }",
            "Instance",
            "an alias",
        ),
        (
            "pub extern crate alloc;",
            "pub struct alloc;",
            "alloc",
            "an extern crate",
        ),
        (
            "pub extern crate alloc as Instance;",
            "pub struct Instance;",
            "Instance",
            "an extern crate aliased",
        ),
    ] {
        assert_eq!(names(core, host), names_refused(&[&shared(name)]), "{what}");
    }
}

/// Finding C16 of the deep review of catch-up run 10: the forms of export the gate read wrongly
/// or not at all, each read as the name it exports.
#[test]
fn refuses_a_name_two_crates_export_through_self_static_mut_unsafe_trait_or_a_macro() {
    for (core, host, name, what) in [
        (
            "pub use crate::a::{self, B};",
            "pub mod a;",
            "a",
            "a module re-exported as `self` in a group",
        ),
        (
            "pub use crate::x::{a::{self, B}};",
            "pub mod a;",
            "a",
            "`self` in a nested group",
        ),
        (
            "pub use crate::a::{b::{C}, self};",
            "pub mod a;",
            "a",
            "`self` after a nested group, which the walk back steps over",
        ),
        (
            "pub use crate::{a::{self, B}, c};",
            "pub mod a;",
            "a",
            "`self` in a group nested in another",
        ),
        (
            "pub use crate::x::a::{self as m};",
            "pub mod m;",
            "m",
            "`self` aliased",
        ),
        (
            "pub static mut RATE: u32 = 1;",
            "pub const RATE: u32 = 1;",
            "RATE",
            "a mutable static",
        ),
        (
            "pub unsafe trait Instance {}",
            "pub struct Instance;",
            "Instance",
            "an unsafe trait",
        ),
        (
            "#[macro_export]\nmacro_rules! param { () => {}; }",
            "pub fn param() {}",
            "param",
            "an exported macro and a function: one table for every name (maintainer, run 10's \
             report, decision 3)",
        ),
    ] {
        assert_eq!(names(core, host), names_refused(&[&shared(name)]), "{what}");
    }
}

/// Finding C16-a of the deep review of catch-up run 10: a macro a library crate exports at its
/// root, `#[macro_export]` in any of its sources but test code, is read as the crate's name.
#[test]
fn reads_the_macros_a_library_crate_exports_from_any_of_its_sources() {
    let with = |core_extra: (&str, &str), host_extra: (&str, &str)| {
        let mut sources = roots("", "");
        sources.push((core_extra.0.to_owned(), core_extra.1.to_owned()));
        sources.push((host_extra.0.to_owned(), host_extra.1.to_owned()));
        exported_names_gate(&parsed(&sources), &crate::SHARED_NAMES_REVIEWED)
    };
    let exported = "#[macro_export]\nmacro_rules! param { () => {}; }";
    assert_eq!(
        with(
            ("crates/audio-core/src/object.rs", exported),
            ("crates/audio-host/src/run.rs", exported)
        ),
        names_refused(&[&shared("param")]),
        "the same macro exported from a module of each crate"
    );
    for (form, what) in [
        (
            "mod m {\n    #[macro_export]\n    macro_rules! param { () => {}; }\n}",
            "inside a module, which the attribute still exports at the root",
        ),
        (
            "#[macro_export(local_inner_macros)]\nmacro_rules! param { () => {}; }",
            "the attribute with its arguments",
        ),
        (
            "#[macro_export]\n/// A doc.\n#[doc(hidden)]\nmacro_rules! param { () => {}; }",
            "a doc comment and an attribute between",
        ),
    ] {
        assert_eq!(
            with(
                ("crates/audio-core/src/object.rs", form),
                ("crates/audio-host/src/run.rs", exported)
            ),
            names_refused(&[&shared("param")]),
            "{what}"
        );
    }
    assert_eq!(
        with(
            ("crates/audio-core/src/object.rs", exported),
            (
                "crates/audio-host/src/run.rs",
                "macro_rules! param { () => {}; }"
            )
        ),
        Ok(()),
        "one exported, one not"
    );
    assert_eq!(
        with(
            ("crates/audio-core/src/object.rs", exported),
            ("crates/audio-host/src/run_tests.rs", exported)
        ),
        Ok(()),
        "one in test code, which no user sees"
    );
    assert_eq!(
        with(
            (
                "crates/audio-core/src/object.rs",
                "#[macro_export]\npub fn param() {}"
            ),
            ("crates/audio-host/src/run.rs", "")
        ),
        names_refused(&[
            "crates/audio-core/src/object.rs:1: a `#[macro_export]` not followed by \
             `macro_rules! name`, whose exported name is not read"
        ]),
        "another item after the attribute"
    );
}

/// The exported names gate over the empty roots and one more source of audio-core, `text`.
fn names_with_source(text: &str) -> Result<(), Failure> {
    let mut sources = roots("", "");
    sources.push((
        "crates/audio-core/src/object.rs".to_owned(),
        text.to_owned(),
    ));
    exported_names_gate(&parsed(&sources), &crate::SHARED_NAMES_REVIEWED)
}

/// The refusal of a `#[macro_export]` at line 1 of audio-core's `object.rs` whose macro's
/// name is not read.
const MACRO_UNREAD: &str = "crates/audio-core/src/object.rs:1: a `#[macro_export]` not \
                            followed by `macro_rules! name`, whose exported name is not read";

#[test]
fn refuses_an_unsafe_before_neither_a_function_nor_a_trait() {
    // `unsafe` before a word that neither qualifies a function nor is `trait` opens no item
    // the gate reads: refused, never the word two tokens on read as the name.
    assert_eq!(
        names("pub unsafe impl Marker {}", ""),
        names_refused(&[
            "crates/audio-core/src/lib.rs:1: a `pub` whose exported name is not read: export \
             by a named item, `pub use` or `pub extern crate`"
        ]),
        "an `unsafe impl`"
    );
}

#[test]
fn refuses_a_hash_after_macro_export_that_opens_no_attribute() {
    // A `#` that opens no attribute ends the attributes after `#[macro_export]`: the macro
    // after it is not taken as the exported one.
    assert_eq!(
        names_with_source("#[macro_export]\n# x\nmacro_rules! param { () => {}; }"),
        names_refused(&[MACRO_UNREAD]),
        "a `#` before no `[`"
    );
}

#[test]
fn refuses_macro_rules_without_a_name_after_macro_export() {
    // `macro_rules!` followed by anything but an identifier names no macro.
    assert_eq!(
        names_with_source("#[macro_export]\nmacro_rules! (x) { () => {}; }"),
        names_refused(&[MACRO_UNREAD]),
        "a group where the name goes"
    );
}

#[test]
fn refuses_half_of_macro_rules_bang_before_a_name_after_macro_export() {
    // Both `macro_rules` and its `!` open the exported macro: either alone, before an
    // identifier, names no macro.
    for (text, what) in [
        (
            "#[macro_export]\nmacro_rules param name { () => {}; }",
            "`macro_rules` without its `!`",
        ),
        (
            "#[macro_export]\nmacros! param { () => {}; }",
            "a `!` after another word",
        ),
    ] {
        assert_eq!(
            names_with_source(text),
            names_refused(&[MACRO_UNREAD]),
            "{what}"
        );
    }
}

#[test]
fn accepts_names_one_crate_exports() {
    for (core, host, what) in [
        ("pub struct Instance;", "pub struct Engine;", "two names"),
        (
            "pub(crate) struct Instance;",
            "pub struct Instance;",
            "one not exported",
        ),
        ("struct Instance;", "pub struct Instance;", "one private"),
        (
            "mod m { pub struct Instance; }",
            "pub struct Instance;",
            "one in a private module",
        ),
        (
            "pub use crate::a::Instance as Engine;",
            "pub struct Instance;",
            "the name aliased",
        ),
        (
            "pub use crate::Instance as _;",
            "pub struct Instance;",
            "no name",
        ),
        ("impl A { pub fn run() {} }", "pub fn run() {}", "a method"),
        (
            "pub(crate) use crate::a::Instance;",
            "pub struct Instance;",
            "a re-export within",
        ),
        (
            "pub mod gain;\npub fn gain() {}",
            "pub struct Engine;",
            "one crate exporting a name twice, a module and a function",
        ),
        (
            "pub extern crate alloc as Engine;",
            "pub struct alloc;",
            "an extern crate aliased away",
        ),
        (
            "pub extern crate alloc as _;",
            "pub struct alloc;",
            "an extern crate with no name",
        ),
        (
            "pub use crate::a::A as _;",
            "pub use crate::b::B as _;",
            "two re-exports with no name (finding C16-b of the deep review of catch-up run 10)",
        ),
        (
            "pub const _: () = ();",
            "pub const _: () = ();",
            "two unnamed constants",
        ),
    ] {
        assert_eq!(names(core, host), Ok(()), "{what}");
    }
    assert!(crate::SHARED_NAMES_REVIEWED.is_empty(), "none reviewed");
    // A name reviewed is let through; another, not.
    let both = parsed(&roots(
        "pub struct Instance;\npub struct Engine;",
        "pub struct Instance;\npub struct Engine;",
    ));
    assert_eq!(
        exported_names_gate(&both, &[("Instance", "why")]),
        names_refused(&[&shared("Engine")]),
        "one reviewed"
    );
}

#[test]
fn refuses_what_it_cannot_read() {
    assert_eq!(
        names("pub use crate::a::*;", ""),
        names_refused(&[
            "crates/audio-core/src/lib.rs:1: a glob re-export, whose names cannot be read: name each"
        ]),
        "a glob"
    );
    // A `pub` whose name it does not read: a form it does not parse, or a file that ends
    // first (neither compiles, but a refusal, never a name read as absent).
    for (core, line, form) in [
        ("pub macro m() {}", 1_usize, "`pub macro`"),
        ("pub extern crate;", 1_usize, "`pub extern crate`"),
        (
            "pub extern type T;",
            1_usize,
            "`pub extern` before neither `crate` nor a function",
        ),
        (
            "pub struct A;\npub",
            2_usize,
            "a `pub` at the end of the file",
        ),
        ("pub fn", 1_usize, "a `pub fn` at the end of the file"),
        (
            "pub extern \"C\"",
            1_usize,
            "a `pub extern \"C\"` at the end of the file",
        ),
        (
            "pub use {self};",
            1_usize,
            "a `self` with no module before its group",
        ),
        ("pub use crate::a::self;", 1_usize, "a `self` in no group"),
    ] {
        assert_eq!(
            names(core, ""),
            names_refused(&[&format!(
                "crates/audio-core/src/lib.rs:{line}: a `pub` whose exported name is not read: \
                 export by a named item, `pub use` or `pub extern crate`"
            )]),
            "{form}"
        );
    }
    let missing: Vec<(String, String)> = roots("", "")
        .into_iter()
        .filter(|(path, _)| path != "crates/audio-host/src/lib.rs")
        .collect();
    assert_eq!(
        exported_names_gate(&parsed(&missing), &crate::SHARED_NAMES_REVIEWED),
        names_refused(&[
            "crates/audio-host/src/lib.rs: the root of audio-host, a crate of the audio library, is not among the sources read"
        ]),
        "a root not read"
    );
    assert_eq!(
        float_equality_gate(&[], "no separator"),
        floats_refused(&["float-equality-reviewed.txt:1: not `path: Type -- reason`"]),
        "a register line"
    );
    assert_eq!(
        float_equality_gate(&[], ""),
        Ok(()),
        "an empty register over no code"
    );
}
