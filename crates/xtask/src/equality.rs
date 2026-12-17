//! Two classes of defect in the code of the workspace's crates: an equality over raw floats
//! the `float_cmp` lint cannot see ([`float_equality_gate`]), and one name exported by two
//! crates of the audio library ([`exported_names_gate`]).

use alloc::collections::{BTreeMap, BTreeSet};

use crate::{
    rust_source::{RustSource, Token, TokenKind, close_of},
    steps::{Failure, verdict},
    test_code::{in_crate, is_test_code},
    workspace::{CrateRole, RUST_CRATES},
};

/// The register of the types of the workspace's code that derive `PartialEq` over raw
/// floats, each reviewed with why its IEEE equality is right ([`float_equality_gate`]).
pub const FLOAT_EQUALITY_REVIEWED: &str = "float-equality-reviewed.txt";

/// The names two crates of the audio library may both export at their roots, each with
/// why ([`exported_names_gate`]): none.
pub const SHARED_NAMES_REVIEWED: [(&str, &str); 0] = [];

/// The words of the items a crate's root exports by name: what follows `pub`, its
/// qualifiers (`const fn`, `unsafe fn`) apart.
const ITEM_WORDS: [&str; 9] = [
    "fn", "struct", "enum", "union", "trait", "type", "const", "static", "mod",
];

/// The qualifiers a function's `fn` may follow after `pub`: `const` only when another of
/// them or `fn` follows it (`pub const NAME` is a constant), `extern` with its ABI string.
const QUALIFIERS: [&str; 4] = ["const", "unsafe", "async", "extern"];

/// How many tokens of `tokens` from `at` are qualifiers of a function ([`QUALIFIERS`]) before
/// the item's word: `const fn`, `unsafe fn`, `extern "C" fn` and their combinations, the
/// ABI string counted. A count, so that a reader skipping it always moves forward.
fn qualifiers(tokens: &[Token], at: usize) -> usize {
    let mut next = at;
    loop {
        let Some(word) = tokens.get(next) else {
            return next.saturating_sub(at);
        };
        let after = tokens.get(next.saturating_add(1));
        let qualifies = after.is_some_and(|after| {
            after.kind == TokenKind::Literal
                || after.is_ident("fn")
                || QUALIFIERS.iter().any(|follows| after.is_ident(follows))
        });
        if !(QUALIFIERS.iter().any(|qualifier| word.is_ident(qualifier)) && qualifies) {
            return next.saturating_sub(at);
        }
        next = next.saturating_add(1);
        if tokens
            .get(next)
            .is_some_and(|abi| abi.kind == TokenKind::Literal)
        {
            next = next.saturating_add(1);
        }
    }
}

/// The name of the type an attribute at `at` (its `#`) of `tokens` applies to, with its
/// line, when the attribute names `PartialEq` and the type's fields hold `f32` or `f64`.
///
/// The attribute is `#[...]`, a derive or a conditional attribute holding one, any one that
/// names `PartialEq`; the item after it and any other attribute and doc comment is a
/// `struct`, an `enum` or a `union`, `pub` or not; its fields are the first group its
/// declaration opens with `{` or `(`, which a unit struct (`;`) does not have.
fn float_type(tokens: &[Token], at: usize) -> Option<(String, usize)> {
    let opens = tokens.get(at.checked_add(1)?)?;
    if !tokens.get(at)?.is_punct('#') || !opens.opens('[') {
        return None;
    }
    let close = close_of(tokens, at.checked_add(1)?);
    let named = tokens
        .get(at..close)?
        .iter()
        .any(|token| token.is_ident("PartialEq"));
    if !named {
        return None;
    }
    let mut next = close.checked_add(1)?;
    loop {
        let token = tokens.get(next)?;
        if matches!(token.kind, TokenKind::Doc { inner: false }) {
            next = next.checked_add(1)?;
        } else if token.is_punct('#') && tokens.get(next.checked_add(1)?)?.opens('[') {
            next = close_of(tokens, next.checked_add(1)?).checked_add(1)?;
        } else if token.is_ident("pub") {
            next = next.checked_add(1)?;
            if tokens.get(next)?.opens('(') {
                next = close_of(tokens, next).checked_add(1)?;
            }
        } else {
            break;
        }
    }
    let keyword = tokens.get(next)?;
    if !["struct", "enum", "union"]
        .iter()
        .any(|word| keyword.is_ident(word))
    {
        return None;
    }
    let name = tokens.get(next.checked_add(1)?)?;
    let open = tokens
        .iter()
        .enumerate()
        .skip(next.checked_add(2)?)
        .find(|(_, token)| token.opens('{') || token.opens('(') || token.is_punct(';'))
        .filter(|(_, token)| token.kind == TokenKind::Open)
        .map(|(index, _)| index)?;
    let fields = tokens.get(open..close_of(tokens, open))?;
    fields
        .iter()
        .any(|token| token.is_ident("f32") || token.is_ident("f64"))
        .then(|| (name.text.clone(), keyword.line))
}

