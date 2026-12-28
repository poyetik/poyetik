//! The split boxes gate: every box type the audio library ships is written as its
//! configuration and its state (`audio_core::Split`), never on the box traits directly
//! (`spec/engine-design.md`, decision 14; #12 step 28).
//!
//! A body of `Split` is lent its configuration shared and its state exclusive, so a value a box
//! changes after it is built can only live in its state: the borrow checker holds what the bodies
//! are lent, the configuration's `Sync` bound refuses a cell, the library's `forbid(unsafe_code)`
//! keeps a `static mut` from use, and this gate refuses an atomic type, which `Sync` admits
//! (`audio_core::split`'s doc). A box type implementing `Object` or `Driven` on itself would hold
//! its whole self mutable, and the guarantee would erode one box at a time; this gate keeps every
//! box of the library's sources on `Split`. A test's fake box (a unit test file, `*_tests.rs`, or a
//! crate's `tests/`) is not read: its whole self is its state.
//!
//! A box's state is written by one field list (`audio_core::box_state!`), so that no field
//! is missing from its bytes: `audio_core::state::StateFields` is sealed by a hidden trait
//! the macro alone implements, and this gate refuses an impl of either written by hand in
//! the library's sources, which the seal cannot refuse in a crate that names its path.

use crate::{
    constructors::{closes_angle, first_outside},
    rust_source::{RustSource, Token, TokenKind},
    steps::{Failure, step_verdict},
    workspace::{CrateRole, crate_source_of},
};

/// The box traits a box type must not implement on itself: the bodies the plan calls.
const BOX_TRAITS: [&str; 2] = ["Object", "Driven"];

/// The impls of [`BOX_TRAITS`] the library's sources hold that are no box type, each the
/// file holding it, the trait it implements and the first word of its self type: the box
/// behind a pointer and the blanket body of a box without parameters (`audio-core`'s
/// `object.rs`, `Box` and `T`), an instance with its box type (`Typed`), the parts of a
/// split box (`split.rs`, `Parts`, both traits) and the plan's dispatch over the built-in
/// boxes (`audio-boxes`, `BuiltIn`). Each lends its calls to a box that is held by this gate
/// where it is written. A row no impl uses is refused: it would let through a type of its
/// name, and it shows a source the gate did not read.
const DISPATCH: [(&str, &str, &str); 6] = [
    ("crates/audio-core/src/object.rs", "Object", "Box"),
    ("crates/audio-core/src/object.rs", "Driven", "T"),
    ("crates/audio-core/src/object.rs", "Object", "Typed"),
    ("crates/audio-core/src/split.rs", "Object", "Parts"),
    ("crates/audio-core/src/split.rs", "Driven", "Parts"),
    ("crates/audio-boxes/src/lib.rs", "Object", "BuiltIn"),
];

/// The atomic types of `core::sync::atomic`, the values changed through a shared reference
/// that the `Sync` bound of a box's configuration admits: none is named in the library's
/// sources, so that every value a box changes is in its state. The cells, which `Sync`
/// refuses, need no row, nor `static mut`, which `forbid(unsafe_code)` keeps from use.
const ATOMICS: [&str; 12] = [
    "AtomicBool",
    "AtomicI8",
    "AtomicI16",
    "AtomicI32",
    "AtomicI64",
    "AtomicIsize",
    "AtomicPtr",
    "AtomicU8",
    "AtomicU16",
    "AtomicU32",
    "AtomicU64",
    "AtomicUsize",
];

/// The traits of a box's state the macro alone implements: the record and its seal.
const STATE_TRAITS: [&str; 2] = ["StateFields", "StateSeal"];

/// The file of `audio_core::box_state!`, whose impls of [`STATE_TRAITS`] are on a macro's
/// state (`$name`): the only impls of them the gate accepts, each of which it must read.
const STATE_HOME: &str = "crates/audio-core/src/state.rs";

/// Whether `path`, a tracked file, is a source of a crate of the audio library
/// ([`CrateRole::Library`]): a Rust file below its `src/`, not a unit test file.
fn library_source(path: &str) -> bool {
    crate_source_of(path, &[CrateRole::Library])
}

