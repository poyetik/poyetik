//! Tests of the delegating constructor gate.

use super::delegating_new_gate;
use crate::steps::Failure;

/// The gate's verdict on one source at `path`.
fn verdict_at(path: &str, text: &str) -> Result<(), Failure> {
    delegating_new_gate(&[(path.to_owned(), text.to_owned())])
}

/// The gate's verdict on one source of a crate at `crates/a/src/lib.rs`.
fn verdict(text: &str) -> Result<(), Failure> {
    verdict_at("crates/a/src/lib.rs", text)
}

/// The problem of a `new` holding more, at `line` of `path`.
fn holding_at(path: &str, line: usize) -> String {
    format!(
        "{path}:{line}: a `new` that is not one call to a function of another name with its own \
         parameters: cargo-mutants never mutates a method named `new`, so move its body into a \
         function it mutates"
    )
}

/// The problem of a `new` holding more, at `line` of `crates/a/src/lib.rs`.
fn holding(line: usize) -> String {
    holding_at("crates/a/src/lib.rs", line)
}

/// A `new` in an `impl A` block: `signature` from `fn new` to its body's brace, then `body`.
fn new_of(signature: &str, body: &str) -> String {
    format!("impl A {{\n    {signature} {{\n        {body}\n    }}\n}}\n")
}

#[test]
fn accepts_a_new_passing_its_own_parameters_on_to_another_function() {
    for text in [
        new_of("pub fn new(w: u32, h: u32) -> Self", "Self::checked(w, h)"),
        new_of("pub fn new(w: u32, h: u32) -> Self", "Self::checked(h, w)"),
        new_of(
            "pub const fn new<T: B<K>, const K: usize>() -> Self",
            "Self::made::<T, K>()",
        ),
        new_of("fn new(a: u8,) -> Self", "other::of(a,)"),
        new_of("fn new(mut a: u8, b: &str) -> Self", "Self::_inner(a, b)"),
        new_of("fn new(self) -> Self", "Self::of(self)"),
        // The forms of a signature a scan of its text could take for a body or its end.
        new_of("fn new(a: u8) -> Result<[u8; 4], E>", "Self::of(a)"),
        new_of(
            "fn new<const N: usize>(a: u8) -> Self where [(); N]: Sized",
            "Self::of::<N>(a)",
        ),
        new_of(
            "fn new<F: Fn() -> [u8; 2]>(f: F) -> Self",
            "Self::of::<F>(f)",
        ),
        new_of("fn new(a: u8) -> Sized<{ width(LANES) }>", "Self::of(a)"),
        // A turbofish of types: words, arrays and tuples, references, lifetimes, functions.
        new_of("fn new(a: u8) -> Self", "Self::of::<u8>(a)"),
        // A generic nested in a turbofish, its angle brackets counted to the last.
        new_of("fn new(a: u8) -> Self", "Self::of::<Vec<Option<u8>>>(a)"),
        new_of(
            "fn new<const N: usize>(a: u8) -> Self",
            "Self::of::<[u8; N], (u8, i8)>(a)",
        ),
        new_of(
            "fn new(a: u8) -> Self",
            "Self::of::<[u8; 4], &'static str, fn(u8) -> u8>(a)",
        ),
        new_of("fn new<T>(a: T) -> Self", "Self::of::<T>(a)"),
        new_of(
            "fn new<F: Fn() -> u8, T: Copy>(f: F, t: T) -> Self",
            "Self::of::<F, T>(f, t)",
        ),
        new_of("fn new(a: u8) -> Self", "<Self as T>::of(a)"),
        // An arrow inside angle brackets closes none: the braced argument after it is no body.
        new_of("fn new(a: u8) -> A<fn() -> u8, { N }>", "Self::of(a)"),
        "trait A {\n    fn new() -> Self;\n}\n".to_owned(),
        "trait A {\n    fn new(a: u8) -> Self {\n        Self::of(a)\n    }\n}\n".to_owned(),
        // `new` in a comment and in another name: no `fn new` in the tokens.
        "// fn new() -> Self { Self(1) }\nfn renew() -> u8 {\n    1 + 1\n}\n".to_owned(),
    ] {
        assert_eq!(verdict(&text), Ok(()), "{text}");
    }
}

