//! Tests of the history gates of what the history and the tree cite.

use super::{Commits, decision_id, finding_id, hash_words, listed_commits};
use crate::tests::{hermetic_git, scratch, system};
use crate::{CHANGELOG, changelog_at_command, changelog_commits_command, marked_commits};
use crate::{Failure, Runner as _};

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

#[test]
fn reads_a_finding_s_short_id_and_a_decision_s_as_the_history_writes_them() {
    for word in [
        "B04-1", "D3-4", "V3-1", "A14-4", "D4-n2", "D17-n", "H11-12", "M2c-86", "M2a-1",
        "S1-D2-n3", "A1-2-3",
    ] {
        assert!(finding_id(word), "{word}");
    }
    for word in [
        "B04",
        "B-1",
        "b04-1",
        "BB04-1",
        "B04-",
        "B04-1x",
        "B04-N2",
        "PRIV-9",
        "",
        "-",
        "L2-norm",
        "F0-tracking",
        "A4-paper",
        "D4-nn2",
        "D4-n2x",
        "R2-d2",
        "D17-x",
        "A4-a1",
        "M2C-86",
        "M2cc-86",
        "M2c-",
        "M-86",
        "S1-D2-",
        "S1-d2-n3",
        "A1-D-2",
        "A1-Dx-2",
        "A1--2",
        "A1-2-D3",
        "M46",
        "G4",
        "LA-1",
        "L2B-1",
    ] {
        assert!(!finding_id(word), "{word}");
    }
    // The trade-off its doc names: a word of a letter, digits and a date reads as an id.
    for word in ["Q4-2026-12", "W49-2026-12"] {
        assert!(finding_id(word), "{word}");
    }
    for word in ["D1", "D15", "D123"] {
        assert!(decision_id(word), "{word}");
    }
    for word in ["D", "D15a", "d15", "E15", "D3-4", "DD15"] {
        assert!(!decision_id(word), "{word}");
    }
}

/// A log of the commits `messages`, each under a fake hash, its letter its place: as
/// [`crate::citations_log_command`] writes it.
fn log(messages: &[&str]) -> String {
    messages
        .iter()
        .zip(["1a1a1a1a1a", "2b2b2b2b2b", "3c3c3c3c3c", "4d4d4d4d4d"])
        .fold(String::new(), |mut log, (message, hash)| {
            log.push('\u{1e}');
            log.push_str(hash);
            log.push('\u{1f}');
            log.push_str(message);
            log.push('\n');
            log
        })
}

#[test]
fn accepts_every_form_of_citation_the_history_uses() {
    let main = format!("{FIRST}\n{SECOND}\n");
    for message in [
        // A finding named in full, then its review's short ids.
        "fix: x\n\nFinding D3-4 of the third deep review of #12 block 3: a\nrecord. Then D3-5.",
        // A list of ids that names its review, wrapped across lines, in any case.
        "fix: x\n\nFindings D3-5, D12-3 and D6-1 OF THE THIRD\nDeep Review of #12 block 3; D7-13 too.",
        // Clusters named with their review, then their findings.
        "docs: x\n\nThe findings of clusters C8 and C9 of the third deep review of\n#12 block 3:\n- D6-2: a.\n- D15-1: b.",
        // A later pass's ids.
        "fix: x\n\nFindings D10-n2 and G9-n2 of the fourth deep review of block 2.",
        // Ids of a review split into parts, and of a pass within a pass, in one list.
        "fix: x\n\nFindings M3-1 and M2c-86 of the first deep review of run 2c; S1-D2-n3\nand A1-2-3.",
        // Decisions, alone and in lists.
        "docs: x\n\nDecision D15, decisions D10 and D12, decisions D3 or\nD4.",
        // Hashes of main, a content's digest, a run's id, numbers.
        "docs: x\n\nSince 1a2b3c4 and 9f8e7d6c5b; SHA-256 0a0b0c0d; run 19823344556; 3,840.",
        "docs: plain",
    ] {
        assert_eq!(
            crate::citations_gate(&log(&[message]), &main),
            Ok(()),
            "{message}"
        );
    }
}

