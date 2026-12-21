//! The split boxes gate: every box type the audio library ships is written as its
//! configuration and its state (`audio_core::Split`), never on the box traits directly
//! (`spec/engine-design.md`, decision 14; #12 step 28).
//!
//! A body of `Split` is lent its configuration shared and its state exclusive, so a value a
//! box changes after it is built can only live in its state: the borrow checker holds it,
//! for every box that is written so. A box type implementing `Object` or `Driven` on itself
//! would hold its whole self mutable, and the guarantee would erode one box at a time; this
//! gate keeps every box of the library's sources on `Split`. A test's fake box (a unit test
//! file, `*_tests.rs`, or a crate's `tests/`) is not read: its whole self is its state.

use crate::{
    constructors::first_outside,
    rust_source::{RustSource, Token, TokenKind},
    steps::{Failure, step_verdict},
    workspace::{CrateRole, RUST_CRATES},
};

/// The box traits a box type must not implement on itself: the bodies the plan calls.
const BOX_TRAITS: [&str; 2] = ["Object", "Driven"];

/// The impls of [`BOX_TRAITS`] the library's sources hold that are no box type, each the
/// file holding it and the first word of its self type: the box behind a pointer and the
/// blanket body of a box without parameters (`audio-core`'s `object.rs`, `Box` and `T`),
/// an instance with its box type (`Typed`), the parts of a split box (`split.rs`, `Parts`)
/// and the plan's dispatch over the built-in boxes (`audio-boxes`, `BuiltIn`). Each lends
/// its calls to a box that is held by this gate where it is written. An entry no impl uses
/// any more lets through only a type of its name in its own file: kept by review.
const DISPATCH: [(&str, &str); 5] = [
    ("crates/audio-core/src/object.rs", "Box"),
    ("crates/audio-core/src/object.rs", "T"),
    ("crates/audio-core/src/object.rs", "Typed"),
    ("crates/audio-core/src/split.rs", "Parts"),
    ("crates/audio-boxes/src/lib.rs", "BuiltIn"),
];

/// Whether `path`, a tracked file, is a source of a crate of the audio library
/// ([`CrateRole::Library`]): a Rust file below its `src/`, not a unit test file.
fn library_source(path: &str) -> bool {
    RUST_CRATES
        .iter()
        .filter(|krate| krate.roles.contains(&CrateRole::Library))
        .filter_map(|krate| krate.holds(path))
        .any(|inner| {
            inner.starts_with("src/")
                && std::path::Path::new(inner)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
                && !inner.ends_with("_tests.rs")
        })
}

/// The trait an impl's header `header` (the tokens between `impl` and its body) implements,
/// with its self type, or none for an inherent impl: the last word of the path before `for`,
/// outside the impl's generic parameters, and the tokens after `for`.
fn implemented(header: &[Token]) -> Option<(&str, &[Token])> {
    let at = first_outside(header, 0, &|token| token.is_ident("for"))?;
    let mut angles = 0_usize;
    let mut name = None;
    for token in header.get(..at)? {
        if token.is_punct('<') {
            angles = angles.saturating_add(1);
        } else if token.is_punct('>') {
            angles = angles.saturating_sub(1);
        } else if angles == 0 && token.kind == TokenKind::Ident {
            name = Some(token.text.as_str());
        }
    }
    Some((name?, header.get(at.saturating_add(1)..)?))
}

/// What `source` holds against the rule: each impl of a box trait whose self type is not a
/// reviewed dispatch of [`DISPATCH`], by its line; an impl the source ends inside, before
/// its body, has a header that runs to the end, and is read so.
fn held(source: &RustSource) -> Vec<String> {
    let tokens = &source.tokens;
    let mut problems = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        if !token.is_ident("impl") {
            continue;
        }
        let from = at.saturating_add(1);
        let end = first_outside(tokens, from, &|next| next.opens('{') || next.is_punct(';'))
            .unwrap_or(tokens.len());
        let Some((name, self_type)) = tokens.get(from..end).and_then(implemented) else {
            continue;
        };
        if !BOX_TRAITS.contains(&name) {
            continue;
        }
        let first = self_type
            .first()
            .filter(|first| first.kind == TokenKind::Ident)
            .map(|first| first.text.as_str());
        let reviewed = DISPATCH
            .iter()
            .any(|(path, kind)| *path == source.path() && Some(*kind) == first);
        if !reviewed {
            problems.push(format!(
                "{}:{}: `{name}` implemented on a box type itself: write it as its parts \
                 (`audio_core::Split`), so that only its state changes after it is built \
                 (spec/engine-design.md, decision 14)",
                source.path(),
                token.line
            ));
        }
    }
    problems
}

/// Checks that no source of the audio library implements `Object` or `Driven` on a box type
/// itself.
///
/// Every box type it ships is written as its parts (`audio_core::Split`), which
/// `audio_core::Parts` turns into the box the plan calls.
///
/// The sources are those of the crates holding [`CrateRole::Library`], below their `src/`,
/// unit test files (`*_tests.rs`) apart, as a crate's `tests/`: a test's fake box is not a
/// box the library ships. An impl is read from its tokens: the trait is the last word of
/// the path before `for`, outside the impl's generic parameters, and the self type's first
/// word is compared with the reviewed dispatch impls of `DISPATCH`, each in its own file;
/// an impl whose self type does not open with a word (a macro's `$name`) is refused.
///
/// Not seen: a trait renamed on import (`use audio_core::Object as Body`), which only a
/// deliberate evasion writes and which cannot change what the engine computes; a box type
/// outside the library's crates (a third party's, #36), which the contract's laws hold.
///
/// # Errors
///
/// Returns each impl of a box trait on a box type, with its file and line, or why a source
/// does not lex.
pub fn split_boxes_gate(sources: &[(String, String)]) -> Result<(), Failure> {
    let mut problems = Vec::new();
    for (path, text) in sources.iter().filter(|(path, _)| library_source(path)) {
        problems.extend(held(&RustSource::parse(path, text)?));
    }
    step_verdict(problems)
}

#[cfg(test)]
#[path = "split_boxes_tests.rs"]
mod tests;
