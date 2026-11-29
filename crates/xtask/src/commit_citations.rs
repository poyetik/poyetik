//! The history gates of what the history and the tree cite: a commit by its hash, which a
//! rebase rewrites (#24 step 147).

use core::ops::RangeInclusive;

use crate::steps::{Failure, verdict};

/// The lengths of a word read as a commit's hash: seven hexadecimal digits, git's default
/// abbreviation, to forty, a full SHA-1 hash. Git also accepts and prints shorter ones (four
/// digits and up, `--abbrev`), which are knowingly not read: a word of four to six such
/// digits is too often something else. A SHA-256 digest, of sixty-four, is a content's
/// digest, never read as a commit.
const HASH_LENGTHS: RangeInclusive<usize> = 7..=40;

/// The words, in lowercase, after which a word is a content's digest, never a commit:
/// `SHA-256 3f2a1b9c`, `sha256:3f2a1b9c`.
const DIGEST_WORDS: [&str; 2] = ["sha-256", "sha256"];

/// The words of `text`, each with its byte offset: the runs of ASCII letters, digits, `_`
/// and `-`, so that a word next to any of them (`abc1234-dirty`, `x_abc1234`) is one word,
/// never a hash inside it.
fn words(text: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let mut start = None;
    for (at, character) in text.char_indices().chain([(text.len(), ' ')]) {
        let inside = character.is_ascii_alphanumeric() || character == '_' || character == '-';
        match (inside, start) {
            (true, None) => start = Some(at),
            (false, Some(from)) => {
                found.extend(text.get(from..at).map(|word| (from, word)));
                start = None;
            }
            _ => {}
        }
    }
    found
}

/// Whether `word` reads as a commit's hash: of [`HASH_LENGTHS`], lowercase hexadecimal
/// digits only, at least one a digit and one a letter, so that a number (a run's id, a
/// count) and a word of the letters `a` to `f` (`defaced`) are never read as one. A hash
/// of digits only, or of letters only, is missed, the more rarely the longer it is.
fn hexadecimal(word: &str) -> bool {
    HASH_LENGTHS.contains(&word.len())
        && word
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        && word.bytes().any(|byte| byte.is_ascii_digit())
        && word.bytes().any(|byte| (b'a'..=b'f').contains(&byte))
}

/// Each word of `text` that reads as a commit's hash ([`hexadecimal`]), with its byte
/// offset, but a word right after one of [`DIGEST_WORDS`], a content's digest.
pub(crate) fn hash_words(text: &str) -> Vec<(usize, &str)> {
    let words = words(text);
    words
        .iter()
        .enumerate()
        .filter(|(index, (_, word))| {
            hexadecimal(word)
                && !index
                    .checked_sub(1)
                    .and_then(|before| words.get(before))
                    .is_some_and(|(_, before)| {
                        DIGEST_WORDS.contains(&before.to_ascii_lowercase().as_str())
                    })
        })
        .map(|(_, word)| *word)
        .collect()
}

/// A set of commits, by their full hashes, sorted, which tells whether a word names one.
pub(crate) struct Commits<'a>(Vec<&'a str>);

impl<'a> Commits<'a> {
    /// The commits of `hashes`, one full hash each.
    pub(crate) fn new(hashes: impl IntoIterator<Item = &'a str>) -> Self {
        Self::sorted(hashes)
    }

    /// The commits of `hashes`, sorted so that [`Commits::names`] can search them: the body
    /// of [`Commits::new`], which cargo-mutants does not mutate.
    fn sorted(hashes: impl IntoIterator<Item = &'a str>) -> Self {
        let mut sorted: Vec<&str> = hashes.into_iter().collect();
        sorted.sort_unstable();
        Self(sorted)
    }

    /// Whether `word` names one of the commits: the start of its full hash, as git resolves
    /// an abbreviation.
    pub(crate) fn names(&self, word: &str) -> bool {
        let at = self.0.partition_point(|hash| *hash < word);
        self.0.get(at).is_some_and(|hash| hash.starts_with(word))
    }
}

/// The full hashes of the commits a listing of `git log` gives, records each opened by
/// `0x1e`, the hash ended by `0x1f` (as [`history_commands`](crate::history_commands)'s
/// first listing writes them).
pub(crate) fn listed_commits(log: &str) -> Vec<&str> {
    log.split('\u{1e}')
        .filter_map(|record| record.split_once('\u{1f}').map(|(hash, _)| hash))
        .collect()
}

/// Checks that no tracked file names a commit by its hash.
///
/// A word that reads as one (`hash_words`) and names a commit of `commits`, the history of
/// `HEAD`, is refused, since a rebase rewrites the hash and leaves the text naming nothing; a
/// measurement or a change is named by its date and its content instead.
///
/// `sources` are the tracked text files, each with its path. The pins of the history gates
/// ([`history_pins`](crate::history_pins)), given whole as `pins`, are kept: each must name
/// a commit of `main` ([`pins_gate`](crate::pins_gate)), whose history is never rewritten,
/// and a pin abbreviated is refused. A word that names no commit of the history (a digest, a
/// hash of another repository, a commit of a branch rebased since) is not read: this gate
/// refuses what names a commit, not what looks like a hash.
///
/// # Errors
///
/// Returns one line per word at fault, naming its file, its line and the word.
pub fn commit_hashes_gate(
    sources: &[(String, String)],
    commits: &[&str],
    pins: &[&str],
) -> Result<(), Failure> {
    let commits = Commits::new(commits.iter().copied());
    let problems = sources
        .iter()
        .flat_map(|(path, text)| {
            hash_words(text)
                .into_iter()
                .filter(|(_, word)| commits.names(word) && !pins.contains(word))
                .map(move |(at, word)| {
                    let line = text
                        .get(..at)
                        .unwrap_or_default()
                        .matches('\n')
                        .count()
                        .saturating_add(1);
                    format!(
                        "{path}:{line}: `{word}` names a commit by its hash, which a rebase \
                         rewrites: name it by its date and its content"
                    )
                })
        })
        .collect();
    verdict("a tracked file names a commit by its hash", problems)
}

#[cfg(test)]
#[path = "commit_citations_tests.rs"]
mod tests;
