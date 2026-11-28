//! The delegating constructor gate: every `fn new` of a crate's sources is one call to a
//! function of another name, its own parameters passed on.
//!
//! cargo-mutants never mutates a method named `new`, nor anything in an `impl Default` block,
//! so whatever a `new` holds goes unmutated: a check, an encoding, a field set. A `new` that
//! only passes its parameters on to a function of another name leaves nothing unmutated, and
//! that function's body is mutated.

use crate::{
    rust_source::{RustSource, Token, TokenKind, close_of},
    steps::{Failure, step_verdict},
};

/// Whether `path`, a tracked file of the repository, is a source mutation testing reaches: a
/// Rust file of `crates/<crate>/src/` or `bindings/<crate>/src/`, not a unit test file
/// (`*_tests.rs`).
fn crate_source(path: &str) -> bool {
    let mut parts = path.split('/');
    let rooted = matches!(parts.next(), Some("crates" | "bindings")) && parts.nth(1) == Some("src");
    rooted
        && std::path::Path::new(path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
        && !path.ends_with("_tests.rs")
}

/// Whether the token at `index` closes a generic angle bracket: a `>` that is not the arrow of
/// a return type (`->`, a `-` written right before it).
fn closes_angle(tokens: &[Token], index: usize) -> bool {
    let arrow = index
        .checked_sub(1)
        .and_then(|before| tokens.get(before))
        .is_some_and(|before| {
            before.is_punct('-') && matches!(before.kind, TokenKind::Punct { joint: true })
        });
    tokens.get(index).is_some_and(|token| token.is_punct('>')) && !arrow
}

/// The first token from `from` on, outside every group and every generic angle bracket, that
/// `wanted` accepts, or none past the end. A group (`(…)`, `[…]`, `{…}`) is stepped over whole,
/// and so is one inside angle brackets (a braced const argument, `Sized<{ N }>`).
fn first_outside(tokens: &[Token], from: usize, wanted: &dyn Fn(&Token) -> bool) -> Option<usize> {
    let mut index = from;
    let mut angles = 0_usize;
    while let Some(token) = tokens.get(index) {
        if angles == 0 && wanted(token) {
            return Some(index);
        }
        if token.kind == TokenKind::Open {
            index = close_of(tokens, index);
        } else if token.is_punct('<') {
            angles = angles.saturating_add(1);
        } else if closes_angle(tokens, index) {
            angles = angles.saturating_sub(1);
        }
        index = index.saturating_add(1);
    }
    None
}

/// The names a function's group `tokens` (its generics or its parameters, delimiters apart)
/// declares: the word before each `:` outside every group and angle bracket, or `self`, which
/// takes none, so that a pattern (`(a, b): (u8, u8)`) declares no name.
fn declared(tokens: &[Token]) -> Vec<&str> {
    let mut names = Vec::new();
    let mut from = 0_usize;
    loop {
        let end = first_outside(tokens, from, &|token| token.is_punct(','));
        let item = tokens
            .get(from..end.unwrap_or(tokens.len()))
            .unwrap_or_default();
        let colon = first_outside(item, 0, &|token| token.is_punct(':'));
        let name = colon
            .and_then(|colon| colon.checked_sub(1))
            .and_then(|before| item.get(before))
            .or_else(|| item.last().filter(|last| last.is_ident("self")));
        names.extend(
            name.filter(|name| name.kind == TokenKind::Ident)
                .map(|name| name.text.as_str()),
        );
        // The last item: no comma after it.
        let Some(comma) = end else {
            return names;
        };
        from = comma.saturating_add(1);
    }
}

/// A `fn new` read from its tokens: the names it declares and its body.
struct Constructor<'source> {
    /// The names of its generic parameters (types and constants).
    generics: Vec<&'source str>,
    /// The names of its parameters, `self` included.
    parameters: Vec<&'source str>,
    /// The tokens inside its braces.
    body: &'source [Token],
}

/// The `fn new` whose `new` is at `at` in `tokens`, or none for one with no body (a trait's
/// declaration).
fn constructor(tokens: &[Token], at: usize) -> Option<Constructor<'_>> {
    let after = at.saturating_add(1);
    let generics = tokens
        .get(after)
        .filter(|token| token.is_punct('<'))
        .and_then(|_| {
            first_outside(tokens, after.saturating_add(1), &|token| {
                token.is_punct('>')
            })
        })
        .and_then(|close| tokens.get(after.saturating_add(1)..close))
        .unwrap_or_default();
    let open = first_outside(tokens, after, &|token| token.opens('('))?;
    let close = close_of(tokens, open);
    let parameters = tokens
        .get(open.saturating_add(1)..close)
        .unwrap_or_default();
    let body = first_outside(tokens, close.saturating_add(1), &|token| {
        token.opens('{') || token.is_punct(';')
    })
    .filter(|&end| tokens.get(end).is_some_and(|token| token.opens('{')))?;
    Some(Constructor {
        generics: declared(generics),
        parameters: declared(parameters),
        body: tokens.get(body.saturating_add(1)..close_of(tokens, body))?,
    })
}

