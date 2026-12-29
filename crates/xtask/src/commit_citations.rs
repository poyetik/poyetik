//! The history gates of what the history and the tree cite: a commit by its hash, which a
//! rebase rewrites, a deep review's finding or a decision by a short id, which reads as
//! either unless its review is named, and a break by `!` with the entry that says it
//! (#24 step 147); and what each commit of a branch does to the changelog's released
//! sections.
//!
//! Git's listings are split on the bytes `0x1e` and `0x1f` (`--format=%x1e%H%x1f%B`): a
//! message holding them, which only a deliberate evasion writes and which cannot change what
//! the engine computes, is outside the gates' scope (CLAUDE.md, "A gate guards against honest
//! mistakes"), and no code refuses it.

use alloc::collections::BTreeSet;
use core::ops::RangeInclusive;

use crate::{
    history::{header_prefix, synthetic_merge},
    release::{CHANGELOG, breaking, released_section_texts, unreleased, unreleased_entries},
    steps::{Cmd, Dir, Failure, verdict},
};

/// The last commit the citations gate does not hold to its rules ([`citations_gate`]): every
/// commit after it cites a deep review's finding, a decision and a commit as that gate reads
/// them.
///
/// The head of `main` when the gate came (2026-11-29): its history cites findings before
/// naming their reviews, decisions by bare ids and commits by hashes no longer in it, and is
/// not rewritten.
pub const CITATIONS_SINCE: &str = "ee04972235e158a000f4eec8a317cd5323a38944";

/// The ordinals a review is named by, `of the <ordinal> deep review of`, in lowercase.
const ORDINALS: [&str; 20] = [
    "first",
    "second",
    "third",
    "fourth",
    "fifth",
    "sixth",
    "seventh",
    "eighth",
    "ninth",
    "tenth",
    "eleventh",
    "twelfth",
    "thirteenth",
    "fourteenth",
    "fifteenth",
    "sixteenth",
    "seventeenth",
    "eighteenth",
    "nineteenth",
    "twentieth",
];

/// The words, in lowercase, that may stand right before a bare decision id, `D<n>`.
const DECISION_WORDS: [&str; 2] = ["decision", "decisions"];

/// The words that join ids in a list (`D3-5, D12-3 and D6-1`, `decisions D10 or D12`).
const LIST_WORDS: [&str; 2] = ["and", "or"];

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
/// a commit of the integration branch ([`pins_gate`](crate::pins_gate)), whose commits are
/// final,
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

/// Whether `word` is a short id of a deep review's finding, as deep reviews write them: an
/// uppercase letter (the review's axis or cluster), its number, a lowercase letter allowed
/// after it (a review split into parts, `M2c-86`), then `-` and segments joined by `-`, each
/// digits, `n` then digits or alone (a later pass), or an uppercase letter then digits (a pass
/// within a pass, `S1-D2-n3`), the last digits or `n` then digits or alone (`B04-1`, `D4-n2`,
/// `D17-n`, `A1-2-3`). A word whose segment holds another letter or more (`L2-norm`,
/// `F0-tracking`, `R2-d2`) is a word, not an id; a word of a letter, digits and a date
/// (`Q4-2026-12`) has an id's shape and is read as one, knowingly: such words are rare in a
/// commit message, and one is refused aloud wherever no review was named before it, never
/// passed silently; its author rewords it.
///
/// A bare id with no `-` (`M46`, `G4`, `M03`), or one of a single capital before its `-`
/// and a digit after it (`M-1`), is knowingly not read: `M1`, `G4` and `L2` are
/// ordinary words too, so reading one needs the qualifying word beside it, as a decision's
/// (#24 step 242). Nor is the id of a light review's finding, two capitals or a capital, a
/// digit and a capital before its `-` (`LA-1`, `L2B-1`), knowingly: a light review is no deep
/// review, and the citation rule names a deep review's findings.
fn finding_id(word: &str) -> bool {
    let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    let last = |segment: &str| {
        segment
            .strip_prefix('n')
            .map_or_else(|| !segment.is_empty() && digits(segment), digits)
    };
    let inner = |segment: &str| {
        last(segment)
            || segment
                .strip_prefix(|letter: char| letter.is_ascii_uppercase())
                .is_some_and(|number| !number.is_empty() && digits(number))
    };
    let Some(rest) = word.strip_prefix(|letter: char| letter.is_ascii_uppercase()) else {
        return false;
    };
    let after = rest.trim_start_matches(|digit: char| digit.is_ascii_digit());
    let part = after
        .strip_prefix(|letter: char| letter.is_ascii_lowercase())
        .unwrap_or(after);
    let Some(segments) = part.strip_prefix('-').filter(|_| after.len() < rest.len()) else {
        return false;
    };
    let mut segments: Vec<&str> = segments.split('-').collect();
    segments.pop().is_some_and(last) && segments.into_iter().all(inner)
}