#[test]
fn refuses_a_citation_its_reader_cannot_key() {
    let main = format!("{FIRST}\n");
    assert_eq!(
        crate::citations_gate(
            &log(&[
                "fix: x\n\nFindings D10-5, D7-4 and D6-8: words. Then finding D2-1 of the third\ndeep review of block 3, and D10-5 again.",
                "docs: x\n\nThe limiter runs in binary64 (D1), as decision D2 and D3 say; D4.",
                "docs: x\n\nSince 2a2b3c4d, a commit of a branch, and 1a2b3c4.",
                "docs: x\n\nD6-2 of the review, the third deep review of block 3.",
            ]),
            &main
        ),
        Err(Failure {
            summary: "the history breaks the citation rules: 4 problems, listed above".to_owned(),
            details: vec![
                "commit 1a1a1a1: it cites the findings `D10-5`, `D6-8`, `D7-4` before naming \
                 their deep review in full: name it at its first finding, as `finding B04-1 of \
                 the fourth deep review of block 2`"
                    .to_owned(),
                "commit 2b2b2b2: it cites `D1`, `D4` bare, which reads as a finding of a review \
                 it does not name: write a decision as `decision D15`"
                    .to_owned(),
                "commit 3c3c3c3: it cites `2a2b3c4d`, which names no commit of the integration \
                 branch (a branch's is rewritten by a rebase): name a change by its subject, or by \
                 its date and its content"
                    .to_owned(),
                "commit 4d4d4d4: it cites the findings `D6-2` before naming their deep review in \
                 full: name it at its first finding, as `finding B04-1 of the fourth deep review \
                 of block 2`"
                    .to_owned(),
            ],
            usage: false,
        }),
        "a short id before its review (a later one after it kept), bare decisions, a hash of no \
         commit of main, a review named without `of the <ordinal> deep review of`"
    );
    assert_eq!(
        crate::citations_gate(&log(&["docs: x\n\nD15 and D3-1."]), ""),
        Err(Failure {
            summary: "the history breaks the citation rules: 2 problems, listed above".to_owned(),
            details: vec![
                "commit 1a1a1a1: it cites the findings `D3-1` before naming their deep review in \
                 full: name it at its first finding, as `finding B04-1 of the fourth deep review \
                 of block 2`"
                    .to_owned(),
                "commit 1a1a1a1: it cites `D15` bare, which reads as a finding of a review it \
                 does not name: write a decision as `decision D15`"
                    .to_owned(),
            ],
            usage: false,
        }),
        "both rules in one message"
    );
}

#[test]
fn refuses_an_id_of_every_shape_before_its_review() {
    assert_eq!(
        crate::citations_gate(&log(&["fix: x\n\nM2c-86: a record. Then S1-D2-n3."]), ""),
        Err(Failure::from(
            "the history breaks the citation rules: commit 1a1a1a1: it cites the findings \
             `M2c-86`, `S1-D2-n3` before naming their deep review in full: name it at its first \
             finding, as `finding B04-1 of the fourth deep review of block 2`"
                .to_owned()
        )),
        "a part's id and a pass's id, never named"
    );
}

#[test]
fn refuses_a_date_word_aloud_in_a_message_that_names_no_review() {
    // The trade-off `finding_id`'s doc names: a word of a letter, digits and a date reads as
    // an id, so it is refused, never passed silently, and its author rewords it.
    assert_eq!(
        crate::citations_gate(&log(&["docs: x\n\nMeasured in Q4-2026-12."]), ""),
        Err(Failure::from(
            "the history breaks the citation rules: commit 1a1a1a1: it cites the findings \
             `Q4-2026-12` before naming their deep review in full: name it at its first \
             finding, as `finding B04-1 of the fourth deep review of block 2`"
                .to_owned()
        ))
    );
}

#[test]
fn names_a_review_only_by_its_ordinal() {
    assert_eq!(
        crate::citations_gate(
            &log(&["docs: x\n\nOf the last deep review of block 3, D6-2."]),
            ""
        ),
        Err(Failure::from(
            "the history breaks the citation rules: commit 1a1a1a1: it cites the findings \
             `D6-2` before naming their deep review in full: name it at its first finding, as \
             `finding B04-1 of the fourth deep review of block 2`"
                .to_owned()
        )),
        "`last` names no review"
    );
}