/// Checks that no type of the workspace's code derives `PartialEq` over raw floats unless
/// reviewed.
///
/// A derived equality compares a float field as an IEEE number, `-0` equal to `+0` and a
/// NaN unequal to itself, which the `float_cmp` lint cannot see; where two values that render
/// different bits must not be equal, a type compares its floats by their bits. Each type of
/// `sources` (the tracked Rust files; those of a crate of [`RUST_CRATES`] outside its test
/// code are read) whose attribute names `PartialEq` and whose fields name `f32` or `f64` must
/// be reviewed in `reviewed` (the register [`FLOAT_EQUALITY_REVIEWED`], lines `path: Type --
/// reason`, `#` comments and blank lines apart), and every review must name such a type.
/// A float reached through a type alias or a generic parameter is not seen: review only.
///
/// # Errors
///
/// Returns every such type not reviewed, every review of a type that is not one, and every
/// line of the register not of its form.
pub fn float_equality_gate(sources: &[RustSource], reviewed: &str) -> Result<(), Failure> {
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    for source in sources {
        if in_crate(&source.path).is_none() || is_test_code(source) {
            continue;
        }
        for at in 0..source.tokens.len() {
            if let Some((name, line)) = float_type(&source.tokens, at) {
                let _first = found
                    .entry(format!("{}: {name}", source.path))
                    .or_insert(line);
            }
        }
    }
    let mut problems = Vec::new();
    let mut reviews = BTreeSet::new();
    for (index, line) in reviewed.lines().enumerate() {
        let number = index.saturating_add(1);
        let text = line.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        // The line trimmed, a reason left empty leaves no separator: refused as no form.
        let Some((key, _reason)) = text.split_once(" -- ") else {
            problems.push(format!(
                "{FLOAT_EQUALITY_REVIEWED}:{number}: not `path: Type -- reason`"
            ));
            continue;
        };
        if !found.contains_key(key) {
            problems.push(format!(
                "{FLOAT_EQUALITY_REVIEWED}:{number}: reviews {key}, which derives no \
                 PartialEq over raw floats: remove the review"
            ));
        }
        let _new = reviews.insert(key.to_owned());
    }
    for (key, line) in &found {
        if !reviews.contains(key) {
            let (path, name) = key.split_once(": ").unwrap_or((key, ""));
            problems.push(format!(
                "{path}:{line}: {name} derives PartialEq over raw floats, an IEEE equality \
                 (-0 equal to +0, a NaN unequal to itself) the float_cmp lint cannot see: \
                 compare its floats by their bits, or review it in {FLOAT_EQUALITY_REVIEWED} \
                 with why"
            ));
        }
    }
    verdict(
        "no type derives an equality over raw floats unless reviewed",
        problems,
    )
}

/// The index of the name of the item whose first word after `pub` and its qualifiers is at
/// `at`: the word after an item word ([`ITEM_WORDS`]), after `static mut`, or after
/// `unsafe trait`; `None` when `at` opens no item.
fn item_name(tokens: &[Token], at: usize) -> Option<usize> {
    let word = tokens.get(at)?;
    let after = tokens.get(at.saturating_add(1));
    if word.is_ident("static") && after.is_some_and(|after| after.is_ident("mut")) {
        return Some(at.saturating_add(2));
    }
    if word.is_ident("unsafe") && after.is_some_and(|after| after.is_ident("trait")) {
        return Some(at.saturating_add(2));
    }
    ITEM_WORDS
        .iter()
        .any(|item| word.is_ident(item))
        .then_some(at.saturating_add(1))
}

/// The module a `self` at `index` of a `use` tree names: the identifier before the `::` that
/// precedes the innermost group holding it (`a` in `a::{self, B}`); `None` at the top level.
fn group_parent(tree: &[Token], index: usize) -> Option<&Token> {
    let mut depth = 0_usize;
    let open = (0..index).rev().find(|&at| {
        let closes = tree
            .get(at)
            .is_some_and(|token| token.kind == TokenKind::Close);
        if closes {
            depth = depth.saturating_add(1);
            return false;
        }
        let opens = tree
            .get(at)
            .is_some_and(|token| token.kind == TokenKind::Open);
        if opens {
            if depth == 0 {
                return true;
            }
            depth = depth.saturating_sub(1);
        }
        false
    })?;
    let parent = tree.get(open.checked_sub(3)?)?;
    (parent.kind == TokenKind::Ident).then_some(parent)
}

