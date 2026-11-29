//! Tests of the history gates of what the history and the tree cite.

use super::{Commits, hash_words, listed_commits};
use crate::Failure;

/// A full hash of the fake history.
const FIRST: &str = "1a2b3c4d5e6f708192a3b4c5d6e7f80910111213";

/// Another full hash of the fake history, sharing no prefix of seven with [`FIRST`].
const SECOND: &str = "9f8e7d6c5b4a39281706f5e4d3c2b1a098765432";

#[test]
fn reads_a_word_as_a_hash_only_in_its_lengths_and_digits() {
    let words = |text: &'static str| -> Vec<&'static str> {
        hash_words(text).into_iter().map(|(_, word)| word).collect()
    };
    let none: [&str; 0] = [];
    // Seven to forty lowercase hexadecimal digits, a digit and a letter among them.
    assert_eq!(words("at 1a2b3c4, then"), ["1a2b3c4"]);
    assert_eq!(words(FIRST), [FIRST]);
    assert_eq!(
        words("(1a2b3c4d)."),
        ["1a2b3c4d"],
        "punctuation ends a word"
    );
    assert_eq!(words("`9f8e7d6`"), ["9f8e7d6"]);
    // Six, forty-one and sixty-four digits (a SHA-256 digest) are no hash.
    assert_eq!(
        words("1a2b3c 1a2b3c4d5e6f708192a3b4c5d6e7f809101112130"),
        none
    );
    assert_eq!(
        words("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
        none
    );
    // A run's id (eleven digits), a count, a word of the letters a to f, uppercase.
    assert_eq!(
        words("run 19823344556, 1234567 cases, defaced, 1A2B3C4"),
        none
    );
    // A word next to a letter, a dash or an underscore is another word.
    assert_eq!(words("1a2b3c4-dirty x_1a2b3c4 1a2b3c4g"), none);
    // After a digest's name, a content's digest, in either spelling and any case.
    assert_eq!(
        words("SHA-256 1a2b3c4d, sha256:9f8e7d6c, Sha256 1a2b3c4, SHA-1 9f8e7d6"),
        ["9f8e7d6"]
    );
    assert_eq!(hash_words("é 1a2b3c4"), [(3, "1a2b3c4")], "its byte offset");
}

#[test]
fn names_a_commit_by_any_start_of_its_hash() {
    let commits = Commits::new([SECOND, FIRST]);
    for (word, named) in [
        ("1a2b3c4", true),
        (FIRST, true),
        ("9f8e7d6c5b", true),
        ("1a2b3c5", false),
        ("0000000", false),
        ("ffffffff", false),
        ("2a2b3c4", false),
    ] {
        assert_eq!(commits.names(word), named, "{word}");
    }
    assert!(!Commits::new([]).names("1a2b3c4"), "no commit");
}

#[test]
fn lists_the_commits_of_a_log() {
    assert_eq!(
        listed_commits(&format!(
            "\u{1e}{FIRST}\u{1f}feat: a\n\nBody.\n\u{1e}{SECOND}\u{1f}docs: b\n"
        )),
        [FIRST, SECOND]
    );
    assert_eq!(listed_commits(""), Vec::<&str>::new());
}

#[test]
fn refuses_a_tracked_file_naming_a_commit_by_its_hash() {
    let source = |path: &str, text: &str| (path.to_owned(), text.to_owned());
    let commits = [FIRST, SECOND];
    let pins = [SECOND];
    assert_eq!(
        crate::commit_hashes_gate(
            &[
                source("a.md", "Measured at 1a2b3c4 (2026-11-20).\n"),
                source(
                    "b.rs",
                    "// fine\n// since 9f8e7d6c and 1a2b3c4d5e:\nconst PIN: &str = \"9f8e7d6c5b4a39281706f5e4d3c2b1a098765432\";\n",
                ),
            ],
            &commits,
            &pins
        ),
        Err(Failure {
            summary: "a tracked file names a commit by its hash: 3 problems, listed above"
                .to_owned(),
            details: vec![
                "a.md:1: `1a2b3c4` names a commit by its hash, which a rebase rewrites: name \
                 it by its date and its content"
                    .to_owned(),
                "b.rs:2: `9f8e7d6c` names a commit by its hash, which a rebase rewrites: name \
                 it by its date and its content"
                    .to_owned(),
                "b.rs:2: `1a2b3c4d5e` names a commit by its hash, which a rebase rewrites: \
                 name it by its date and its content"
                    .to_owned(),
            ],
            usage: false,
        }),
        "a commit named, a pin abbreviated; the pin whole kept"
    );
    assert_eq!(
        crate::commit_hashes_gate(
            &[source(
                "c.md",
                "A digest, SHA-256 1a2b3c4d; a hash of no commit here, 2a2b3c4d; a run, \
                 19823344556; the pin, 9f8e7d6c5b4a39281706f5e4d3c2b1a098765432.\n"
            )],
            &commits,
            &pins
        ),
        Ok(()),
        "a digest, a hash naming no commit, a run's id, a pin"
    );
    assert_eq!(
        crate::commit_hashes_gate(&[source("d.md", "Since 1a2b3c4.\n")], &commits, &[]),
        Err(Failure::from(
            "a tracked file names a commit by its hash: d.md:1: `1a2b3c4` names a commit by \
             its hash, which a rebase rewrites: name it by its date and its content"
                .to_owned()
        )),
        "one problem"
    );
}