#[test]
fn reads_no_message_dependabot_signs_and_every_other_alike() {
    // Dependabot's message for an action's update, as the train of 2026-11-30 holds it (its
    // author rewritten by the rebase, its sign-off kept): its compare link cites the
    // action's own commits, which name none of main.
    let signed = "ci: Bump taiki-e/install-action from 2.90.3 to 2.90.7\n\n- [Commits](https://github.com/taiki-e/install-action/compare/cfdb7ed4ccc7c7dce37759eae89dc5674b469b39...25f51f6b1bf4e18876107cece836f4f77ac17c8c)\n\nSigned-off-by: dependabot[bot] <support@github.com>\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>";
    assert_eq!(
        crate::DEPENDABOT_SIGN_OFF,
        "Signed-off-by: dependabot[bot] <support@github.com>"
    );
    let main = format!("{FIRST}\n");
    assert_eq!(
        crate::citations_gate(&log(&[signed]), &main),
        Ok(()),
        "signed by Dependabot"
    );
    let refused = Err(Failure::from(
        "the history breaks the citation rules: commit 1a1a1a1: it cites \
         `25f51f6b1bf4e18876107cece836f4f77ac17c8c`, \
         `cfdb7ed4ccc7c7dce37759eae89dc5674b469b39`, which names no commit of the integration \
         branch (a branch's is rewritten by a rebase): name a change by its subject, or by its \
         date and its content"
            .to_owned(),
    ));
    for (message, what) in [
        (
            signed.replace("Signed-off-by: dependabot[bot] <support@github.com>\n", ""),
            "no sign-off",
        ),
        (
            signed.replace("<support@github.com>", "<someone@example.com>"),
            "another signer",
        ),
        (
            signed.replace("Signed-off-by:", "> Signed-off-by:"),
            "the line quoted",
        ),
        (
            signed.replace(
                "Signed-off-by: dependabot[bot] <support@github.com>",
                "Signed-off-by: dependabot[bot] <support@github.com>.",
            ),
            "more on its line",
        ),
    ] {
        assert_eq!(
            crate::citations_gate(&log(&[&message]), &main),
            refused,
            "{what}"
        );
    }
}

#[test]
fn reads_github_s_merge_only_as_the_commit_checked_out() {
    let merge = format!("Merge {SECOND} into {FIRST}");
    let main = format!("{FIRST}\n");
    assert_eq!(
        crate::citations_gate(&log(&[&merge]), &main),
        Ok(()),
        "checked out"
    );
    assert_eq!(
        crate::citations_gate(&log(&["docs: plain", &merge]), &main),
        Err(Failure::from(format!(
            "the history breaks the citation rules: commit 2b2b2b2: it cites `{SECOND}`, which \
             names no commit of the integration branch (a branch's is rewritten by a rebase): \
             name a change by its subject, or by its date and its content"
        ))),
        "anywhere else"
    );
    assert_eq!(crate::citations_gate("", ""), Ok(()), "no commit");
}

#[test]
fn reads_the_messages_after_the_boundary_from_real_git() {
    let repo = scratch("citations");
    let _init = hermetic_git(&repo, &["init", "--quiet"]);
    let commit = |message: &str| {
        let _made = hermetic_git(
            &repo,
            &["commit", "--quiet", "--allow-empty", "-m", message],
        );
        hermetic_git(&repo, &["rev-parse", "HEAD"])
            .trim()
            .to_owned()
    };
    let _before = commit("docs: before the boundary, D15");
    let since = commit("docs: the boundary itself, D16");
    let after = commit("docs: after it\n\nAs D17 says, wrapped\nacross lines: D3-4.");
    let mut runner = system(repo.path());
    let listed = runner
        .capture(&crate::citations_log_command(&since))
        .expect("git log");
    let short: String = after.chars().take(7).collect();
    assert_eq!(
        crate::citations_gate(&listed, &format!("{since}\n")),
        Err(Failure {
            summary: "the history breaks the citation rules: 2 problems, listed above".to_owned(),
            details: vec![
                format!(
                    "commit {short}: it cites the findings `D3-4` before naming their deep review \
                     in full: name it at its first finding, as `finding B04-1 of the fourth deep \
                     review of block 2`"
                ),
                format!(
                    "commit {short}: it cites `D17` bare, which reads as a finding of a review it \
                     does not name: write a decision as `decision D15`"
                ),
            ],
            usage: false,
        }),
        "the commits after the boundary only, their whole messages"
    );
}

