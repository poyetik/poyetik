//! Tests of versions, the changelog and the release gates.

use alloc::collections::BTreeSet;
use std::path::Path;

use crate::tests::{
    CARGO, CHANGELOG_LISTED, CHANGES_MODE, LOG, PACKAGE, failed, found, hermetic_git, passing,
    scratch, system,
};
use crate::{
    Action, CARGO_TOML, CHANGELOG, Failure, Step, Version, check_steps, package_jsons,
    release_gate, run_steps,
};

/// The roadmap's manifest.
const ROADMAP_PACKAGE: &str = "apps/roadmap/package.json";

/// Every manifest correct except the roadmap one, with `text`.
fn roadmap_package(text: &str) -> Vec<(String, String)> {
    package_jsons()
        .into_iter()
        .map(|path| {
            let content = if path == ROADMAP_PACKAGE {
                text
            } else {
                PACKAGE
            };
            (path, content.to_owned())
        })
        .collect()
}

#[test]
fn parses_semantic_versions() {
    assert_eq!(
        Version::parse("0.1.0"),
        Some(Version {
            major: 0,
            minor: 1,
            patch: 0
        }),
        "basic"
    );
    assert_eq!(
        Version::parse("10.20.30"),
        Some(Version {
            major: 10,
            minor: 20,
            patch: 30
        }),
        "multi-digit"
    );
    for bad in [
        "",
        "1",
        "1.2",
        "1.2.3.4",
        "01.2.3",
        "1.02.3",
        "1.2.03",
        "1.2.x",
        "1..3",
        "-1.2.3",
        "1.2.3-rc.1",
        "+1.2.3",
    ] {
        assert_eq!(Version::parse(bad), None, "{bad:?} is not X.Y.Z");
    }
    assert_eq!(
        Version {
            major: 1,
            minor: 2,
            patch: 3
        }
        .to_string(),
        "1.2.3",
        "display"
    );
    assert!(
        Version::parse("0.10.0") > Version::parse("0.9.9"),
        "numeric ordering"
    );
}

#[test]
fn accepts_a_consistent_release_setup() {
    assert_eq!(
        release_gate(CARGO, &packages(PACKAGE), LOG),
        Ok(()),
        "current version is the latest release"
    );
    assert_eq!(
        release_gate(
            &CARGO.replace(
                "[workspace.package]\n",
                "[workspace.package]\n# One version.\n"
            ),
            &packages(PACKAGE),
            LOG
        ),
        Ok(()),
        "a line of the section that sets no key, passed over"
    );
    let next = CARGO.replace(
        "0.2.0\"\n\n[workspace.dependencies]",
        "0.3.0\"\n\n[workspace.dependencies]",
    );
    assert_eq!(
        release_gate(&next, &packages(&PACKAGE.replace("0.2.0", "0.3.0")), LOG),
        Ok(()),
        "a newer, unreleased version"
    );
    assert_eq!(
        release_gate(
            CARGO,
            &packages(PACKAGE),
            "# Changelog\n\n## [Unreleased]\n"
        ),
        Ok(()),
        "no release yet"
    );
}