/// Whether `word` is a bare decision id, `D` then digits (`D15`).
fn decision_id(word: &str) -> bool {
    word.strip_prefix('D').is_some_and(|number| {
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// The indexes, among `words`, where a review is named in full: `of the <ordinal> deep
/// review of` ([`ORDINALS`]), in any case.
fn qualifications(words: &[&str]) -> Vec<usize> {
    words
        .windows(6)
        .enumerate()
        .filter(|(_, window)| {
            let lower: Vec<String> = window
                .iter()
                .map(|word| word.to_ascii_lowercase())
                .collect();
            matches!(
                lower.iter().map(String::as_str).collect::<Vec<_>>().as_slice(),
                ["of", "the", ordinal, "deep", "review", "of"] if ORDINALS.contains(ordinal)
            )
        })
        .map(|(at, _)| at)
        .collect()
}

/// The problems of one commit's message by the rules of [`citations_gate`], `integration`
/// the commits of the integration branch.
fn message_problems(message: &str, integration: &Commits<'_>) -> Vec<String> {
    let words: Vec<&str> = words(message).into_iter().map(|(_, word)| word).collect();
    let qualified = qualifications(&words);
    let mut unqualified = BTreeSet::new();
    let mut bare = BTreeSet::new();
    // One pass: once a review is named, every id is keyed; before it, the ids of the list
    // running up to its name (ids joined by list words) are pending, keyed when the name
    // comes, refused when another word breaks the list or the message ends.
    let mut named = false;
    let mut pending: Vec<&str> = Vec::new();
    for (at, word) in words.iter().enumerate() {
        if qualified.contains(&at) {
            named = true;
            pending.clear();
        }
        if !named {
            if finding_id(word) {
                pending.push(word);
            } else if !LIST_WORDS.contains(&word.to_ascii_lowercase().as_str()) {
                unqualified.extend(core::mem::take(&mut pending));
            }
        }
        if decision_id(word) {
            let decided = words
                .get(..at)
                .unwrap_or_default()
                .iter()
                .rev()
                .find(|before| {
                    !decision_id(before)
                        && !LIST_WORDS.contains(&before.to_ascii_lowercase().as_str())
                })
                .is_some_and(|before| {
                    DECISION_WORDS.contains(&before.to_ascii_lowercase().as_str())
                });
            if !decided {
                let _: bool = bare.insert(*word);
            }
        }
    }
    unqualified.extend(pending);
    let quoted = |set: &BTreeSet<&str>| {
        set.iter()
            .map(|word| format!("`{word}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut problems = Vec::new();
    if !unqualified.is_empty() {
        problems.push(format!(
            "it cites the findings {} before naming their deep review in full: name it at \
             its first finding, as `finding B04-1 of the fourth deep review of block 2`",
            quoted(&unqualified)
        ));
    }
    if !bare.is_empty() {
        problems.push(format!(
            "it cites {} bare, which reads as a finding of a review it does not name: write \
             a decision as `decision D15`",
            quoted(&bare)
        ));
    }
    let foreign: BTreeSet<&str> = hash_words(message)
        .into_iter()
        .map(|(_, word)| word)
        .filter(|word| !integration.names(word))
        .collect();
    if !foreign.is_empty() {
        problems.push(format!(
            "it cites {}, which names no commit of the integration branch (a branch's is \
             rewritten by a \
             rebase): name a change by its subject, or by its date and its content",
            quoted(&foreign)
        ));
    }
    problems
}

/// Lists every commit after `since` with its message, records separated by `0x1e`, each its
/// full hash, `0x1f`, then its message: what [`citations_gate`] reads (the check passes
/// [`CITATIONS_SINCE`]).
#[must_use]
pub fn citations_log_command(since: &str) -> Cmd {
    Cmd::new(
        "git",
        &["log", "--format=%x1e%H%x1f%B", &format!("{since}..HEAD")],
        Dir::Root,
    )
}

/// The line Dependabot signs each of its commits with, alone on its line.
///
/// A message holding it describes another project's changes (its release notes, its
/// compare links, whose hashes name that project's commits), never this repository's. Its
/// author is no key: a rebase with the others rewrites it (the commits of the train of
/// 2026-11-30 have the maintainer's), and keeps the line. A person writing that line by
/// hand is an evasion, outside the scope of [`citations_gate`].
pub const DEPENDABOT_SIGN_OFF: &str = "Signed-off-by: dependabot[bot] <support@github.com>";

/// Whether `message` holds [`DEPENDABOT_SIGN_OFF`] as one of its lines, exactly.
fn signed_by_dependabot(message: &str) -> bool {
    message.lines().any(|line| line == DEPENDABOT_SIGN_OFF)
}

/// Checks how the messages of `log` (the output of [`citations_log_command`]) cite.
///
/// A short id of a deep review's finding (`finding_id`: `B04-1`, its letter the review's
/// axis or cluster, never the review) comes after a review is named in full, `of the
/// <ordinal> deep review of <block>`, or in the list of ids that names one (`findings D3-5
/// and D12-3 of the third deep review of #12 block 3`): a review named once lets every later
/// short id of the message pass, whatever review it belongs to, until #24 step 201 keys each
/// to its own. A bare decision id, `D15`, comes right after `decision`
/// or `decisions`, through a list (`decisions D10 and D12`), since alone it reads as a
/// finding. A word that reads as a commit's hash (`hash_words`) names a commit of the
/// integration branch (`integration`, the output of [`pins_command`](crate::pins_command) at
/// its merge base): a commit of a branch is rewritten by a rebase, and a hash of none names
/// nothing. The one message GitHub writes for the merge it checks out to run a pull request,
/// first of `log`, is not read, nor a
/// message Dependabot signs ([`DEPENDABOT_SIGN_OFF`]), which cites another project's commits.
///
/// # Errors
///
/// Returns one line per rule a commit breaks, naming the commit by its short hash and what
/// to write instead.
pub fn citations_gate(log: &str, integration: &str) -> Result<(), Failure> {
    let integration = Commits::new(integration.lines());
    let mut problems = Vec::new();
    let records = log.split('\u{1e}').filter(|record| !record.is_empty());
    for (index, record) in records.enumerate() {
        let (hash, message) = record.split_once('\u{1f}').unwrap_or((record, ""));
        if index == 0 && synthetic_merge(message) {
            continue;
        }
        if signed_by_dependabot(message) {
            continue;
        }
        let short: String = hash.chars().take(7).collect();
        problems.extend(
            message_problems(message, &integration)
                .into_iter()
                .map(|problem| format!("commit {short}: {problem}")),
        );
    }
    verdict("the history breaks the citation rules", problems)
}

/// The footers by which a commit marked `!` says what it breaks, as Conventional Commits
/// writes them: `BREAKING CHANGE:` and its synonym `BREAKING-CHANGE:`. A line opening one,
/// then saying what breaks (a footer with nothing after it says nothing), counts anywhere in
/// the message: the gate does not tell the footers from the body.
const BREAKING_FOOTERS: [&str; 2] = ["BREAKING CHANGE:", "BREAKING-CHANGE:"];

/// The commits [`breaking_marks_gate`] reads the changelog of, by their full hashes.
///
/// Those of `log` (the output of [`citations_log_command`]) whose header carries `!`
/// (`type(scope)!: summary`) and whose message has no line opening one of
/// `BREAKING_FOOTERS`, at its start, in that case, then more than white space.
#[must_use]
pub fn marked_commits(log: &str) -> Vec<&str> {
    log.split('\u{1e}')
        .filter_map(|record| record.split_once('\u{1f}'))
        .filter(|(_, message)| {
            header_prefix(message.lines().next().unwrap_or_default()).1
                && !message.lines().any(|line| {
                    BREAKING_FOOTERS.iter().any(|footer| {
                        line.strip_prefix(footer)
                            .is_some_and(|said| !said.trim().is_empty())
                    })
                })
        })
        .map(|(hash, _)| hash)
        .collect()
}

/// Gives `CHANGELOG.md` as `revision` holds it, its bytes as recorded, never through a
/// filter or a conversion (`git cat-file blob`): what [`breaking_marks_gate`] compares, for
/// a commit and its parent (`<commit>^`).
#[must_use]
pub fn changelog_at_command(revision: &str) -> Cmd {
    Cmd::new(
        "git",
        &["cat-file", "blob", &format!("{revision}:{CHANGELOG}")],
        Dir::Root,
    )
}

/// Checks that each commit marked `!` says what it breaks in the changelog.
///
/// `marked` holds, for each commit of [`marked_commits`], its full hash, then `CHANGELOG.md`
/// as its parent and as itself hold it ([`changelog_at_command`]). The commit adds or
/// rewrites a breaking entry of `[Unreleased]` (an entry opening `- **Breaking`, read whole
/// across its lines as the changelog's gates read it): one of its breaking entries is
/// not, word for word, one of its parent's. A commit with a `BREAKING CHANGE:` footer that
/// says what breaks is not read ([`marked_commits`]): its footer says it. The other way, a breaking entry
/// added without `!`, is the bang gate's (`breaking_bang_gate`).
///
/// # Errors
///
/// Returns one line per commit at fault, naming it by its short hash and what to write.
pub fn breaking_marks_gate(marked: &[(&str, String, String)]) -> Result<(), Failure> {
    let breaking_entries = |changelog: &str| -> BTreeSet<String> {
        unreleased_entries(changelog)
            .into_iter()
            .map(|(_, entry)| entry)
            .filter(|entry| breaking(entry))
            .collect()
    };
    let problems = marked
        .iter()
        .filter(|(_, before, after)| breaking_entries(after).is_subset(&breaking_entries(before)))
        .map(|(hash, _, _)| {
            let short: String = hash.chars().take(7).collect();
            format!(
                "commit {short}: its header carries `!`, but it adds or rewrites no breaking \
                 entry of {CHANGELOG}'s [Unreleased] and has no `BREAKING CHANGE:` footer that \
                 says what breaks: add the entry that says it (`- **Breaking:** …`), or drop \
                 the `!`"
            )
        })
        .collect();
    verdict("the history breaks the breaking rule", problems)
}

/// Lists the commits after `base` that change `CHANGELOG.md`, one full hash per line.
///
/// A merge is left out (`--no-merges`: GitHub's merge for a pull request holds its branch's
/// tree). Those are the commits [`released_history_gate`] reads the changelog of; the check
/// passes the merge base with the integration branch.
#[must_use]
pub fn changelog_commits_command(base: &str) -> Cmd {
    Cmd::new(
        "git",
        &[
            "log",
            "--format=%H",
            "--no-merges",
            &format!("{base}..HEAD"),
            "--",
            CHANGELOG,
        ],
        Dir::Root,
    )
}

/// The `[Unreleased]` entries of `changelog`: what follows its `## [Unreleased]` heading up
/// to its first released section, without white space at its ends; none without the heading.
fn unreleased_body(changelog: &str) -> &str {
    unreleased(changelog)
        .split_once("## [Unreleased]\n")
        .map_or("", |(_, body)| body.trim())
}

/// Checks that no commit of a branch edits a released section of the changelog.
///
/// `changed` holds, for each commit of [`changelog_commits_command`], its full hash, then
/// `CHANGELOG.md` as its parent and as itself hold it ([`changelog_at_command`]). Every
/// released section of the parent (from a `## [X.Y.Z] - YYYY-MM-DD` heading to the next) is
/// in the commit byte for byte, so that a rebase that drops an entry into a released section
/// fails at the commit it rewrites, not only at the tip. A section the parent lacks is a
/// version commit's, and only in its shape: one new section, the first, holding exactly the
/// parent's `[Unreleased]` entries, and `[Unreleased]` left empty; a version commit that also
/// edits an older section is refused by the first rule.
///
/// It reads the commits after the merge base with the integration branch only, not a pin: a
/// commit reaches the integration branch through a pull request, after its CI ran this gate,
/// or by a push through the pre-push hook, which runs it over exactly the commits pushed, and
/// `main` moves only to a commit the integration branch holds; so the
/// check costs what the branch holds, not what the history does. A commit pushed to `main`
/// with `--no-verify` (the second exception to the hooks) is read by no run of this gate:
/// the full run on `main` that follows it starts from that commit as its merge base, until
/// #24 step 202 reads every commit since a pin. What it does not prove by
/// itself is the history of `main` before the gate: measured on 2026-11-29, no commit of its
/// last 876 changes a released section, and `released_sections_gate` holds the tip's
/// sections to the merge base's. A merge base that cannot be found fails the step before this
/// gate reads anything (`integration_base`).
///
/// # Errors
///
/// Returns one line per commit at fault, naming it by its short hash, the section it edits
/// or adds, and what to do instead.
pub fn released_history_gate(changed: &[(&str, String, String)]) -> Result<(), Failure> {
    let mut problems = Vec::new();
    for (hash, parent, own) in changed {
        let short: String = hash.chars().take(7).collect();
        let before = released_section_texts(parent);
        let after = released_section_texts(own);
        problems.extend(
            before
                .iter()
                .filter(|(version, _, text)| {
                    !after
                        .iter()
                        .any(|(held, _, kept)| held == version && kept == text)
                })
                .map(|(version, ..)| {
                    format!(
                        "commit {short}: it edits the released section [{version}] its parent \
                         holds: a released section is never edited, an entry goes under \
                         [Unreleased] (a rebase may have moved one there)"
                    )
                }),
        );
        let added: Vec<&(_, usize, String)> = after
            .iter()
            .filter(|(version, ..)| !before.iter().any(|(held, ..)| held == version))
            .collect();
        // No section added reports nothing whatever `shaped` says: only one is read.
        let shaped = match added.as_slice() {
            [(version, _, text)] => {
                let moved = text.split_once('\n').map_or("", |(_, body)| body.trim());
                after.first().is_some_and(|(first, ..)| first == version)
                    && moved == unreleased_body(parent)
                    && unreleased_body(own).is_empty()
            }
            _ => false,
        };
        if !shaped {
            problems.extend(added.iter().map(|(version, ..)| {
                format!(
                    "commit {short}: it adds the released section [{version}], which is not \
                     its parent's [Unreleased] moved under one new heading, first, with nothing \
                     else: a version commit only moves the entries"
                )
            }));
        }
    }
    verdict(
        "the history edits a released section of the changelog",
        problems,
    )
}

#[cfg(test)]
#[path = "commit_citations_tests.rs"]
mod tests;