#[test]
fn reads_the_changelog_of_each_commit_marked_without_a_footer() {
    assert_eq!(
        marked_commits(&log(&[
            "feat(audio-core)!: break\n\nWhy.",
            "refactor!: break\n\nBREAKING CHANGE: the command is renamed",
            "feat: no mark!",
            "docs!: drop a page",
        ])),
        ["1a1a1a1a1a", "4d4d4d4d4d"]
    );
    // Conventional Commits' synonym is a footer too; an indented line, another case or a
    // plural is none, so the changelog of those commits is read.
    assert_eq!(
        marked_commits(&log(&[
            "fix!: break\n\nBREAKING-CHANGE: the command is renamed",
            "fix!: break\n\n  BREAKING CHANGE: the command is renamed",
            "fix!: break\n\nBreaking change: the command is renamed",
            "fix!: break\n\nBREAKING CHANGES: the command is renamed",
        ])),
        ["2b2b2b2b2b", "3c3c3c3c3c", "4d4d4d4d4d"]
    );
    // A footer that says nothing of what breaks, empty or blank, exempts nothing.
    assert_eq!(
        marked_commits(&log(&[
            "fix!: break\n\nBREAKING CHANGE:",
            "fix!: break\n\nBREAKING-CHANGE:   ",
            "fix!: break\n\nBREAKING CHANGE: x",
        ])),
        ["1a1a1a1a1a", "2b2b2b2b2b"]
    );
    assert_eq!(marked_commits(""), Vec::<&str>::new());
    assert_eq!(
        changelog_at_command("1a1a1a1a1a^").line(),
        "git cat-file blob 1a1a1a1a1a^:CHANGELOG.md"
    );
}

/// A changelog whose `[Unreleased]` holds `entries`, then a release holding `released`.
fn changelog(entries: &str, released: &str) -> String {
    format!(
        "# Changelog\n\n## [Unreleased]\n\n### Changed\n\n{entries}\n## [0.1.0] - 2026-11-01\n\n### Added\n\n{released}"
    )
}

#[test]
fn holds_a_mark_to_a_breaking_entry_it_adds_or_rewrites() {
    let before = changelog(
        "- **Breaking:** `a` is renamed,\n  wrapped.\n- A change.\n",
        "- **Breaking:** `r`.\n",
    );
    let accepted = [
        // Added, rewritten on its first line, rewritten on a line it wraps to.
        changelog(
            "- **Breaking:** `a` is renamed,\n  wrapped.\n- **Breaking:** `b`.\n- A change.\n",
            "- **Breaking:** `r`.\n",
        ),
        changelog(
            "- **Breaking:** `a` is renamed `c`,\n  wrapped.\n- A change.\n",
            "- **Breaking:** `r`.\n",
        ),
        changelog(
            "- **Breaking:** `a` is renamed,\n  wrapped again.\n- A change.\n",
            "- **Breaking:** `r`.\n",
        ),
    ];
    for after in accepted {
        assert_eq!(
            crate::breaking_marks_gate(&[("1a1a1a1a1a", before.clone(), after.clone())]),
            Ok(()),
            "{after}"
        );
    }
    let refused = [
        // Unchanged; another entry changed; the breaking entry removed; one added only to a
        // released section.
        before.clone(),
        changelog(
            "- **Breaking:** `a` is renamed,\n  wrapped.\n- A change, reworded.\n",
            "- **Breaking:** `r`.\n",
        ),
        changelog("- A change.\n", "- **Breaking:** `r`.\n"),
        changelog(
            "- **Breaking:** `a` is renamed,\n  wrapped.\n- A change.\n",
            "- **Breaking:** `r`.\n- **Breaking:** `s`.\n",
        ),
    ];
    for after in refused {
        assert_eq!(
            crate::breaking_marks_gate(&[("1a1a1a1a1a", before.clone(), after.clone())]),
            Err(Failure::from(
                "the history breaks the breaking rule: commit 1a1a1a1: its header carries `!`, \
                 but it adds or rewrites no breaking entry of CHANGELOG.md's [Unreleased] and \
                 has no `BREAKING CHANGE:` footer that says what breaks: add the entry that \
                 says it (`- **Breaking:** …`), or drop the `!`"
                    .to_owned()
            )),
            "{after}"
        );
    }
    assert_eq!(crate::breaking_marks_gate(&[]), Ok(()), "no commit marked");
}