#[test]
fn refuses_a_new_holding_more_naming_its_line() {
    for (text, line) in [
        (new_of("fn new(a: u8) -> Self", "Self(a)"), 2),
        (
            format!("\n{}", new_of("fn new(a: u8) -> Self", "Self { a }")),
            3,
        ),
        (new_of("fn new(a: u8) -> Option<Self>", "Some(a)"), 2),
        // Two angle brackets closed together: neither is the arrow of a return type.
        (new_of("fn new(a: u8) -> Option<Vec<u8>>", "Some(a)"), 2),
        (new_of("fn new(a: u8) -> Self", "A::B(a)"), 2),
        (new_of("fn new(a: u8) -> Self", "Self::new(a)"), 2),
        (new_of("fn new() -> Self", "Self::default()"), 2),
        (new_of("fn new(a: u8) -> Self", "Self::of(a + 1)"), 2),
        (new_of("fn new(a: u8) -> Self", "Self::of((a))"), 2),
        (new_of("fn new(a: u8) -> Self", "Self::of(1)"), 2),
        (new_of("fn new(a: u8) -> Self", "Self::of(MAX)"), 2),
        (new_of("fn new(a: u8) -> Self", "Self::of(&a)"), 2),
        (new_of("fn new(a: u8) -> Self", "Self::of(|x| x)"), 2),
        (
            new_of("fn new(a: u8) -> Self", "let b = a;\n        Self::of(b)"),
            2,
        ),
        (new_of("fn new(a: u8) -> Self", "Self::of(a).into()"), 2),
        (new_of("fn new(a: u8) -> Self", "return Self::of(a);"), 2),
        (new_of("fn new(a: u8) -> Self", "return Self::of(a)"), 2),
        (new_of("fn new(a: u8) -> Self", "return(a)"), 2),
        (
            new_of(
                "fn new<const N: usize>(a: u8) -> Self",
                "Self::of::<[u8; N - 1]>(a)",
            ),
            2,
        ),
        (
            new_of("fn new(a: u8) -> Self", "/// A doc.\n        Self::of(a)"),
            2,
        ),
        // Behind each form of a signature a scan of its text could take for a body or its
        // end, a body holding more: refused, which a scan stopping at the first brace or
        // semicolon misses.
        (
            new_of("fn new(a: u8) -> Result<[u8; 4], E>", "Ok([a; 4])"),
            2,
        ),
        (
            new_of(
                "fn new<const N: usize>(a: u8) -> Self where [(); N]: Sized",
                "Self(a)",
            ),
            2,
        ),
        (
            new_of("fn new<F: Fn() -> [u8; 2]>(f: F) -> Self", "Self(f)"),
            2,
        ),
        (new_of("fn new(a: u8) -> Self", "{ Self::of(a) }"), 2),
        (new_of("fn new(a: u8) -> Self", "Self::of::<u8(a)"), 2),
        (new_of("fn new(a: u8) -> Self", "Self::\"of\"(a)"), 2),
        (
            new_of("fn new((a, b): (u8, u8)) -> Self", "Self::of(a, b)"),
            2,
        ),
        (new_of("fn new() -> Self", ""), 2),
        (new_of("fn new() -> Self", "S::of"), 2),
        // The rule holds for every `new`, in an `impl` of a trait and free alike.
        (
            "impl T for A {\n    fn new(a: u8) -> Self {\n        Self(a)\n    }\n}\n".to_owned(),
            2,
        ),
        ("fn new(a: u8) -> A {\n    A(a)\n}\n".to_owned(), 1),
    ] {
        assert_eq!(verdict(&text), Err(Failure::from(holding(line))), "{text}");
    }
}

/// A turbofish holding more than types is refused: a constant expression, which cargo-mutants
/// mutates anywhere else, and every mark an operator cannot be told from.
#[test]
fn refuses_a_turbofish_holding_more_than_types() {
    for text in [
        // A constant expression in a turbofish, which cargo-mutants mutates anywhere else.
        new_of("fn new(a: u8) -> Self", "Self::of::<{ LANES * 2 }>(a)"),
        new_of("fn new(a: u8) -> Self", "Self::of::<[u8; LANES + 1]>(a)"),
        // A brace even around a word, and the never type, refused with the operators its `!`
        // cannot be told from.
        new_of(
            "fn new<const N: usize>(a: u8) -> Self",
            "Self::of::<{ N }>(a)",
        ),
        new_of("fn new(a: u8) -> Self", "Self::of::<!>(a)"),
        // An array's length is one word or literal: no operator, a lone `&` or a shift included.
        new_of("fn new(a: u8) -> Self", "Self::of::<[u8; LANES & MASK]>(a)"),
        new_of("fn new(a: u8) -> Self", "Self::of::<[u8; 1 << K]>(a)"),
        new_of("fn new(a: u8) -> Self", "Self::of::<[u8; (N)]>(a)"),
        new_of("fn new(a: u8) -> Self", "Self::of::<[*N]>(a)"),
        new_of("fn new(a: u8) -> Self", "Self::of::<Item = u8>(a)"),
        new_of("fn new(a: u8) -> Self", "Self::of::<u8 /** d */>(a)"),
    ] {
        assert_eq!(verdict(&text), Err(Failure::from(holding(2))), "{text}");
    }
}

/// Every keyword the gate knows is refused as a callee, each one called with a parameter.
#[test]
fn refuses_every_keyword_as_a_callee() {
    for word in [
        "return", "break", "continue", "if", "match", "loop", "while", "for", "let", "unsafe",
        "move", "async",
    ] {
        let text = new_of("fn new(a: u8) -> Self", &format!("{word}(a)"));
        assert_eq!(verdict(&text), Err(Failure::from(holding(2))), "{word}");
    }
}

#[test]
fn reads_the_sources_of_crates_and_bindings_alone_and_lists_every_problem() {
    let held = new_of("fn new(a: u8) -> Self", "Self(a)");
    for path in [
        "crates/visual-gpu/src/lib.rs",
        "crates/a/src/bin/main.rs",
        "bindings/b/src/lib.rs",
    ] {
        assert_eq!(
            verdict_at(path, &held),
            Err(Failure::from(holding_at(path, 2))),
            "{path}"
        );
    }
    let sources = [
        ("crates/a/src/lib.rs".to_owned(), format!("{held}{held}")),
        ("crates/a/src/lib_tests.rs".to_owned(), held.clone()),
        ("crates/a/tests/laws.rs".to_owned(), held.clone()),
        ("crates/a/build.rs".to_owned(), held.clone()),
        ("apps/b/src/lib.rs".to_owned(), held.clone()),
        ("crates/a/src/notes.md".to_owned(), held),
    ];
    assert_eq!(
        delegating_new_gate(&sources),
        Err(Failure {
            summary: "2 problems, listed above".to_owned(),
            details: vec![holding(2), holding(7)],
            usage: false,
        })
    );
    assert_eq!(
        delegating_new_gate(&[("crates/a/src/lib.rs".to_owned(), "fn new( {".to_owned())]),
        Err(Failure::from(
            "crates/a/src/lib.rs:1: does not lex as Rust (cannot parse string into token \
             stream): the gates read the tokens of every Rust source"
                .to_owned()
        )),
        "a source that does not lex"
    );
}