/// The names of the macros the sources of a library crate under `src` export at its root,
/// `#[macro_export] macro_rules! name` in any source but test code (`*_tests.rs`), which no
/// user sees, at any depth (the attribute exports the macro at the root wherever it is
/// declared): the attribute with or without its arguments (`local_inner_macros`), then any
/// attributes and doc comments before `macro_rules!`.
///
/// # Errors
///
/// Returns a `#[macro_export]` followed by anything but `macro_rules! name`, whose exported
/// name is not read.
fn exported_macros(path: &str, tokens: &[Token]) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        let exports = token.is_punct('#')
            && tokens
                .get(at.saturating_add(1))
                .is_some_and(|open| open.opens('['))
            && tokens
                .get(at.saturating_add(2))
                .is_some_and(|word| word.is_ident("macro_export"));
        if !exports {
            continue;
        }
        // Past the attribute's group (`#[macro_export]`, `#[macro_export(local_inner_macros)]`),
        // then past every attribute and doc comment that follows it, as `float_type` reads them.
        let mut next = close_of(tokens, at.saturating_add(1)).saturating_add(1);
        loop {
            match tokens.get(next) {
                Some(comment) if matches!(comment.kind, TokenKind::Doc { .. }) => {
                    next = next.saturating_add(1);
                }
                Some(hash)
                    if hash.is_punct('#')
                        && tokens
                            .get(next.saturating_add(1))
                            .is_some_and(|open| open.opens('[')) =>
                {
                    next = close_of(tokens, next.saturating_add(1)).saturating_add(1);
                }
                _ => break,
            }
        }
        let rules = tokens
            .get(next)
            .is_some_and(|word| word.is_ident("macro_rules"))
            && tokens
                .get(next.saturating_add(1))
                .is_some_and(|bang| bang.is_punct('!'));
        match tokens.get(next.saturating_add(2)) {
            Some(name) if rules && name.kind == TokenKind::Ident => names.push(name.text.clone()),
            _ => {
                return Err(format!(
                    "{path}:{}: a `#[macro_export]` not followed by `macro_rules! name`, whose \
                     exported name is not read",
                    token.line
                ));
            }
        }
    }
    Ok(names)
}

/// The refusal of a `pub` at `line` of `path` whose exported name [`exported_names`] does
/// not read.
fn unread(path: &str, line: usize) -> String {
    format!(
        "{path}:{line}: a `pub` whose exported name is not read: export by a named item, \
         `pub use` or `pub extern crate`"
    )
}

/// The names the root of a crate, `tokens`, exports by name: each `pub` item at its top
/// level (`pub(…)` is not exported; `static mut` and `unsafe trait` read past their second
/// word; `_` no name), each leaf a `pub use` names, or its alias (a group's `self` naming
/// the module the group follows; `as _` no name), and the crate a `pub extern crate`
/// names, or its alias.
///
/// # Errors
///
/// Returns a glob re-export (`pub use path::*`), whose names cannot be read, and a `pub` at
/// the top level followed by none of these forms or by no name (`pub macro`, a file ending
/// after `pub fn`), whose name is refused rather than read as absent.
fn exported_names(path: &str, tokens: &[Token]) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    let mut depth = 0_usize;
    let mut at = 0_usize;
    while let Some(token) = tokens.get(at) {
        match token.kind {
            TokenKind::Open => depth = depth.saturating_add(1),
            TokenKind::Close => depth = depth.saturating_sub(1),
            TokenKind::Ident
            | TokenKind::Punct { .. }
            | TokenKind::Literal
            | TokenKind::Doc { .. } => {}
        }
        let public = depth == 0
            && token.is_ident("pub")
            && !tokens
                .get(at.saturating_add(1))
                .is_some_and(|next| next.opens('('));
        if !public {
            at = at.saturating_add(1);
            continue;
        }
        let first = at.saturating_add(1);
        let next = first.saturating_add(qualifiers(tokens, first));
        let Some(word) = tokens.get(next) else {
            return Err(unread(path, token.line));
        };
        if word.is_ident("use") {
            let end = tokens
                .iter()
                .enumerate()
                .skip(next)
                .find(|(_, end)| end.is_punct(';'))
                .map_or(tokens.len(), |(index, _)| index);
            let tree = tokens.get(next.saturating_add(1)..end).unwrap_or_default();
            for (index, leaf) in tree.iter().enumerate() {
                if leaf.is_punct('*') {
                    return Err(format!(
                        "{path}:{}: a glob re-export, whose names cannot be read: name each",
                        leaf.line
                    ));
                }
                let followed = tree.get(index.saturating_add(1));
                let last =
                    !followed.is_some_and(|after| after.is_punct(':') || after.is_ident("as"));
                let leaf_name = leaf.kind == TokenKind::Ident
                    && !["self", "crate", "super", "as", "_"].contains(&leaf.text.as_str())
                    && last;
                if leaf_name {
                    names.push(leaf.text.clone());
                } else if leaf.is_ident("self") && last {
                    // `self` in a group names the module the group follows: `a::{self, B}`;
                    // with no module before its group (`{self}`), it is not read.
                    let parent =
                        group_parent(tree, index).ok_or_else(|| unread(path, leaf.line))?;
                    names.push(parent.text.clone());
                }
            }
            at = end;
        } else if word.is_ident("extern")
            && tokens
                .get(next.saturating_add(1))
                .is_some_and(|after| after.is_ident("crate"))
        {
            // `pub extern crate name;` or `pub extern crate name as alias;`.
            let crate_name = tokens
                .get(next.saturating_add(2))
                .filter(|name| name.kind == TokenKind::Ident)
                .ok_or_else(|| unread(path, token.line))?;
            let alias = tokens
                .get(next.saturating_add(3))
                .filter(|after| after.is_ident("as"))
                .and_then(|_| tokens.get(next.saturating_add(4)));
            let exported = alias.unwrap_or(crate_name);
            if exported.text != "_" {
                names.push(exported.text.clone());
            }
            at = next.saturating_add(2);
        } else if let Some(at_name) = item_name(tokens, next) {
            let name = tokens
                .get(at_name)
                .ok_or_else(|| unread(path, token.line))?;
            if name.text != "_" {
                names.push(name.text.clone());
            }
            at = at_name;
        } else {
            return Err(unread(path, token.line));
        }
    }
    Ok(names)
}