#[test]
fn compares_the_changelogs_git_really_holds() {
    let repo = scratch("marks");
    let _init = hermetic_git(&repo, &["init", "--quiet"]);
    let commit = |message: &str, entries: &str| {
        std::fs::write(repo.join(CHANGELOG), changelog(entries, "")).expect("changelog written");
        let _add = hermetic_git(&repo, &["add", CHANGELOG]);
        let _made = hermetic_git(
            &repo,
            &["commit", "--quiet", "--allow-empty", "-m", message],
        );
        hermetic_git(&repo, &["rev-parse", "HEAD"])
            .trim()
            .to_owned()
    };
    let since = commit("docs: the boundary", "- A change.\n");
    let _marked = commit("feat!: break a", "- A change.\n- **Breaking:** `a`.\n");
    let unsaid = commit(
        "feat!: break b, unsaid",
        "- Another change.\n- **Breaking:** `a`.\n",
    );
    let _footed = commit(
        "feat!: break c\n\nBREAKING CHANGE: c is gone",
        "- Another change.\n- **Breaking:** `a`.\n",
    );
    // A filter the attributes name is never applied: the bytes as recorded.
    std::fs::write(repo.join(".git/info/attributes"), "*.md filter=hide\n").expect("attributes");
    let _filter = hermetic_git(&repo, &["config", "filter.hide.smudge", "true"]);
    let mut runner = system(repo.path());
    let listed = runner
        .capture(&crate::citations_log_command(&since))
        .expect("git log");
    let marked: Vec<(&str, String, String)> = marked_commits(&listed)
        .into_iter()
        .map(|hash| {
            let [before, after] = [format!("{hash}^"), hash.to_owned()].map(|revision| {
                runner
                    .capture(&changelog_at_command(&revision))
                    .expect("the changelog")
            });
            (hash, before, after)
        })
        .collect();
    assert_eq!(
        marked.len(),
        2,
        "the marked commits after the boundary, without a footer"
    );
    assert_eq!(
        crate::breaking_marks_gate(&marked),
        Err(Failure::from(format!(
            "the history breaks the breaking rule: commit {}: its header carries `!`, but it \
             adds or rewrites no breaking entry of CHANGELOG.md's [Unreleased] and has no \
             `BREAKING CHANGE:` footer that says what breaks: add the entry that says it \
             (`- **Breaking:** …`), or drop the `!`",
            unsaid.chars().take(7).collect::<String>()
        ))),
        "an entry added accepted, a mark with no entry refused"
    );
}

/// A changelog whose `[Unreleased]` holds `unreleased`, then the released sections
/// `released`, each a version and its entries, newest first.
fn released(unreleased: &str, sections: &[(&str, &str)]) -> String {
    let mut text = format!("# Changelog\n\nIntro.\n\n## [Unreleased]\n\n{unreleased}");
    for (version, entries) in sections {
        text.push_str("\n## [");
        text.push_str(version);
        text.push_str("] - 2026-11-01\n\n");
        text.push_str(entries);
    }
    text
}

/// What the gate says of `edits` made by commit 1a1a1a1a1a, its parent's changelog `parent`.
fn edits(parent: &str, own: &str) -> Result<(), Failure> {
    crate::released_history_gate(&[("1a1a1a1a1a", parent.to_owned(), own.to_owned())])
}

/// The refusal of an edit of the released section `version` by commit 1a1a1a1.
fn edited(version: &str) -> String {
    format!(
        "commit 1a1a1a1: it edits the released section [{version}] its parent holds: a released \
         section is never edited, an entry goes under [Unreleased] (a rebase may have moved one \
         there)"
    )
}