/// The trait an impl names: a word, or a macro's fragment (`$t`), which the gate cannot read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trait<'source> {
    /// The trait's own name, the last word of its path.
    Named(&'source str),
    /// The name of the macro fragment standing for the trait's last word, without its `$`.
    Fragment(&'source str),
}

/// The trait an impl's header `header` (the tokens between `impl` and its body) implements,
/// with its self type, or none for an inherent impl: the last word of the path before `for`,
/// outside the impl's generic parameters (a return type's `->` among them closes none), a
/// fragment when a `$` comes right before it, and the tokens after `for`.
fn implemented(header: &[Token]) -> Option<(Trait<'_>, &[Token])> {
    let at = first_outside(header, 0, &|token| token.is_ident("for"))?;
    let mut angles = 0_usize;
    let mut name = None;
    for (index, token) in header.get(..at)?.iter().enumerate() {
        if token.is_punct('<') {
            angles = angles.saturating_add(1);
        } else if closes_angle(header, index) {
            angles = angles.saturating_sub(1);
        } else if angles == 0 && token.kind == TokenKind::Ident {
            let fragment = index
                .checked_sub(1)
                .and_then(|before| header.get(before))
                .is_some_and(|before| before.is_punct('$'));
            let text = token.text.as_str();
            name = Some(if fragment {
                Trait::Fragment(text)
            } else {
                Trait::Named(text)
            });
        }
    }
    Some((name?, header.get(at.saturating_add(1)..)?))
}

/// Which rows of [`DISPATCH`] and which of the macro's impls of [`STATE_TRAITS`] the
/// sources read use, each once seen.
#[derive(Debug)]
struct Seen {
    /// The rows of [`DISPATCH`] an impl uses.
    dispatch: [bool; DISPATCH.len()],
    /// The impls of [`STATE_TRAITS`] on a macro's state in [`STATE_HOME`].
    states: [bool; STATE_TRAITS.len()],
}

/// The problem of an impl of the state trait `name`, row `state` of [`STATE_TRAITS`], on
/// `self_type` at `line` of `source`, if any: only a macro's state (`$name`) in
/// [`STATE_HOME`] is accepted, and marked in `seen`.
fn state_impl(
    source: &RustSource,
    (state, name): (usize, &str),
    self_type: &[Token],
    line: usize,
    seen: &mut Seen,
) -> Option<String> {
    let on_macro_state = self_type.first().is_some_and(|first| first.is_punct('$'));
    if source.path() == STATE_HOME && on_macro_state {
        if let Some(mark) = seen.states.get_mut(state) {
            *mark = true;
        }
        return None;
    }
    Some(format!(
        "{}:{line}: `{name}` implemented by hand: write the state with \
         `audio_core::box_state!`, its one field list, so that no field is missing from its \
         bytes (spec/engine-design.md, decision 14)",
        source.path()
    ))
}

/// What `source` holds against the rules: each impl of a box trait whose self type is not a
/// reviewed dispatch of [`DISPATCH`], and each impl of [`STATE_TRAITS`] but the macro's, by
/// its line; an impl the source ends inside, before its body, has a header that runs to the
/// end, and is read so. What the source's impls use is marked in `seen`.
fn held(source: &RustSource, seen: &mut Seen) -> Vec<String> {
    let tokens = &source.tokens;
    let mut problems = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        if token.kind == TokenKind::Ident && ATOMICS.contains(&token.text.as_str()) {
            problems.push(format!(
                "{}:{}: `{}`, a value changed through a shared reference, which the `Sync` \
                 bound of a box's configuration admits: keep every value a box changes in its \
                 state (`audio_core::Split::State`, spec/engine-design.md, decision 14)",
                source.path(),
                token.line,
                token.text
            ));
            continue;
        }
        if !token.is_ident("impl") {
            continue;
        }
        let from = at.saturating_add(1);
        let end = first_outside(tokens, from, &|next| next.opens('{') || next.is_punct(';'))
            .unwrap_or(tokens.len());
        let Some((named, self_type)) = tokens.get(from..end).and_then(implemented) else {
            continue;
        };
        let name = match named {
            Trait::Named(name) => name,
            Trait::Fragment(fragment) => {
                problems.push(format!(
                    "{}:{}: an impl of the macro fragment `${fragment}`, a trait the gate \
                     cannot read: name the trait in the macro, so that a box trait \
                     implemented on a box type is seen (spec/engine-design.md, decision 14)",
                    source.path(),
                    token.line
                ));
                continue;
            }
        };
        if let Some(state) = STATE_TRAITS.iter().position(|state| *state == name) {
            problems.extend(state_impl(
                source,
                (state, name),
                self_type,
                token.line,
                seen,
            ));
            continue;
        }
        if !BOX_TRAITS.contains(&name) {
            continue;
        }
        let Some(word) = self_type
            .first()
            .filter(|first| first.kind == TokenKind::Ident)
            .map(|first| first.text.as_str())
        else {
            problems.push(format!(
                "{}:{}: `{name}` implemented on a self type that does not open with a word (a \
                 macro's `$name`, a reference, a tuple, a qualified path), which the gate cannot \
                 read: implement `audio_core::Split` on the box type instead, or name a \
                 reviewed dispatch type (`split_boxes::DISPATCH`)",
                source.path(),
                token.line
            ));
            continue;
        };
        let row = DISPATCH.iter().position(|(path, trait_name, kind)| {
            *path == source.path() && *trait_name == name && *kind == word
        });
        if let Some(mark) = row.and_then(|row| seen.dispatch.get_mut(row)) {
            *mark = true;
            continue;
        }
        problems.push(undispatched(source.path(), token.line, name, word));
    }
    problems
}