/// Whether `name` is a function cargo-mutants mutates when a `new` calls it: snake case (a word
/// opening with a capital is a type or a variant, built, not called: `Self(a)`, `Some(a)`),
/// neither `new` nor `default`, which it skips too (in an `impl Default` block).
fn mutated(name: &str) -> bool {
    !matches!(name, "new" | "default")
        && name
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_lowercase() || first == '_')
}

/// Whether `new`'s body is one call to a function of another name, every argument one of its
/// parameters, a turbofish naming only its generics: `Self::checked(width, height)`,
/// `Self::made::<T, K>()`, `Factory::of(spec, instance)`.
fn delegates(new: &Constructor<'_>) -> bool {
    let body = new.body;
    // The call's group: the first of the body, which closes at its end, so that a group
    // among the arguments, or anything after the call, is refused.
    let Some(open) = body
        .iter()
        .position(|token| token.kind == TokenKind::Open)
        .filter(|&open| body.get(open).is_some_and(|token| token.opens('(')))
        .filter(|&open| close_of(body, open).saturating_add(1) == body.len())
    else {
        return false;
    };
    let path = body.get(..open).unwrap_or_default();
    let arguments = body
        .get(open.saturating_add(1)..body.len().saturating_sub(1))
        .unwrap_or_default();
    let word_or = |token: &Token, marks: &[char]| {
        token.kind == TokenKind::Ident || marks.iter().any(|&mark| token.is_punct(mark))
    };
    if !path
        .iter()
        .all(|token| word_or(token, &[':', '<', '>', ',']))
    {
        return false;
    }
    // The path's words: the last outside the turbofish is the callee, those inside it are the
    // generics passed on.
    let mut angles = 0_usize;
    let mut callee = None;
    let mut turbofish = Vec::new();
    for token in path {
        if token.is_punct('<') {
            angles = angles.saturating_add(1);
        } else if token.is_punct('>') {
            angles = angles.saturating_sub(1);
        } else if token.kind == TokenKind::Ident && angles == 0 {
            callee = Some(token.text.as_str());
        } else if token.kind == TokenKind::Ident {
            turbofish.push(token.text.as_str());
        }
    }
    let passed_on = arguments.iter().all(|token| {
        token.is_punct(',')
            || (token.kind == TokenKind::Ident && new.parameters.contains(&token.text.as_str()))
    });
    angles == 0
        && passed_on
        && turbofish.iter().all(|word| new.generics.contains(word))
        && callee.is_some_and(mutated)
}

/// The `fn new` of `source` whose body is anything but one call to a function of another
/// name with its own parameters, each named by its line.
fn holding(source: &RustSource) -> Vec<String> {
    let tokens = &source.tokens;
    tokens
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| {
            matches!(pair, [keyword, name] if keyword.is_ident("fn") && name.is_ident("new"))
        })
        .filter_map(|(at, _)| {
            let new = constructor(tokens, at.saturating_add(1))?;
            let line = tokens.get(at).map_or(0, |token| token.line);
            (!delegates(&new)).then(|| {
                format!(
                    "{}:{line}: a `new` that is not one call to a function of another name with \
                     its own parameters: cargo-mutants never mutates a method named `new`, so \
                     move its body into a function it mutates",
                    source.path
                )
            })
        })
        .collect()
}

/// Checks that every `fn new` of a crate's sources is one call to a function of another name.
///
/// The sources are `crates/<crate>/src/` and `bindings/<crate>/src/`, unit test files apart.
/// Every argument of the call is one of the `new`'s parameters and every word of a turbofish
/// one of its generics, so that no code goes unmutated in a function cargo-mutants never
/// mutates; the callee is snake case (a type or a variant built is refused) and neither `new`
/// nor `default`, which cargo-mutants skips too in an `impl Default` block. A `new` with no
/// body (a trait's declaration) holds nothing. One rule for every `fn new`: a free function
/// or one nested in another, which cargo-mutants does mutate, is held to it too.
///
/// Not seen: a constructor of another name, which cargo-mutants mutates, a `new` a macro
/// writes, and a `new` outside the sources read (a fixture's, a build script's), which no
/// mutation run reaches.
///
/// # Errors
///
/// Returns each `new` holding more, with its file and line, or why a source does not lex.
pub fn delegating_new_gate(sources: &[(String, String)]) -> Result<(), Failure> {
    let mut problems = Vec::new();
    for (path, text) in sources.iter().filter(|(path, _)| crate_source(path)) {
        problems.extend(holding(&RustSource::parse(path, text)?));
    }
    step_verdict(problems)
}

#[cfg(test)]
#[path = "constructors_tests.rs"]
mod tests;