/// The refusal of a section `version` added by commit 1a1a1a1 out of a version commit's shape.
fn added(version: &str) -> String {
    format!(
        "commit 1a1a1a1: it adds the released section [{version}], which is not its parent's \
         [Unreleased] moved under one new heading, first, with nothing else: a version commit \
         only moves the entries"
    )
}

#[test]
fn accepts_an_entry_under_unreleased_and_a_version_commit_s_move() {
    let parent = released(
        "### Added\n\n- New.\n",
        &[("0.2.0", "### Added\n\n- Two.\n"), ("0.1.0", "- One.\n")],
    );
    for own in [
        // An entry added, rewritten, removed under [Unreleased].
        released(
            "### Added\n\n- New.\n- Newer.\n",
            &[("0.2.0", "### Added\n\n- Two.\n"), ("0.1.0", "- One.\n")],
        ),
        released(
            "### Added\n\n- New, reworded.\n",
            &[("0.2.0", "### Added\n\n- Two.\n"), ("0.1.0", "- One.\n")],
        ),
        released(
            "",
            &[("0.2.0", "### Added\n\n- Two.\n"), ("0.1.0", "- One.\n")],
        ),
        // The version commit: [Unreleased] moved, whole, under one new heading, first.
        released(
            "",
            &[
                ("0.3.0", "### Added\n\n- New.\n"),
                ("0.2.0", "### Added\n\n- Two.\n"),
                ("0.1.0", "- One.\n"),
            ],
        ),
    ] {
        assert_eq!(edits(&parent, &own), Ok(()), "{own}");
    }
    assert_eq!(crate::released_history_gate(&[]), Ok(()), "no commit");
}

#[test]
fn refuses_a_commit_that_edits_a_released_section() {
    let parent = released(
        "### Added\n\n- New.\n",
        &[("0.2.0", "### Added\n\n- Two.\n"), ("0.1.0", "- One.\n")],
    );
    let one = |own: String, said: String| {
        assert_eq!(
            edits(&parent, &own),
            Err(Failure::from(format!(
                "the history edits a released section of the changelog: {said}"
            ))),
            "{own}"
        );
    };
    // An entry a rebase dropped into the last release, one reworded there.
    one(
        released(
            "### Added\n\n- New.\n",
            &[
                ("0.2.0", "### Added\n\n- New.\n- Two.\n"),
                ("0.1.0", "- One.\n"),
            ],
        ),
        edited("0.2.0"),
    );
    one(
        released(
            "### Added\n\n- New.\n",
            &[("0.2.0", "### Added\n\n- Two.\n"), ("0.1.0", "- Uno.\n")],
        ),
        edited("0.1.0"),
    );
    // A section removed: the one above it, now last, loses the blank line that ended it.
    assert_eq!(
        edits(
            &parent,
            &released(
                "### Added\n\n- New.\n",
                &[("0.2.0", "### Added\n\n- Two.\n")]
            )
        ),
        Err(Failure {
            summary: "the history edits a released section of the changelog: 2 problems, \
                      listed above"
                .to_owned(),
            details: vec![edited("0.2.0"), edited("0.1.0")],
            usage: false,
        }),
        "a section removed"
    );
}