/// The problem of `name` implemented on `word` in the file at `path`, at `line`, where no row
/// of [`DISPATCH`] reviews that impl: a reviewed dispatch type of another file only, one of
/// this file for another trait, or no reviewed dispatch type at all.
fn undispatched(path: &str, line: usize, name: &str, word: &str) -> String {
    // A dispatch type of another file only: a row in this file, for another trait, makes
    // it this file's type, implementing a trait no row reviews.
    let mut homes = DISPATCH
        .iter()
        .filter(|(_, _, kind)| *kind == word)
        .map(|(file, _, _)| *file);
    let home = homes.clone().next();
    match home {
        Some(file) if homes.all(|other| other != path) => format!(
            "{path}:{line}: `{name}` implemented on `{word}`, a reviewed dispatch type of `{file}`, \
             outside that file: move the impl back, or review its row in \
             `split_boxes::DISPATCH`"
        ),
        Some(_) => format!(
            "{path}:{line}: `{name}` implemented on `{word}`, a reviewed dispatch type of this file \
             for another trait: review its dispatch of `{name}` in \
             `split_boxes::DISPATCH`, or write a box type as its parts \
             (`audio_core::Split`), so that only its state changes after it is built \
             (spec/engine-design.md, decision 14)"
        ),
        None => format!(
            "{path}:{line}: `{name}` implemented on `{word}`, no reviewed dispatch type: write a box \
             type as its parts (`audio_core::Split`), so that only its state changes after \
             it is built (spec/engine-design.md, decision 14), or review a dispatch impl in \
             `split_boxes::DISPATCH`"
        ),
    }
}

/// Checks that no source of the audio library implements `Object` or `Driven` on a box type
/// itself, nor a box's state by hand, nor names an atomic type.
///
/// Every box type it ships is written as its parts (`audio_core::Split`), which
/// `audio_core::Parts` turns into the box the plan calls, and every state by its field list
/// (`audio_core::box_state!`): an impl of `StateFields` or of its seal, `StateSeal`, is
/// accepted only on a macro's state (`$name`) in `STATE_HOME`, the macro's own file, each
/// of which the gate must read. No word of `ATOMICS` is named anywhere in them: an atomic
/// changes through the shared reference a box's configuration is lent, which `Sync` admits.
///
/// The sources are those of the crates holding [`CrateRole::Library`], below their `src/`,
/// unit test files (`*_tests.rs`) apart, as a crate's `tests/`: a test's fake box is not a
/// box the library ships. An impl is read from its tokens: the trait is the last word of
/// the path before `for`, outside the impl's generic parameters, and the self type's first
/// word is compared with the reviewed dispatch impls of `DISPATCH`, each in its own file and
/// for its own trait, every row of which an impl must use, so that a row gone stale or a
/// source left unread is refused. Each refusal says what the gate read: a self type that
/// does not open with a word (a macro's `$name`, a reference, a tuple, a qualified path),
/// which it cannot read; a reviewed dispatch type outside its file; or any other word. An
/// impl whose trait is a macro's fragment (`impl $t<f32, 4> for Osc`) is refused too, which
/// it cannot read.
///
/// Not seen: a trait renamed on import (`use audio_core::Object as Body`), which only a
/// deliberate evasion writes and which cannot change what the engine computes; a box type
/// outside the library's crates (a third party's, #36), which the contract's laws hold; the
/// generic `core::sync::atomic::Atomic<T>`, which `ATOMICS` does not list, unstable on the
/// pinned toolchain, Rust 1.99.1 (feature `generic_atomic`, E0658), so that no stable build
/// names it; a toolchain update that stabilizes it adds it to `ATOMICS`.
///
/// # Errors
///
/// Returns each impl of a box trait on a box type, each impl of a state's trait written by
/// hand, each atomic type named and each impl of a macro fragment's trait, with its file and
/// line, each reviewed dispatch row no impl uses, each of the macro's impls not read, or why
/// a source does not lex.
pub fn split_boxes_gate(sources: &[(String, String)]) -> Result<(), Failure> {
    let mut problems = Vec::new();
    let mut seen = Seen {
        dispatch: [false; DISPATCH.len()],
        states: [false; STATE_TRAITS.len()],
    };
    for (path, text) in sources.iter().filter(|(path, _)| library_source(path)) {
        problems.extend(held(&RustSource::parse(path, text)?, &mut seen));
    }
    for ((path, name, kind), _) in DISPATCH.iter().zip(seen.dispatch).filter(|(_, used)| !used) {
        problems.push(format!(
            "{path}: no impl of `{name}` on `{kind}`: its reviewed dispatch row is stale, or \
             the source was not read"
        ));
    }
    for (name, _) in STATE_TRAITS
        .iter()
        .zip(seen.states)
        .filter(|(_, seen)| !seen)
    {
        problems.push(format!(
            "{STATE_HOME}: no impl of `{name}` on a macro's state (`audio_core::box_state!`): \
             the macro's impl was not read"
        ));
    }
    step_verdict(problems)
}

#[cfg(test)]
#[path = "split_boxes_tests.rs"]
mod tests;