/// Checks that no two crates of the audio library export one name at their roots unless
/// reviewed.
///
/// A name two crates export (as the plan's instance trait and `audio_wasm::Instance` once
/// were) reads alike in a user's code and means two things. Each crate holding
/// [`CrateRole::Library`] is read at its root, `src/lib.rs` among `sources`: the names of its
/// top-level `pub` items (`static mut` and `unsafe trait` included, `_` exporting no name),
/// of its `pub use` leaves (a group's `self` naming its module, `as _` no name) and of its
/// `pub extern crate` (`exported_names`), any other `pub` refused; and the macros any of its
/// sources but test code exports (`#[macro_export]`, `exported_macros`), in one table with
/// every other name, since a user's code reads them alike. A name two of them export is
/// refused unless reviewed in `reviewed` ([`SHARED_NAMES_REVIEWED`] in the check). A name
/// exported only from a public module of a crate (`audio_core::host::Raw`) is read as that
/// module's, not the crate's: review only.
///
/// # Errors
///
/// Returns every name two crates export, unreviewed, every crate whose root is not among
/// `sources`, every glob re-export at a root, every `pub` at a root whose name it does not
/// read, and every `#[macro_export]` whose macro's name it does not read.
pub fn exported_names_gate(
    sources: &[RustSource],
    reviewed: &[(&str, &str)],
) -> Result<(), Failure> {
    let mut problems = Vec::new();
    let mut exporters: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for krate in RUST_CRATES
        .iter()
        .filter(|krate| krate.roles.contains(&CrateRole::Library))
    {
        let root = format!("{}/src/lib.rs", krate.dir);
        let Some(source) = sources.iter().find(|source| source.path == root) else {
            problems.push(format!(
                "{root}: the root of {}, a crate of the audio library, is not among the \
                 sources read",
                krate.name
            ));
            continue;
        };
        let src = format!("{}/src/", krate.dir);
        let macros = sources
            .iter()
            .filter(|other| other.path.starts_with(&src) && !other.path.ends_with("_tests.rs"))
            .map(|other| exported_macros(&other.path, &other.tokens));
        for read in core::iter::once(exported_names(&root, &source.tokens)).chain(macros) {
            match read {
                Ok(names) => {
                    for name in names {
                        let crates = exporters.entry(name).or_default();
                        if !crates.contains(&krate.name) {
                            crates.push(krate.name);
                        }
                    }
                }
                Err(problem) => problems.push(problem),
            }
        }
    }
    for (name, crates) in exporters {
        let shared = reviewed.iter().any(|(reviewed, _)| *reviewed == name);
        if crates.len() > 1 && !shared {
            problems.push(format!(
                "`{name}` is exported by {}: one name, two meanings in a user's code; rename \
                 one, or review it in SHARED_NAMES_REVIEWED with why",
                crates.join(" and ")
            ));
        }
    }
    verdict(
        "no two crates of the audio library export one name",
        problems,
    )
}

#[cfg(test)]
#[path = "equality_tests.rs"]
mod tests;