#[test]
fn refuses_a_released_section_added_out_of_a_version_commit_s_shape() {
    let parent = released(
        "### Added\n\n- New.\n",
        &[("0.2.0", "### Added\n\n- Two.\n"), ("0.1.0", "- One.\n")],
    );
    let one = |own: String, said: String| {
        assert_eq!(
            edits(&parent, &own),
            Err(Failure::from(format!(
                "the history edits a released section of the changelog: {said}"
            ))),
            "{own}"
        );
    };
    // A version commit that keeps an entry under [Unreleased], moves less or more than it,
    // or puts its section below another.
    one(
        released(
            "### Added\n\n- Kept.\n",
            &[
                ("0.3.0", "### Added\n\n- New.\n"),
                ("0.2.0", "### Added\n\n- Two.\n"),
                ("0.1.0", "- One.\n"),
            ],
        ),
        added("0.3.0"),
    );
    one(
        released(
            "",
            &[
                ("0.3.0", "### Added\n\n- New, reworded.\n"),
                ("0.2.0", "### Added\n\n- Two.\n"),
                ("0.1.0", "- One.\n"),
            ],
        ),
        added("0.3.0"),
    );
    one(
        released(
            "",
            &[
                ("0.2.0", "### Added\n\n- Two.\n"),
                ("0.1.5", "### Added\n\n- New.\n"),
                ("0.1.0", "- One.\n"),
            ],
        ),
        added("0.1.5"),
    );
    // Two sections at once; and a version commit that also edits an older one.
    assert_eq!(
        edits(
            &parent,
            &released(
                "",
                &[
                    ("0.4.0", "- New.\n"),
                    ("0.3.0", "### Added\n\n- New.\n"),
                    ("0.2.0", "### Added\n\n- Two.\n"),
                    ("0.1.0", "- One.\n")
                ]
            )
        ),
        Err(Failure {
            summary:
                "the history edits a released section of the changelog: 2 problems, listed above"
                    .to_owned(),
            details: vec![added("0.4.0"), added("0.3.0")],
            usage: false,
        }),
        "two sections"
    );
    assert_eq!(
        edits(
            &parent,
            &released(
                "",
                &[
                    ("0.3.0", "### Added\n\n- New.\n"),
                    ("0.2.0", "### Added\n\n- Two, reworded.\n"),
                    ("0.1.0", "- One.\n")
                ]
            )
        ),
        Err(Failure::from(format!(
            "the history edits a released section of the changelog: {}",
            edited("0.2.0")
        ))),
        "a version commit editing an older section"
    );
    // A parent with no [Unreleased] heading has nothing to move: a section with entries is
    // made of nothing it held.
    assert_eq!(
        edits(
            "# Changelog\n",
            "# Changelog\n\n## [0.1.0] - 2026-11-01\n\n- One.\n"
        ),
        Err(Failure::from(format!(
            "the history edits a released section of the changelog: {}",
            added("0.1.0")
        ))),
        "entries from nothing"
    );
}

#[test]
fn reads_the_commits_of_a_branch_that_edit_the_changelog_from_real_git() {
    let repo = scratch("released");
    let _init = hermetic_git(&repo, &["init", "--quiet"]);
    let commit = |message: &str, text: &str| {
        std::fs::write(repo.join(CHANGELOG), text).expect("changelog written");
        let _add = hermetic_git(&repo, &["add", CHANGELOG]);
        let _made = hermetic_git(
            &repo,
            &["commit", "--quiet", "--allow-empty", "-m", message],
        );
        hermetic_git(&repo, &["rev-parse", "HEAD"])
            .trim()
            .to_owned()
    };
    let _before = commit(
        "docs: before the base",
        &released("", &[("0.1.0", "- One.\n")]),
    );
    let base = commit(
        "docs: the base",
        &released("- New.\n", &[("0.1.0", "- One.\n")]),
    );
    let _version = commit(
        "chore(release): version 0.2.0",
        &released("", &[("0.2.0", "- New.\n"), ("0.1.0", "- One.\n")]),
    );
    let _untouched = hermetic_git(
        &repo,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "docs: no changelog",
        ],
    );
    let dropped = commit(
        "docs: an entry a rebase dropped",
        &released(
            "",
            &[("0.2.0", "- New.\n- Later.\n"), ("0.1.0", "- One.\n")],
        ),
    );
    let mut runner = system(repo.path());
    let listed = runner
        .capture(&changelog_commits_command(&base))
        .expect("git log");
    assert_eq!(
        listed.lines().count(),
        2,
        "the commits after the base that change the changelog"
    );
    let changed: Vec<(&str, String, String)> = listed
        .lines()
        .map(|hash| {
            let [before, after] = [format!("{hash}^"), hash.to_owned()].map(|revision| {
                runner
                    .capture(&changelog_at_command(&revision))
                    .expect("the changelog")
            });
            (hash, before, after)
        })
        .collect();
    assert_eq!(
        crate::released_history_gate(&changed),
        Err(Failure::from(format!(
            "the history edits a released section of the changelog: commit {}: it edits the \
             released section [0.2.0] its parent holds: a released section is never edited, an \
             entry goes under [Unreleased] (a rebase may have moved one there)",
            dropped.chars().take(7).collect::<String>()
        ))),
        "the version commit accepted, the entry dropped into its section refused"
    );
}