#[test]
fn rejects_inconsistent_versions() {
    assert_eq!(
        release_gate(
            CARGO,
            &roadmap_package(r#"{"version": "0.3.0", "engines": {"node": ">=22.18"}}"#),
            LOG
        ),
        found(
            "the versions and the changelog",
            &[format!(
                "{ROADMAP_PACKAGE}: version 0.3.0 differs from the workspace version 0.2.0"
            )]
        ),
        "different versions"
    );
    assert_eq!(
        release_gate(CARGO, &roadmap_package("not json"), LOG),
        found(
            "the versions and the changelog",
            &[
                format!(
                    "{ROADMAP_PACKAGE}: engines.node is (missing), the packages support Node.js \
                     >=22.18 (NODE_FLOOR)"
                ),
                format!(
                    "{ROADMAP_PACKAGE}: version (missing) differs from the workspace version 0.2.0"
                )
            ]
        ),
        "unreadable package"
    );
    assert_eq!(
        release_gate(
            CARGO,
            &packages(r#"{"version": "0.1.0", "engines": {"node": ">=22.18"}}"#),
            LOG
        ),
        found(
            "the versions and the changelog",
            &package_jsons()
                .iter()
                .map(|path| format!(
                    "{path}: version 0.1.0 differs from the workspace version 0.2.0"
                ))
                .collect::<Vec<_>>()
        ),
        "every manifest is checked"
    );
    assert_eq!(
        release_gate(
            "[workspace]\n",
            &packages(r#"{"version": 1, "engines": {"node": ">=22.18"}}"#),
            LOG
        ),
        found(
            "the versions and the changelog",
            &[format!(
                "{CARGO_TOML}: [workspace.package] version must be X.Y.Z"
            )]
        ),
        "no workspace version, and none in the package either"
    );
    let bad = CARGO.replace(
        "0.2.0\"\n\n[workspace.dependencies]",
        "0.2\"\n\n[workspace.dependencies]",
    );
    assert_eq!(
        release_gate(&bad, &packages(&PACKAGE.replace("0.2.0", "0.2")), LOG),
        found(
            "the versions and the changelog",
            &[format!(
                "{CARGO_TOML}: [workspace.package] version must be X.Y.Z"
            )]
        ),
        "not X.Y.Z"
    );
    let old = CARGO.replace(
        "0.2.0\"\n\n[workspace.dependencies]",
        "0.1.9\"\n\n[workspace.dependencies]",
    );
    assert_eq!(
        release_gate(&old, &packages(&PACKAGE.replace("0.2.0", "0.1.9")), LOG),
        found(
            "the versions and the changelog",
            &["version 0.1.9 is older than the latest release 0.2.0".to_owned()]
        ),
        "older than released"
    );
}

#[test]
fn rejects_a_malformed_changelog() {
    assert_eq!(
        release_gate(
            CARGO,
            &packages(PACKAGE),
            "Changelog\n## [0.2.0] - 2026-11-07\n"
        ),
        found(
            "the versions and the changelog",
            &[
                format!("{CHANGELOG}: must start with \"# Changelog\""),
                format!("{CHANGELOG}: the first section must be \"## [Unreleased]\"")
            ]
        ),
        "missing title and unreleased section"
    );
    for heading in [
        "## [0.2] - 2026-11-07",
        "## 0.2.0 - 2026-11-07",
        "## [0.2.0] 2026-11-07",
        "## [0.2.0] - 26-11-07",
        "## [0.2.0] - 2026-1-07",
        "## [0.2.0] - 2026-11-7",
        "## [0.2.0] - 2026-11-07-01",
        "## [0.2.0] - 2026-11",
        "## [0.2.0] - 2026-aa-07",
    ] {
        assert_eq!(
            release_gate(
                CARGO,
                &packages(PACKAGE),
                &format!("# Changelog\n## [Unreleased]\n{heading}\n")
            ),
            found(
                "the versions and the changelog",
                &[format!("{CHANGELOG}: malformed heading \"{heading}\"")]
            ),
            "{heading}"
        );
    }
    for order in [
        "## [0.1.0] - 2026-01-01\n## [0.2.0] - 2026-02-01",
        "## [0.2.0] - 2026-01-01\n## [0.2.0] - 2026-02-01",
    ] {
        assert_eq!(
            release_gate(
                CARGO,
                &packages(PACKAGE),
                &format!("# Changelog\n## [Unreleased]\n{order}\n")
            ),
            found(
                "the versions and the changelog",
                &[format!(
                    "{CHANGELOG}: releases must be in strictly decreasing order"
                )]
            ),
            "{order}"
        );
    }
}

#[test]
fn requires_every_package_to_support_the_node_floor() {
    for (engines, read) in [
        (r#""engines": {"node": ">=22.17"}"#, ">=22.17"),
        (r#""engines": {"node": ">=22.18.1"}"#, ">=22.18.1"),
        (r#""engines": {}"#, "(missing)"),
    ] {
        let manifest = format!(r#"{{"version": "0.2.0", {engines}}}"#);
        assert_eq!(
            release_gate(CARGO, &roadmap_package(&manifest), LOG)
                .map_err(|failure| failure.summary),
            Err(format!(
                "the versions and the changelog: {ROADMAP_PACKAGE}: engines.node is {read}, the packages support Node.js >=22.18 (NODE_FLOOR)"
            )),
            "{engines}"
        );
    }
    assert_eq!(
        release_gate(CARGO, &roadmap_package(r#"{"version": "0.2.0"}"#), LOG),
        found(
            "the versions and the changelog",
            &[format!(
                "{ROADMAP_PACKAGE}: engines.node is (missing), the packages support Node.js >=22.18 (NODE_FLOOR)"
            )]
        ),
        "no engines"
    );
}

/// A changelog with two released sections, as the merge base holds it.
const RELEASED: &str = "# Changelog\n\n## [Unreleased]\n\n- next.\n\n## [0.2.0] - 2026-11-09\n\n\
                        - two.\n\n## [0.1.0] - 2026-11-08\n\n- one.\n";

#[test]
fn keeps_every_released_section_byte_for_byte() {
    let at = ("fed4560", "origin/main");
    let base = "fed4560 (merge base with origin/main)";
    let restore = "copy it back as fed4560 holds it (see: git show fed4560:CHANGELOG.md)";
    let context = "the released changelog sections";
    for (changelog, why) in [
        (RELEASED.to_owned(), "unchanged"),
        (
            RELEASED.replace("- next.", "- next, reworded."),
            "the unreleased section edited",
        ),
        (
            RELEASED.replace(
                "## [0.2.0]",
                "## [0.3.0] - 2026-11-10\n\n- three.\n\n## [0.2.0]",
            ),
            "a version added",
        ),
    ] {
        assert_eq!(
            crate::released_sections_gate(Some(RELEASED), &changelog, at),
            Ok(()),
            "{why}"
        );
    }
    assert_eq!(
        crate::released_sections_gate(None, "anything\n", at),
        Ok(()),
        "no changelog at the base: nothing released"
    );
    assert_eq!(
        crate::released_sections_gate(Some(RELEASED), &RELEASED.replace("- one.", "- One."), at),
        failed(format!(
            "{context}: CHANGELOG.md:13: the released section [0.1.0] differs from the one at {base}: \
             a released section is never edited: {restore}"
        )),
        "a released section edited, its first differing line named"
    );
    for (changelog, at_line, why) in [
        (
            RELEASED.replace("- one.\n", "- one.\n\n"),
            14_u32,
            "a line added at its end",
        ),
        (
            RELEASED.replace("- one.\n", "- one."),
            13_u32,
            "its last line break removed",
        ),
        (
            RELEASED.replace("- one.\n", "- one.\r\n"),
            13_u32,
            "a line ending changed",
        ),
    ] {
        assert_eq!(
            crate::released_sections_gate(Some(RELEASED), &changelog, at)
                .map_err(|failure| failure.summary),
            Err(format!(
                "the released changelog sections: CHANGELOG.md:{at_line}: the released section [0.1.0] differs from the one at fed4560 (merge base with origin/main): a released section is never edited: copy it back as fed4560 holds it (see: git show fed4560:CHANGELOG.md)"
            )),
            "{why}"
        );
    }
    assert_eq!(
        crate::released_sections_gate(
            Some(RELEASED),
            &RELEASED
                .replace("2026-11-09", "2026-11-10")
                .replace("- one.\n", ""),
            at
        ),
        failed(format!(
            "{context}: 2 problems, listed above\n\
             CHANGELOG.md:7: the released section [0.2.0] differs from the one at {base}: a released \
             section is never edited: {restore}\n\
             CHANGELOG.md:13: the released section [0.1.0] differs from the one at {base}: a released \
             section is never edited: {restore}"
        )),
        "a heading's date changed, a line removed: each section named"
    );
    assert_eq!(
        crate::released_sections_gate(
            Some(RELEASED),
            &RELEASED.replace("## [0.1.0] - 2026-11-08\n\n- one.\n", ""),
            at
        ),
        failed(format!(
            "{context}: CHANGELOG.md: the released section [0.1.0] of {base} is missing: {restore}"
        )),
        "a released section removed"
    );
}

#[test]
fn reads_the_changelog_real_git_holds_at_the_merge_base_with_main() {
    let dir = scratch("released-sections");
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    std::fs::write(dir.join("README.md"), "x\n").expect("a file");
    let _add = hermetic_git(&dir, &["add", "."]);
    let _first = hermetic_git(&dir, &["commit", "--quiet", "-m", "without"]);
    let without = hermetic_git(&dir, &["rev-parse", "HEAD"]);
    std::fs::write(dir.join("CHANGELOG.md"), RELEASED).expect("a changelog");
    let _add_log = hermetic_git(&dir, &["add", "."]);
    let _second = hermetic_git(&dir, &["commit", "--quiet", "-m", "with"]);
    let with = hermetic_git(&dir, &["rev-parse", "HEAD"]);
    let mut runner = system(dir.path());
    assert_eq!(
        crate::file_at(&mut runner, without.trim(), "CHANGELOG.md")
            .map_err(|failure| failure.summary),
        Ok(None),
        "none at a commit without it"
    );
    assert_eq!(
        crate::file_at(&mut runner, with.trim(), "CHANGELOG.md").map_err(|failure| failure.summary),
        Ok(Some(RELEASED.to_owned())),
        "its bytes at a commit with it"
    );
    let _branch = hermetic_git(&dir, &["checkout", "--quiet", "-b", "work"]);
    assert_eq!(
        crate::release::released_sections(&mut runner, &RELEASED.replace("- one.", "- One."))
            .map_err(|failure| failure.summary),
        Err(format!(
            "the released changelog sections: CHANGELOG.md:13: the released section [0.1.0] \
             differs from the one at {with} (merge base with main): a released section is never \
             edited: copy it back as {with} holds it (see: git show {with}:CHANGELOG.md)",
            with = with.trim()
        )),
        "a changelog against main's at the merge base"
    );
    assert_eq!(
        hermetic_git(&dir, &["show", &format!("{}:CHANGELOG.md", with.trim())]),
        RELEASED,
        "the command given shows the sections as released"
    );
    assert_eq!(
        crate::release::released_sections(&mut runner, RELEASED).map_err(|failure| failure.summary),
        Ok(()),
        "as released"
    );
}

#[test]
fn reads_the_released_sections_against_the_integration_branch() {
    let step: Vec<Step> = check_steps(CHANGES_MODE)
        .into_iter()
        .filter(|step| step.action == Action::VersionGate)
        .collect();
    let mut fake = passing();
    let listed = fake.files.insert(
        format!("capture {}", CHANGELOG_LISTED.0),
        "CHANGELOG.md\n".to_owned(),
    );
    assert!(listed.is_some(), "the changelog listed at the base");
    let shown = fake.files.insert(
        "capture git show fed4560000000000000000000000000000000000:CHANGELOG.md".to_owned(),
        LOG.replace("2026", "2025"),
    );
    assert!(shown.is_none(), "fresh fake");
    let base = "fed4560000000000000000000000000000000000 (merge base with origin/dev)";
    assert_eq!(
        run_steps(&step, &mut fake, &mut Vec::new()),
        Err(Failure {
            summary: "One version everywhere, changelog well formed, released sections as the \
                      integration branch holds them: the released changelog sections: 3 problems, listed above"
                .to_owned(),
            details: [(11_u8, "0.2.0"), (13, "0.1.10"), (15, "0.1.2")]
                .map(|(line, version)| {
                    format!(
                        "CHANGELOG.md:{line}: the released section [{version}] differs from the one \
                         at {base}: a released section is never edited: copy it back as fed4560000000000000000000000000000000000 holds it (see: git show fed4560000000000000000000000000000000000:CHANGELOG.md)"
                    )
                })
                .to_vec(),
            usage: false,
        }),
        "the changelog against the one at the merge base with main"
    );
    let mut baseless = passing();
    crate::tests::with_integration_refs(&mut baseless, &[]);
    assert_eq!(
        run_steps(&step, &mut baseless, &mut Vec::new()).map_err(|failure| failure.summary),
        Err("One version everywhere, changelog well formed, released sections as the integration branch holds them: no merge base with origin/dev, origin/main or main to read the released changelog sections from (fetch or create one of them)".to_owned()),
        "no base"
    );
    let mut unreadable = passing();
    unreadable.broken = Some(CHANGELOG_LISTED.0.to_owned());
    assert_eq!(
        run_steps(&step, &mut unreadable, &mut Vec::new()).map_err(|failure| failure.summary),
        Err("One version everywhere, changelog well formed, released sections as the integration branch holds them: cannot read CHANGELOG.md at the merge base fed4560000000000000000000000000000000000: cannot run `git ls-tree --name-only fed4560000000000000000000000000000000000 -- CHANGELOG.md`: not found".to_owned()),
        "git cannot list it"
    );
}

/// A changelog whose `[Unreleased]` holds `entries`, above a released breaking entry.
fn unreleased_with(entries: &str) -> String {
    format!(
        "# Changelog\n\n## [Unreleased]\n\n{entries}\n## [0.1.0] - 2026-11-08\n\n\
         - **Breaking:** `Released` changed.\n"
    )
}

#[test]
fn reads_the_names_each_breaking_entry_cites() {
    let changelog = unreleased_with(
        "- **Breaking:** `audio_wasm::Engine` is `audio_host::Engine<N>`, `Block<S, N>` \
         takes it, `Create::create` (`create<S, N>`) too; ABI `0x5059_0005`, `{ a, b? }`, \
         `audio_host::new_name`.\n\
         - `NotBreaking` changed.\n  - **Breaking** inside an entry.\n\
         - **Breaking (names):** `x.y` and `--flag`.\n- **Breaking:** none cited.\n",
    );
    assert_eq!(
        crate::release::breaking_entries(&changelog),
        vec![
            (
                5,
                [
                    "Engine", "Engine", "Block", "create", "create", "b", "new_name"
                ]
                .map(str::to_owned)
                .to_vec()
            ),
            (8, vec!["y".to_owned(), "flag".to_owned()]),
            (9, vec![]),
        ],
        "the last identifier of each code span before its generics or arguments, a number \
         none; entries of [Unreleased] only, each with its line"
    );
}

#[test]
fn refuses_a_breaking_entry_citing_nothing_the_last_version_has() {
    let at = ("fed4560", "origin/main");
    let held: BTreeSet<String> = ["Engine", "Changelog"].map(str::to_owned).into();
    let refused = |line: u8, names: &str| {
        format!(
            "CHANGELOG.md:{line}: a breaking entry cites no name that fed4560 (merge base with \
             origin/main) holds ({names}): name what it changes as the last version has it \
             (see: git diff --stat fed4560), or it breaks nothing released"
        )
    };
    let unsaid = |line: u8, names: &str| {
        format!(
            "CHANGELOG.md:{line}: a breaking entry cites {names}, which fed4560 (merge base with \
             origin/main) does not hold and no entry under `### Added` cites: say what the \
             release adds in its added entry, and in the breaking entry what changes of the last \
             version"
        )
    };
    assert_eq!(
        crate::breaking_names_gate(
            &unreleased_with(
                "### Added\n\n- `audio_host::Host`, wrapped\n  in `Wrap`.\n\n### Changed\n\n\
                 - **Breaking:** `audio_wasm::Engine` is `audio_host::Host` in `Wrap`, \
                 `0x5059_0005`.\n"
            ),
            &held,
            at
        ),
        Ok(()),
        "a name the last version has, every new one cited by an added entry, a number naming \
         nothing"
    );
    assert_eq!(
        crate::breaking_names_gate(
            &unreleased_with(
                "### Added\n\n- `Other`.\n\n### Changed\n\n- `Host`, changed.\n\
                 - **Breaking:** `Engine` is `Host`, then `Wrap` and `Host`.\n\
                 ### Fixed\n\n- `Wrap`.\n"
            ),
            &held,
            at
        ),
        failed(format!(
            "the breaking entries of the changelog: {}",
            unsaid(12, "Host, Wrap")
        )),
        "a new name cited only by an entry of another kind, each named once, in its order"
    );
    assert_eq!(
        crate::breaking_names_gate(&unreleased_with("- `New` added.\n"), &BTreeSet::new(), at),
        Ok(()),
        "no breaking entry; the released one is never read"
    );
    assert_eq!(
        crate::breaking_names_gate(
            &unreleased_with("- **Breaking:** `audio_host::Host` changed.\n"),
            &held,
            at
        ),
        failed(format!(
            "the breaking entries of the changelog: {}",
            refused(5, "Host")
        )),
        "a name only this branch added"
    );
    for tagged in [
        "**Breaking (`audio-Engine`):** `audio_host::Host` changed",
        "**Breaking (`Engine` command line):** `audio_host::Host` changed",
        "**Breaking (`Engine::run()` callers):** `audio_host::Host` changed",
        "**Breaking (`Engine`, its run (and stop)):** `audio_host::Host` changed",
    ] {
        assert_eq!(
            crate::breaking_names_gate(&unreleased_with(&format!("- {tagged}.\n")), &held, at),
            failed(format!(
                "the breaking entries of the changelog: {}",
                refused(5, "Host")
            )),
            "{tagged}: the part an entry is tagged with is no name it changes"
        );
    }
    assert_eq!(
        crate::breaking_names_gate(
            &unreleased_with(
                "- **Breaking:** nothing cited.\n- **Breaking:** `New`, `Newer` changed.\n"
            ),
            &held,
            at
        ),
        found(
            "the breaking entries of the changelog",
            &[refused(5, "it cites none"), refused(6, "New, Newer")]
        ),
        "each entry at fault, on its line"
    );
}

/// What the breaking names gate answers, through real git, in a repository at `dir` whose
/// merge base with main holds `released_name`, after `configure` ran there: for a breaking
/// entry citing it, for one citing only a name of the branch and a part of a word, and for
/// no breaking entry; with the merge base.
fn breaking_names_answers(
    dir: &Path,
    configure: &dyn Fn(&Path),
) -> (String, Vec<Result<(), String>>) {
    let _init = hermetic_git(dir, &["init", "--quiet", "--initial-branch=main"]);
    std::fs::write(dir.join("CHANGELOG.md"), "# Changelog\n").expect("a changelog");
    std::fs::write(
        dir.join("lib.rs"),
        "pub fn released_name() {}\npub fn other() {}\n",
    )
    .expect("a source");
    let _add = hermetic_git(dir, &["add", "."]);
    let _commit = hermetic_git(dir, &["commit", "--quiet", "-m", "docs: released"]);
    let base = hermetic_git(dir, &["rev-parse", "HEAD"]).trim().to_owned();
    let _branch = hermetic_git(dir, &["checkout", "--quiet", "-b", "work"]);
    std::fs::write(dir.join("lib.rs"), "pub fn new_name() {}\n").expect("a source");
    let _changed = hermetic_git(dir, &["commit", "--quiet", "-am", "feat!: rename"]);
    configure(dir);
    let mut runner = system(dir.to_path_buf());
    let answers = [
        "### Added\n\n- `new_name`.\n\n### Changed\n\n- **Breaking:** `released_name` is \
         `new_name`.\n",
        "- **Breaking:** `new_name` and `released` changed.\n",
        "- `x` added.\n",
        // No name at all in the only entry searched: it was judged by nothing.
        "- **Breaking:** the module changed.\n",
        "### Changed\n\n- `released_name` and `new_name`.\n",
        "### Fixed\n\n- `new_name`.\n",
        // Names that start one another: each judged alone.
        "### Removed\n\n- `released`, `released_name` and `released_name_more`.\n",
    ]
    .map(|entry| {
        crate::release::breaking_names(&mut runner, &unreleased_with(entry))
            .map_err(|failure| failure.summary)
    })
    .to_vec();
    (base, answers)
}

/// The answers [`breaking_names_answers`] must give, at the merge base `base`.
fn expected_breaking_names(base: &str) -> Vec<Result<(), String>> {
    vec![
        Ok(()),
        Err(format!(
            "the breaking entries of the changelog: CHANGELOG.md:5: a breaking entry cites no \
             name that {base} (merge base with main) holds (new_name, released): name what it \
             changes as the last version has it (see: git diff --stat {base}), or it breaks \
             nothing released"
        )),
        Ok(()),
        Err(format!(
            "the breaking entries of the changelog: CHANGELOG.md:5: a breaking entry cites no \
             name that {base} (merge base with main) holds (it cites none): name what it \
             changes as the last version has it (see: git diff --stat {base}), or it breaks \
             nothing released"
        )),
        Ok(()),
        Err(format!(
            "the changed and fixed entries of the changelog: CHANGELOG.md:7: a changed or fixed \
             entry cites no name that {base} (merge base with main) holds (new_name): name what \
             it changes as the last version has it (see: git diff --stat {base}), or say it in \
             the entry under `### Added` of what the release adds"
        )),
        Err(format!(
            "the removed entries of the changelog: CHANGELOG.md:7: a removed entry cites \
             released, released_name_more, which {base} (merge base with main) does not hold: \
             [Unreleased] removes only what the last version had (see: git diff --stat {base})"
        )),
    ]
}

#[test]
fn searches_the_names_real_git_holds_at_the_merge_base_with_main() {
    let dir = scratch("breaking-names");
    let (base, answers) = breaking_names_answers(&dir, &|_| {});
    assert_eq!(
        answers,
        expected_breaking_names(&base),
        "a name the merge base holds, the new one apart; a name only the branch holds, and a \
         part of a word, are not found; no breaking entry, nothing searched"
    );
}

#[test]
fn searches_the_names_whatever_the_user_s_git_configuration() {
    let dir = scratch("breaking-names-hostile");
    let (base, answers) = breaking_names_answers(&dir, &|repository| {
        for (key, value) in [
            ("grep.lineNumber", "true"),
            ("grep.column", "true"),
            ("grep.fullName", "true"),
            ("grep.patternType", "perl"),
            ("grep.extendedRegexp", "true"),
            ("color.ui", "always"),
            ("color.grep", "always"),
        ] {
            let _set = hermetic_git(repository, &["config", key, value]);
        }
        // Finding H11-1 of the fifth deep review of visual block 2 (#34): attributes
        // marking every file binary.
        std::fs::write(repository.join(".git/info/attributes"), "* binary\n")
            .expect("the attributes");
    });
    assert_eq!(
        answers,
        expected_breaking_names(&base),
        "git grep's names alone, never a line or column number before them"
    );
}

#[test]
fn searches_the_breaking_names_against_the_integration_branch() {
    let step: Vec<Step> = check_steps(CHANGES_MODE)
        .into_iter()
        .filter(|step| step.action == Action::VersionGate)
        .collect();
    let breaking = LOG.replace("- x\n", "- **Breaking:** `Gone` and `Kept` changed.\n");
    let search = "capture git grep --color=never --no-line-number --no-column --only-matching \
                  -h --text --word-regexp \
                  --extended-regexp -e (Changelog|Gone|Kept) \
                  fed4560000000000000000000000000000000000 -- :(exclude,literal)crates/visual-gpu/vendor/wgpu-hal/ :(exclude,literal)tooling/wgsl/vendor/wgpu-hal/";
    let mut fake = passing();
    let _log = fake.files.insert(CHANGELOG.to_owned(), breaking);
    let _found = fake
        .files
        .insert(search.to_owned(), "Changelog\nKept\n".to_owned());
    assert_eq!(
        run_steps(&step, &mut fake, &mut Vec::new()),
        Ok(()),
        "a name the merge base holds"
    );
    let citing = || {
        let mut cited = passing();
        let _changelog = cited.files.insert(
            CHANGELOG.to_owned(),
            LOG.replace("- x\n", "- **Breaking:** `Gone` and `Kept` changed.\n"),
        );
        let _searched = cited
            .files
            .insert(search.to_owned(), "Changelog\nKept\n".to_owned());
        cited
    };
    assert_eq!(
        crate::tests::unrefused("the names the changelog cites", &step, &citing),
        Vec::<String>::new(),
        "each broken call refused or said"
    );
    // Finding H11-1 of the fifth deep review of visual block 2 (#34): the title's word was
    // searched but never asserted found, so `Binary file … matches`, a line of no name,
    // read as every name lacking.
    let _binary = fake.files.insert(
        search.to_owned(),
        "Binary file fed4560000000000000000000000000000000000:CHANGELOG.md matches\n".to_owned(),
    );
    assert_eq!(
        run_steps(&step, &mut fake, &mut Vec::new()),
        failed(
            "One version everywhere, changelog well formed, released sections as the integration branch holds them: git \
             grep found no `Changelog`, the word of the changelog's title, at the merge base \
             fed4560000000000000000000000000000000000: its output is not the words it matched, \
             so no name it cites can be judged"
        ),
        "the title's word not found"
    );
    let _lost = fake
        .files
        .insert(search.to_owned(), "Changelog\n".to_owned());
    assert_eq!(
        run_steps(&step, &mut fake, &mut Vec::new()).map_err(|failure| failure.summary),
        Err("One version everywhere, changelog well formed, released sections as the integration branch holds them: the breaking entries of the changelog: CHANGELOG.md:9: a breaking entry cites no name that fed4560000000000000000000000000000000000 (merge base with origin/dev) holds (Gone, Kept): name what it changes as the last version has it (see: git diff --stat fed4560000000000000000000000000000000000), or it breaks nothing released".to_owned()),
        "none found"
    );
    let _unsearched = fake.files.remove(search);
    assert_eq!(
        run_steps(&step, &mut fake, &mut Vec::new()).map_err(|failure| failure.summary),
        Err("One version everywhere, changelog well formed, released sections as the integration branch holds them: cannot search the names the changelog's entries cite at the merge base fed4560000000000000000000000000000000000: `git grep --color=never --no-line-number --no-column --only-matching -h --text --word-regexp --extended-regexp -e (Changelog|Gone|Kept) fed4560000000000000000000000000000000000 -- :(exclude,literal)crates/visual-gpu/vendor/wgpu-hal/ :(exclude,literal)tooling/wgsl/vendor/wgpu-hal/` exited with code 1: failed".to_owned()),
        "git cannot search"
    );
}

/// Every workspace manifest with the same content.
fn packages(text: &str) -> Vec<(String, String)> {
    package_jsons()
        .into_iter()
        .map(|path| (path, text.to_owned()))
        .collect()
}

/// The refusal of the entry at `line` of a changelog by [`crate::duplicate_entries_gate`],
/// repeating the one at `first` for `why`.
fn repeated(line: u8, first: u8, why: &str) -> String {
    format!(
        "CHANGELOG.md:{line}: this entry and the one at line {first} describe one change \
         ({why}): keep one entry per change, saying it from the last version"
    )
}

#[test]
fn refuses_two_entries_of_one_change_by_their_opening_or_their_names() {
    let context = "the entries of [Unreleased]";
    let gate = |entries: &str| crate::duplicate_entries_gate(&unreleased_with(entries));
    // The thresholds the cases below are built around.
    assert_eq!(
        (crate::SAME_OPENING, crate::SAME_NAMES),
        (8, 3),
        "as stated"
    );
    // A rebase's copy (kept twice in the history): the same opening, then each wording.
    assert_eq!(
        gate(
            "- The engine's output stage (`spec/engine-design.md`, decision 12): after the \
             plan, every non-finite sample is replaced.\n\n\
             - The engine's output stage (`spec/engine-design.md`, decision 12): after the \
             plan, before delivery, every non-finite sample is replaced and reported.\n"
        ),
        failed(format!(
            "{context}: {}",
            repeated(7, 5, "both open with the same 8 words")
        )),
        "the same opening"
    );
    // Its other copy (kept once in the history): the same names, worded apart.
    assert_eq!(
        gate(
            "- **Breaking:** `audio_core::CoreError` has three variants more: \
             `TooManyChannels` (with the `Direction` of the channels refused), `OfflineOnly` \
             and `Unbuilt`.\n\
             - **Breaking:** `audio_core::CoreError` has five variants more: `TooManyChannels` \
             (with the `Direction` of the channels refused), `OfflineOnly`, `Unbuilt`, \
             `StageChannels` and `UsedStage`.\n"
        ),
        failed(format!(
            "{context}: {}",
            repeated(6, 5, "both cite 5 of the 7 code spans either cites")
        )),
        "the same names"
    );
    // Two changes of one function from the history: six words alike, and three of five
    // spans alike.
    assert_eq!(
        gate(
            "- `WasmEngine.create` and the benchmarks' counted instance read the engine's \
             explanation without checking it (`ModuleError`).\n\
             - `WasmEngine.create` and the benchmarks' counted instance took any `engine_load` \
             result other than 1 for a refused patch (`ModuleError`).\n\
             - engine-wasm: `renderOffline` refuses a negative number of frames with a \
             `RangeError`, as `capture` and `captureEngine` do.\n\
             - engine-wasm: `renderOffline`, `capture` and `captureEngine` no longer wait \
             forever (`AudioContext`).\n"
        ),
        Ok(()),
        "two changes each"
    );
    // The longest opening two entries of a released section share (0.22.0): 7 words.
    assert_eq!(
        gate(
            "- The history gate holds each commit after the merge base with `main` to the \
             changelog's released sections (`released_history_gate`, #24 step 199).\n\
             - The history gate holds each commit after `CITATIONS_SINCE` whose header carries \
             `!` to its changelog (`breaking_marks_gate`, #24 step 147).\n"
        ),
        Ok(()),
        "seven words alike, from a released section"
    );
}

#[test]
fn takes_two_entries_for_one_change_from_its_thresholds_on() {
    let context = "the entries of [Unreleased]";
    let gate = |entries: &str| crate::duplicate_entries_gate(&unreleased_with(entries));
    // At each threshold, and one below: seven words alike, then eight; two spans alike in
    // three, then three in four; four spans alike in six, then in seven.
    assert_eq!(
        gate("- one two three four five six seven a.\n- one two three four five six seven b.\n"),
        Ok(()),
        "seven words"
    );
    assert_eq!(
        gate(
            "- one two three four five six seven eight a.\n- one two three four five six seven eight b.\n"
        ),
        failed(format!(
            "{context}: {}",
            repeated(6, 5, "both open with the same 8 words")
        )),
        "eight words"
    );
    assert_eq!(
        gate("- `a` and `b`.\n- Then `a`, `b` and `c`.\n"),
        Ok(()),
        "two spans alike"
    );
    assert_eq!(
        gate("- `a`, `b` and `c`.\n- Then `a`, `b`, `c` and `d`.\n"),
        failed(format!(
            "{context}: {}",
            repeated(6, 5, "both cite 3 of the 4 code spans either cites")
        )),
        "three spans alike, of four"
    );
    assert_eq!(
        gate("- `a`, `b`, `c`, `d` and `e`.\n- Then `a`, `b`, `c`, `d` and `f`.\n"),
        failed(format!(
            "{context}: {}",
            repeated(6, 5, "both cite 4 of the 6 code spans either cites")
        )),
        "two thirds exactly"
    );
    assert_eq!(
        gate("- `a`, `b`, `c`, `d` and `e`.\n- Then `a`, `b`, `c`, `d`, `f` and `g`.\n"),
        Ok(()),
        "four spans alike, of seven"
    );
    // Across the kinds of change, each later copy, and never a line within an entry nor
    // the released sections.
    assert_eq!(
        gate(
            "### Added\n\n- `a`, `b` and `c` added.\n\n### Changed\n\n\
             - `a`, `b` and `c` changed.\n  - `a`, `b` and `c` inside it.\n\
             - Again `a`, `b` and `c`.\n"
        ),
        found(
            context,
            &[
                repeated(11, 7, "both cite 3 of the 3 code spans either cites"),
                repeated(13, 7, "both cite 3 of the 3 code spans either cites"),
            ]
        ),
        "each copy, of the first entry it repeats"
    );
    assert_eq!(
        crate::duplicate_entries_gate(
            "# Changelog\n\n## [Unreleased]\n\n- `x`, `y` and `z` added.\n\n\
             ## [0.1.0] - 2026-11-08\n\n- `x`, `y` and `z` added.\n- `x`, `y` and `z` again.\n"
        ),
        Ok(()),
        "released sections are never read"
    );
}

#[test]
fn refuses_a_breaking_entry_spelled_otherwise_than_the_gates_read_it() {
    let refused = |line: u8| {
        format!(
            "CHANGELOG.md:{line}: a breaking entry opens `- **Breaking:**` or `- **Breaking \
             (<part>):**`, the forms the gates of breaking changes read"
        )
    };
    assert_eq!(
        crate::breaking_spellings_gate(&unreleased_with(
            "- **Breaking:** `Released` changed.\n- **Breaking (names):** `x` renamed.\n\
             - **Breaking (`f()` callers):** `x` renamed.\n\
             - `Breaking` is a word.\n- Breakage of a cable.\n  - **BREAKING:** inside an entry.\n\
             - The gates read the breaking entries.\n"
        )),
        Ok(()),
        "the canonical forms, other words and lines within an entry"
    );
    for (entry, form) in [
        ("- **BREAKING:** `x` changed.\n", "upper case"),
        ("- Breaking: `x` changed.\n", "no bold"),
        ("- breaking change: `x`.\n", "lower case"),
        ("- *Breaking*: `x` changed.\n", "italics"),
        ("- __Breaking:__ `x` changed.\n", "underscore bold"),
        ("- _Breaking_: `x` changed.\n", "underscore italics"),
        ("- `x` changed (breaking).\n", "a mark at its end"),
        (
            "- `x` changed (Breaking change).\n",
            "a mark of another wording",
        ),
        ("- `x` changed, breaking.\n", "a word at its end"),
        (
            "- **Breaking(`audio-core`):** `x` changed.\n",
            "no space before its part",
        ),
        (
            "- **Breaking  (`audio-core`):** `x` changed.\n",
            "two spaces before its part",
        ),
        (
            "- **Breaking (`audio-core`)**: `x` changed.\n",
            "its bold closed before the colon",
        ),
        (
            "- **Breaking**: `x` changed.\n",
            "untagged, its bold closed first",
        ),
        (
            "- **Breaking (`audio-core`) `x` changed.\n",
            "a part never closed",
        ),
        ("- **Breakings:** `x` changed.\n", "another word"),
    ] {
        assert_eq!(
            crate::breaking_spellings_gate(&unreleased_with(entry)),
            failed(format!(
                "the breaking entries of the changelog: {}",
                refused(5)
            )),
            "{form}"
        );
    }
    assert_eq!(
        crate::breaking_spellings_gate(
            "# Changelog\n\n## [Unreleased]\n\n## [0.1.0] - 2026-11-08\n\n- BREAKING: `x`.\n"
        ),
        Ok(()),
        "released sections are never read"
    );
}

#[test]
fn refuses_an_entry_whose_straight_quotes_do_not_pair() {
    let unpaired = failed(
        "the breaking entries of the changelog: CHANGELOG.md:5: an entry holds an odd count of \
         straight quotes (`\"`), which pair from one to the next: write an inch as `12-inch`, \
         close the quotation, or name a lone quote in words, a double quote",
    );
    for (entry, form) in [
        (
            "- The 12\" panel changed: a breaking change, see \"x\".\n",
            "an inch mark pairing with a later quotation, hiding a phrasing between them",
        ),
        ("- The 12\" panel changed.\n", "an inch mark alone"),
        (
            "- The gate reads \"a, \"b\" and \"c\".\n",
            "a quotation left open among closed ones",
        ),
    ] {
        assert_eq!(
            crate::breaking_spellings_gate(&unreleased_with(entry)),
            unpaired,
            "{form}"
        );
    }
    assert_eq!(
        crate::breaking_spellings_gate(&unreleased_with("- The `12\"` panel changed.\n")),
        unpaired,
        "a code span is no exemption: the count is of the whole entry"
    );
    assert_eq!(
        crate::breaking_spellings_gate(&unreleased_with(
            "- The 12-inch panel and the `12in` one changed, \"x\" and \"y\" too.\n"
        )),
        Ok(()),
        "quotes paired, an inch written out"
    );
}

#[test]
fn reads_on_past_a_mark_nothing_closes() {
    // A mark nothing closes quotes nothing: the words after it are read, never skipped.
    let refused = failed(
        "the breaking entries of the changelog: CHANGELOG.md:5: a breaking entry opens \
         `- **Breaking:**` or `- **Breaking (<part>):**`, the forms the gates of breaking \
         changes read",
    );
    for (entry, form) in [
        (
            "- `x changed: a breaking change.\n",
            "after a backtick nothing closes",
        ),
        (
            "- The \u{201c}x panel changed: a breaking change.\n",
            "after a typographic quotation mark nothing closes",
        ),
        (
            "- A span of two (`` ` ``), then `x`, then ``y: a breaking change.\n",
            "after a run of two no run of two closes",
        ),
        (
            "- `` `x` `` changed: a breaking change.\n",
            "after a span of two holding a span of one",
        ),
    ] {
        assert_eq!(
            crate::breaking_spellings_gate(&unreleased_with(entry)),
            refused,
            "{form}"
        );
    }
}

#[test]
fn quotes_every_word_up_to_the_mark_that_closes() {
    // A phrasing deep inside a span or a quotation, after words of its own: a reader that
    // ended the span early, at its first character or its first word, would read it.
    for (entry, form) in [
        (
            "- The gate names \"each entry that breaks callers\" in its doc.\n",
            "straight quotes",
        ),
        (
            "- The gate names `each entry that breaks callers` in its doc.\n",
            "a code span",
        ),
        (
            "- The gate names ``each entry that breaks callers`` in its doc.\n",
            "a span of two backticks",
        ),
        (
            "- The gate names \u{201c}each entry that breaks callers\u{201d} in its doc.\n",
            "typographic double quotes",
        ),
        (
            "- The gate names \u{2018}each entry that breaks callers\u{2019} in its doc.\n",
            "typographic single quotes",
        ),
    ] {
        assert_eq!(
            crate::breaking_spellings_gate(&unreleased_with(entry)),
            Ok(()),
            "{form}"
        );
    }
}

#[test]
fn refuses_an_entry_that_says_it_breaks_inside_a_sentence() {
    let refused = failed(
        "the breaking entries of the changelog: CHANGELOG.md:5: a breaking entry opens \
         `- **Breaking:**` or `- **Breaking (<part>):**`, the forms the gates of breaking \
         changes read",
    );
    // Each phrasing, written out here rather than read from the list under test, in a
    // sentence of its own: dropping one of the list fails its sentence, and adding one
    // fails the count until its sentence is written.
    let phrasings = [
        "a breaking change",
        "this breaking change",
        "is breaking",
        "breaks callers",
        "breaks users",
        "breaks existing",
        "breaks compatibility",
        "breaks backward",
        "breaks backwards",
        "breaks the API",
        "breaks the public",
        "incompatible change",
        "incompatible changes",
        "backward-incompatible",
        "backwards-incompatible",
        "backward incompatible",
    ];
    assert_eq!(phrasings.len(), super::BREAKING_PHRASES.len());
    // Each denial before each denied compatibility, written out the same way.
    let denied = [
        "not backward compatible",
        "not backwards compatible",
        "not backward-compatible",
        "not backwards-compatible",
        "no longer backward compatible",
        "no longer backwards compatible",
        "no longer backward-compatible",
        "no longer backwards-compatible",
        "isn't backward compatible",
        "isn't backwards compatible",
        "isn't backward-compatible",
        "isn't backwards-compatible",
    ];
    assert_eq!(
        denied.len(),
        super::DENIALS.len() * super::NOT_COMPATIBLE.len()
    );
    for phrase in phrasings.into_iter().chain(denied) {
        let entry = format!("- `Released` changed, which {phrase} of it.\n");
        assert_eq!(
            crate::breaking_spellings_gate(&unreleased_with(&entry)),
            refused,
            "{phrase}"
        );
    }
    for (entry, form) in [
        ("- `x` changed: A Breaking Change.\n", "in another case"),
        (
            "- `x` changed, which is a\n  breaking change.\n",
            "wrapped across two lines",
        ),
        (
            "- `x` changed, which breaks\n  callers.\n",
            "wrapped after its verb",
        ),
        (
            "- `x` changed (not backward-compatible).\n",
            "in parentheses",
        ),
        ("- `x` changed: a _breaking_ change.\n", "in emphasis"),
        (
            "- `x` isn\u{2019}t backward compatible.\n",
            "with a typographic apostrophe",
        ),
    ] {
        assert_eq!(
            crate::breaking_spellings_gate(&unreleased_with(entry)),
            refused,
            "{form}"
        );
    }
    assert_eq!(
        crate::breaking_spellings_gate(&unreleased_with(
            "- **Breaking:** `x` changed, a breaking change that breaks callers.\n"
        )),
        Ok(()),
        "in a breaking entry of the one form"
    );
}

#[test]
fn accepts_every_class_of_the_changelog_s_other_uses_of_break() {
    // Of each class the measurement found (CHANGELOG.md, 2026-11-29), a sentence of a
    // released entry, word for word: a gate or its subject, a law a value breaks, a change
    // breaking nothing, a line break, and a name holding the word.
    for (entry, class) in [
        (
            "- The version step refuses an entry citing no name that is a word of that \
             commit's tree (`breaking_names_gate`) and an entry saying it breaks in another \
             form than `- **Breaking`.\n",
            "a gate and its subject",
        ),
        (
            "- It refuses an entry that marks itself breaking at its end, in parentheses or \
             by its last word, outside the one form the gates of breaking changes read.\n",
            "the gates of breaking changes",
        ),
        (
            "- Each law is proven to catch a box that breaks it, at the last value of every \
             dimension too.\n",
            "a law a value breaks",
        ),
        (
            "- `ParamSpecError` holds the parameter and the rule its range breaks \
             (`RangeRule`, under Added).\n",
            "a rule a value breaks",
        ),
        (
            "- `VisualError`, `Trace`, `BoxError` and `SetupError`, so that adding one later \
             breaks no caller.\n",
            "a change breaking no caller",
        ),
        (
            "- A match outside their crate needs a wildcard arm and a variant added later \
             breaks none.\n",
            "a change breaking none",
        ),
        (
            "- Every error of the command is one line, wgpu's multi-line errors, a command \
             holding a line break and a current directory it cannot read.\n",
            "a line break",
        ),
        (
            "- Its history gate refuses a commit after 0.6.0 (`BREAKING_SINCE`) that adds a \
             breaking entry to the changelog without `!`.\n",
            "a name holding the word",
        ),
        (
            "- Stepping, slow motion, breakpoints and rewinding are host features on top.\n",
            "a word holding it",
        ),
        (
            "- The format is compatible, and not backward in time.\n",
            "a near phrasing, made up",
        ),
        (
            "- The history gate holds each commit after `CITATIONS_SINCE` whose header \
             carries `!` to its changelog (`breaking_marks_gate`, #24 step 147): unless a \
             `BREAKING CHANGE:` footer says what breaks, the commit adds or rewrites a \
             breaking entry of `[Unreleased]`, read whole across its lines against its \
             parent's.\n",
            "a phrasing in a code span, the entry of 0.19.0",
        ),
        (
            "- The gate refuses an entry that calls itself \"a breaking change\" in a \
             sentence.\n",
            "a phrasing quoted",
        ),
        (
            "- `x` changed; breaks `callers`.\n",
            "an object in a code span",
        ),
        (
            "- A span of two, ``x ` y``, quotes a lone backtick and \"a breaking change\".\n",
            "a phrasing quoted after a span of two backticks holding one",
        ),
        (
            "- ``a breaking change`` and `x`.\n",
            "a phrasing in a span of two backticks",
        ),
        (
            "- The gate refuses an entry that calls itself \u{201c}a breaking change\u{201d} \
             in a sentence.\n",
            "a phrasing in typographic double quotes",
        ),
        (
            "- The gate refuses an entry that calls itself \u{2018}a breaking change\u{2019} \
             in a sentence.\n",
            "a phrasing in typographic single quotes",
        ),
    ] {
        assert_eq!(
            crate::breaking_spellings_gate(&unreleased_with(entry)),
            Ok(()),
            "{class}"
        );
    }
}

#[test]
fn accepts_an_unpaired_quote_once_its_remedy_is_applied() {
    // Finding A13 of the fifth catch-up review of xtask and CI: the refusal offered a code
    // span, which it still refuses. Each remedy it gives, applied, makes the entry accepted.
    let unpaired = failed(
        "the breaking entries of the changelog: CHANGELOG.md:5: an entry holds an odd count of \
         straight quotes (`\"`), which pair from one to the next: write an inch as `12-inch`, \
         close the quotation, or name a lone quote in words, a double quote",
    );
    for (refused, remedied) in [
        (
            "- The 12\" panel changed.\n",
            "- The 12-inch panel changed.\n",
        ),
        (
            "- The gate reads \"a, \"b\" and \"c\".\n",
            "- The gate reads \"a\", \"b\" and \"c\".\n",
        ),
        (
            "- The reader refuses a lone `\"` in a name.\n",
            "- The reader refuses a lone double quote in a name.\n",
        ),
    ] {
        assert_eq!(
            crate::breaking_spellings_gate(&unreleased_with(refused)),
            unpaired,
            "{refused}"
        );
        assert_eq!(
            crate::breaking_spellings_gate(&unreleased_with(remedied)),
            Ok(()),
            "{remedied}"
        );
    }
}

#[test]
fn reads_a_denied_breaking_phrasing_as_no_claim() {
    // Finding A12 of the fifth catch-up review of xtask and CI: "which is not a breaking
    // change" was refused as a claim. Each denial right before a phrasing denies it.
    for entry in [
        "- `x` changed, which is not a breaking change.\n",
        "- `x` changed, which isn't a breaking change.\n",
        "- `x` changed, which is no longer a breaking change.\n",
        "- `x` changed, and no longer breaks callers.\n",
        "- `x` changed, which isn\u{2019}t a breaking change.\n",
        "- `x` changed, which is not\n  a breaking change.\n",
    ] {
        assert_eq!(
            crate::breaking_spellings_gate(&unreleased_with(entry)),
            Ok(()),
            "{entry}"
        );
    }
    let refused = failed(
        "the breaking entries of the changelog: CHANGELOG.md:5: a breaking entry opens \
         `- **Breaking:**` or `- **Breaking (<part>):**`, the forms the gates of breaking \
         changes read",
    );
    for (entry, form) in [
        ("- `x` changed, which is a breaking change.\n", "no denial"),
        (
            "- `x` is not new, and is a breaking change.\n",
            "a denial elsewhere in the sentence",
        ),
        (
            "- `x` changed, not a fix but a breaking change.\n",
            "a denial before other words",
        ),
    ] {
        assert_eq!(
            crate::breaking_spellings_gate(&unreleased_with(entry)),
            refused,
            "{form}"
        );
    }
    // A denial read across punctuation and code spans hid a claim the last version refused:
    // whitespace alone may part a denial from what it denies, in every rewrap of the entry.
    for (entry, form) in [
        (
            "- `Plan::new` returns `Result`, not `Plan`: a breaking change for callers.",
            "a code span and a colon",
        ),
        (
            "- `x` returns `Result`, not `Plan`. A breaking change for callers.",
            "a period",
        ),
        (
            "- `x` changed: not: a breaking change for callers.",
            "a colon",
        ),
        (
            "- `x` changed, which is not, however, a breaking change.",
            "a comma",
        ),
        (
            "- `x` changed, which is not `y` a breaking change.",
            "a code span alone",
        ),
    ] {
        // Every rewrap but the break after the list's `-`, which leaves no entry.
        let rewrapped = crate::tests::rewraps("CHANGELOG.md", entry)
            .into_iter()
            .filter(|text| !text.starts_with("-\n"));
        for text in core::iter::once(entry.to_owned()).chain(rewrapped) {
            assert_eq!(
                crate::breaking_spellings_gate(&unreleased_with(&format!("{text}\n"))),
                refused,
                "{form}: {text:?}"
            );
        }
    }
}

#[test]
fn reads_a_denial_through_emphasis_and_its_own_words_only() {
    // A denial in emphasis was refused, a denial whose words a code span parted was read,
    // a `t` with no apostrophe was read as one, and the compatibility path still read a
    // denial across punctuation.
    let refused = failed(
        "the breaking entries of the changelog: CHANGELOG.md:5: a breaking entry opens \
         `- **Breaking:**` or `- **Breaking (<part>):**`, the forms the gates of breaking \
         changes read",
    );
    for entry in [
        "- `x` changed, which is *not* a breaking change.",
        "- `x` changed, which is _not_ a breaking change.",
        "- `x` changed, which is **not** a breaking change.",
        "- `x` changed, which is not *a breaking change*.",
        "- `x` changed, which is no _longer_ a breaking change.",
        "- `x` changed, which isn\u{2019}t a breaking change.",
        "- `x` returns `Result`, not `Plan`: backward compatible for callers.",
    ] {
        assert_eq!(
            crate::breaking_spellings_gate(&unreleased_with(&format!("{entry}\n"))),
            Ok(()),
            "{entry}"
        );
    }
    for entry in [
        "- `x` changed, which is *not*: a breaking change.",
        "- `x` changed, which is no `y` longer a breaking change.",
        "- `x` changed, which is no, longer a breaking change.",
        "- `x` changed over T a breaking change.",
        "- `x` changed, which is not backward compatible.",
        "- `x` changed, which is *not* backward compatible.",
        "- `x` changed, which isn\u{2019}t backward-compatible.",
        "- `x` changed, which is no longer backwards compatible.",
    ] {
        let rewrapped = crate::tests::rewraps("CHANGELOG.md", entry)
            .into_iter()
            .filter(|text| !text.starts_with("-\n"));
        for text in core::iter::once(entry.to_owned()).chain(rewrapped) {
            assert_eq!(
                crate::breaking_spellings_gate(&unreleased_with(&format!("{text}\n"))),
                refused,
                "{text:?}"
            );
        }
    }
}

#[test]
fn refuses_every_line_of_unreleased_its_gates_do_not_read() {
    let refused = |lines: &[u8]| {
        let problems: Vec<String> = lines
            .iter()
            .map(|line| {
                format!(
                    "CHANGELOG.md:{line}: a line of [Unreleased] is blank, a heading `### \
                     <kind>` (Added, Changed, Deprecated, Removed, Fixed, Security), an entry \
                     `- <text>`, or a line indented below an entry"
                )
            })
            .collect();
        found("the shape of [Unreleased]", &problems)
    };
    assert_eq!(
        crate::CHANGE_KINDS,
        [
            "Added",
            "Changed",
            "Deprecated",
            "Removed",
            "Fixed",
            "Security"
        ],
        "Keep a Changelog's kinds"
    );
    assert_eq!(
        crate::unreleased_shape_gate(&unreleased_with(
            "### Added\n\n- **Breaking:** `x` changed,\n  wrapped.\n  - a list in it.\n\n\
             \t  and a tab.\n\n### Changed\n   \n### Deprecated\n### Removed\n### Fixed\n\
             ### Security\n- An entry.\n"
        )),
        Ok(()),
        "every shape it reads, each kind"
    );
    for (entries, form) in [
        ("* **Breaking:** `x` changed.\n", "another bullet"),
        ("+ **Breaking:** `x` changed.\n", "a plus bullet"),
        ("1. **Breaking:** `x` changed.\n", "a numbered entry"),
        ("-**Breaking:** `x` changed.\n", "no space after the bullet"),
        ("-  **Breaking:** `x` changed.\n", "two spaces"),
        ("- \n", "an empty entry"),
        ("A paragraph.\n", "a paragraph"),
        ("### Other\n", "another kind"),
        ("#### Added\n", "another level"),
        (
            "  indented, under no entry.\n",
            "a line indented under no entry",
        ),
    ] {
        assert_eq!(
            crate::unreleased_shape_gate(&unreleased_with(entries)),
            refused(&[5]),
            "{form}"
        );
    }
    assert_eq!(
        crate::unreleased_shape_gate(&unreleased_with(
            "- An entry.\n### Fixed\n  under a heading.\n* one\n* two\n"
        )),
        refused(&[7, 8, 9]),
        "every line, each with its number; a heading ends the entry above it"
    );
    assert_eq!(
        crate::unreleased_shape_gate(
            "# Changelog\n\nA preamble.\n* free\n\n## [Unreleased]\n\n## [0.1.0] - 2026-11-08\n\n* old\n"
        ),
        Ok(()),
        "the preamble and the released sections are never read"
    );
    assert_eq!(
        crate::unreleased_shape_gate("# Changelog\n\n* no section\n"),
        Ok(()),
        "no section, nothing read (the release gate refuses it)"
    );
}

#[test]
fn refuses_the_kinds_of_change_out_of_order_or_twice() {
    let after = |line: u8, heading: &str, before: &str| {
        format!(
            "CHANGELOG.md:{line}: `### {heading}` after `### {before}`: the kinds of change \
             come once each, in Keep a Changelog's order (Added, Changed, Deprecated, Removed, \
             Fixed, Security)"
        )
    };
    assert_eq!(
        crate::unreleased_shape_gate(&unreleased_with(
            "### Fixed\n\n- One.\n\n### Changed\n\n- Two.\n"
        )),
        found("the shape of [Unreleased]", &[after(9, "Changed", "Fixed")]),
        "Changed after Fixed"
    );
    assert_eq!(
        crate::unreleased_shape_gate(&unreleased_with(
            "### Added\n- One.\n### Added\n- Two.\n### Security\n### Added\n"
        )),
        found(
            "the shape of [Unreleased]",
            &[after(7, "Added", "Added"), after(10, "Added", "Security")]
        ),
        "a kind twice, each named at its line"
    );
    // A kind repeated after one out of order: named too, after the furthest kind before it.
    assert_eq!(
        crate::unreleased_shape_gate(&unreleased_with("### Changed\n### Added\n### Changed\n")),
        found(
            "the shape of [Unreleased]",
            &[after(6, "Added", "Changed"), after(7, "Changed", "Changed")]
        ),
        "a kind repeated after one out of order"
    );
    assert_eq!(
        crate::unreleased_shape_gate(&unreleased_with("### Changed\n- One.\n### Fixed\n- Two.\n")),
        Ok(()),
        "kinds left out, the rest in order"
    );
}

#[test]
fn refuses_a_blank_line_between_two_entries_of_one_section() {
    let split = |lines: &[u8]| {
        let problems: Vec<String> = lines
            .iter()
            .map(|line| {
                format!(
                    "CHANGELOG.md:{line}: a blank line between two entries of one section: the \
                     entries of a section follow each other, one list"
                )
            })
            .collect();
        found("the shape of [Unreleased]", &problems)
    };
    assert_eq!(
        crate::unreleased_shape_gate(&unreleased_with("### Added\n\n- One.\n\n- Two.\n")),
        split(&[8]),
        "one blank line, named at its line"
    );
    assert_eq!(
        crate::unreleased_shape_gate(&unreleased_with(
            "### Added\n\n- One,\n  wrapped.\n\n \n- Two.\n- Three.\n\n\n- Four.\n"
        )),
        split(&[9, 13]),
        "after a wrapped entry, a run of blank lines named at its first, each split"
    );
    assert_eq!(
        crate::unreleased_shape_gate(&unreleased_with(
            "### Added\n\n- One,\n\n  continued after a blank line.\n- Two.\n\n### Fixed\n\n\
             - Three.\n"
        )),
        Ok(()),
        "a blank line inside an entry, or around a heading, splits no list"
    );
}

#[test]
fn reads_an_entry_with_the_lines_indented_below_it() {
    assert_eq!(
        crate::release::unreleased_entries(&unreleased_with(
            "### Added\n\n- One `a`\n  wrapped `b\n  c`.\n\n  and on.\n- Two.\n### Fixed\n\
             \x20 under a heading.\n- Three.\n"
        )),
        vec![
            (7, "One `a` wrapped `b c`. and on.".to_owned()),
            (12, "Two.".to_owned()),
            (15, "Three.".to_owned())
        ],
        "each entry whole, a span wrapped across lines one span; a heading ends it"
    );
    let gate = |entries: &str| crate::duplicate_entries_gate(&unreleased_with(entries));
    assert_eq!(
        gate(
            "- First change.\n  It cites `a`, `b` and `c`.\n- Second change.\n  Again `a`, `b` and `c`.\n"
        ),
        failed(format!(
            "the entries of [Unreleased]: {}",
            repeated(7, 5, "both cite 3 of the 3 code spans either cites")
        )),
        "the spans of the lines below an entry are the entry's"
    );
    assert_eq!(
        crate::release::breaking_entries(&unreleased_with(
            "- **Breaking:** the first,\n  `wrapped::Name` below it.\n"
        )),
        vec![(5, vec!["Name".to_owned()])],
        "a breaking entry's names below its first line"
    );
}

#[test]
fn reports_every_gate_of_the_version_step_that_fails() {
    // The gates of one step are independent: each runs whatever the others found, so that
    // one run reports every failure (`all_of`), as the full check reports every failed step.
    let step: Vec<Step> = check_steps(CHANGES_MODE)
        .into_iter()
        .filter(|step| step.action == Action::VersionGate)
        .collect();
    let mut fake = passing();
    let changelog = LOG.replace(
        "- x\n",
        "- One `a`, `b` and `c`.\n- Again `a`, `b` and `c`.\n- **BREAKING:** `y` changed.\n\
         * An entry under another bullet.\n",
    );
    let _changelog = fake.files.insert(CHANGELOG.to_owned(), changelog);
    assert_eq!(
        run_steps(&step, &mut fake, &mut Vec::new()),
        Err(Failure {
            summary: "One version everywhere, changelog well formed, released sections as the \
                      integration branch holds them: 3 gates failed, listed above"
                .to_owned(),
            details: [
                "the shape of [Unreleased]: CHANGELOG.md:12: a line of [Unreleased] is blank, a \
                 heading `### <kind>` (Added, Changed, Deprecated, Removed, Fixed, Security), \
                 an entry `- <text>`, or a line indented below an entry",
                "the entries of [Unreleased]: CHANGELOG.md:10: this entry and the one at line 9 \
                 describe one change (both cite 3 of the 3 code spans either cites): keep one \
                 entry per change, saying it from the last version",
                "the breaking entries of the changelog: CHANGELOG.md:11: a breaking entry opens \
                 `- **Breaking:**` or `- **Breaking (<part>):**`, the forms the gates of breaking \
                 changes read",
            ]
            .map(str::to_owned)
            .to_vec(),
            usage: false,
        }),
        "every failure of the step, each gate's summary"
    );
}

#[test]
fn refuses_two_entries_sharing_a_long_run_of_words() {
    let context = "the entries of [Unreleased]";
    let gate = |entries: &str| crate::duplicate_entries_gate(&unreleased_with(entries));
    // Pins the run decided on 2026-12-10, between the 18 words two distinct entries shared
    // and the 31 of the pair a block kept: changing it changes that decision.
    assert_eq!(crate::SAME_RUN, 20, "decided on 2026-12-10");
    // The pair a block kept (second deep review of visual block 2, B7-2): its added entry, then its
    // breaking one, worded from the same sentence, with different openings and one span alike.
    assert_eq!(
        gate(
            "- No visual box may output a subnormal value or -0: the finite-values law refuses \
             both (a box writes 0 instead), so that a target flushing subnormals to zero, as \
             GPUs do, cannot change an image's bits or its hash (`spec/visual-design.md`, \
             section 3).\n\
             - **Breaking:** a visual box may no longer output a subnormal value or -0, a \
             contract `VisualBox::render` now states: the finite-values law refuses both (a \
             box writes 0 instead), so that a target flushing subnormals to zero, as GPUs do, \
             cannot change an image's bits or its hash (`spec/visual-design.md`, section 3); \
             a box that wrote one fails the laws.\n"
        ),
        failed(format!(
            "{context}: {}",
            repeated(6, 5, "both hold the same run of 20 words")
        )),
        "a sentence kept in two entries"
    );
    // The longest run two distinct entries of a released section share (0.1.0, the old name
    // of the native tool apart): 18 words, one rule applied to two tools.
    assert_eq!(
        gate(
            "- The oracle prints every verdict and error line safely, like the native tool: \
             what it quotes from the corpus (a case name or JSON key, a WAV chunk id, the JSON \
             parser's excerpt of a file) has its control, bidirectional and line-separator \
             characters escaped as `\\u{..}` and is cut after 1,000 characters (`oneLine`). A \
             crafted key or chunk id can no longer drive the terminal or split a `FAIL` verdict \
             into two lines.\n\
             - The roadmap CLI prints every error as one safe line, like the native tool: what \
             it quotes (an argument, a field of `board.json`, the JSON parser's excerpt of the \
             file) has its control, bidirectional and line-separator characters escaped as \
             `\\u{..}` and is cut after 1,000 characters (`oneLine`).\n"
        ),
        Ok(()),
        "two entries of one rule"
    );
    // At the threshold, and one below, the run inside each entry.
    let run = |words: usize| {
        let shared: Vec<String> = (1..=words).map(|word| format!("w{word}")).collect();
        let shared = shared.join(" ");
        gate(&format!(
            "- First: {shared} then one.\n- Second, otherwise: {shared} and two.\n"
        ))
    };
    assert_eq!(run(19), Ok(()), "nineteen words alike");
    assert_eq!(
        run(20),
        failed(format!(
            "{context}: {}",
            repeated(6, 5, "both hold the same run of 20 words")
        )),
        "twenty"
    );
}

#[test]
fn refuses_a_removed_entry_naming_what_the_last_version_lacked() {
    let at = ("fed4560", "origin/main");
    let found: BTreeSet<String> = ["Image", "new", "Released"].map(str::to_owned).into();
    let gate = |entries: &str| crate::removed_names_gate(&unreleased_with(entries), &found, at);
    assert_eq!(
        gate(
            "### Added\n\n- `DisplaySizeMismatch` and `OutOfMemory` added.\n\n### Removed\n\n\
             - `Image::new`, gone: its replacement belongs to the entry that adds it.\n"
        ),
        Ok(()),
        "every name a removed entry cites, the last version held; other kinds are not read"
    );
    // The entries a block's rebase left under Removed (second deep review of visual block 2,
    // B14-2): a variant added on the branch and removed again, or never released.
    assert_eq!(
        gate(
            "### Removed\n\n- `GpuError::DisplaySizeMismatch` replaces `Image`'s check.\n\
             - Nothing named.\n\n### Fixed\n\n- `OutOfMemory` fixed.\n"
        ),
        failed(
            "the removed entries of the changelog: CHANGELOG.md:7: a removed entry cites \
             DisplaySizeMismatch, which fed4560 (merge base with origin/main) does not hold: \
             [Unreleased] removes only what the last version had (see: git diff --stat \
             fed4560)"
        ),
        "a name only the branch held; an entry naming nothing has nothing to check"
    );
    assert_eq!(
        gate("### Removed\n- `Gone` and `Lost`, before any blank line, `Gone` once.\n"),
        failed(
            "the removed entries of the changelog: CHANGELOG.md:6: a removed entry cites Gone, \
             Lost, which fed4560 (merge base with origin/main) does not hold: [Unreleased] \
             removes only what the last version had (see: git diff --stat fed4560)"
        ),
        "every name missing"
    );
}

#[test]
fn requires_each_changed_or_fixed_entry_to_cite_what_the_last_version_had() {
    // Lesson 2 of the docs batch of the fifth deep review of visual block 2 (#34), from
    // finding H10-7: a Fixed entry said what the page module's tests read, which the last
    // version did not have.
    // Finding K6-7 of the sixth: the words of `cargo xtask check`, held by every version, let
    // any entry opening with it pass; finding MB-3 of the seventh, `cargo xtask` alone too.
    let held: BTreeSet<String> = ["bless", "check", "full", "released", "xtask"]
        .map(str::to_owned)
        .into();
    let log = unreleased_with(
        "### Added\n\n- `new` alone, an added entry.\n\n### Changed\n\n- `released` and \
         `new`.\n- **Breaking:** `new`, another gate's.\n- `new` alone,\n  wrapped.\n\n\
         ### Fixed\n\n- The page module's runner reads `web-page` as written.\n- A fix naming \
         nothing.\n- `bless` writes it.\n- `cargo xtask check --full` reads `new`.\n\
         - `cargo xtask check` passes.\n- `cargo xtask check` reads `released`.\n\
         - `cargo xtask bless` starts.\n- `cargo xtask` starts.\n",
    );
    let refused = |line: usize, names: &str| {
        format!(
            "CHANGELOG.md:{line}: a changed or fixed entry cites no name that abc (merge base \
             with main) holds ({names}): name what it changes as the last version has it (see: \
             git diff --stat abc), or say it in the entry under `### Added` of what the release \
             adds"
        )
    };
    assert_eq!(
        crate::changed_names_gate(&log, &held, ("abc", "main")),
        found(
            "the changed and fixed entries of the changelog",
            &[
                refused(13, "new"),
                refused(18, "page"),
                refused(19, "it cites none, the check itself apart"),
                refused(21, "new"),
                refused(22, "it cites none, the check itself apart"),
                refused(25, "it cites none, the check itself apart")
            ]
        ),
        "each entry none of whose names the last version holds, the breaking and added ones apart"
    );
    assert_eq!(
        crate::changed_names_gate(
            &unreleased_with("### Fixed\n\n- `bless` writes it.\n"),
            &held,
            ("abc", "main")
        ),
        Ok(()),
        "a fix of what the last version had"
    );
}

#[test]
fn searches_the_removed_names_against_the_integration_branch() {
    let step: Vec<Step> = check_steps(CHANGES_MODE)
        .into_iter()
        .filter(|step| step.action == Action::VersionGate)
        .collect();
    let removed = LOG.replace("- x\n", "- x\n\n### Removed\n\n- `Gone` and `Kept`.\n");
    let search = "capture git grep --color=never --no-line-number --no-column --only-matching \
                  -h --text --word-regexp \
                  --extended-regexp -e (Changelog|Gone|Kept) \
                  fed4560000000000000000000000000000000000 -- :(exclude,literal)crates/visual-gpu/vendor/wgpu-hal/ :(exclude,literal)tooling/wgsl/vendor/wgpu-hal/";
    let mut fake = passing();
    let _log = fake.files.insert(CHANGELOG.to_owned(), removed);
    let _found = fake
        .files
        .insert(search.to_owned(), "Changelog\nKept\nGone\n".to_owned());
    assert_eq!(
        run_steps(&step, &mut fake, &mut Vec::new()),
        Ok(()),
        "both names held at the merge base"
    );
    let _lost = fake
        .files
        .insert(search.to_owned(), "Changelog\nKept\n".to_owned());
    assert_eq!(
        run_steps(&step, &mut fake, &mut Vec::new()).map_err(|failure| failure.summary),
        Err("One version everywhere, changelog well formed, released sections as the integration branch holds them: the removed entries of the changelog: CHANGELOG.md:13: a removed entry cites Gone, which fed4560000000000000000000000000000000000 (merge base with origin/dev) does not hold: [Unreleased] removes only what the last version had (see: git diff --stat fed4560000000000000000000000000000000000)".to_owned()),
        "one name the merge base lacks"
    );
}
