//! Tests of what changed since the mutation base, and how far a change widens the mutants to test.

use alloc::collections::BTreeSet;
use core::fmt::Write as _;
use std::path::Path;

use crate::tests::{
    CHANGES, COMMON_DIR, DEV_HOLDS_MAIN, FAKE_JOBS, Fake, HERMETIC, HOST, INTEGRATION_BASE,
    INTEGRATION_REFS, LINKER, LISTED, MAIN_BASE, MERGE_BASE, NEW_RUST_FILES, PROVEN, UNTRACKED,
    diff_since, failed, fake_revision, fixture_metadata, hermetic_git, mutate_changes,
    one_line_change, passing, proof_record, record_path, revision_answers,
    rust_mutation_of_changes, scratch, since_base, system, with_integration_refs,
    without_dispatch_sources,
};
use crate::{
    CHANGES_DIFF, MEASURED_BASE, PROOF_RECORDS, RustCrate, Step, SystemRunner, Target,
    UNVIABLE_REPORT, changes_mutants_command, mutants_steps, run_steps,
};

#[test]
fn mutates_the_changes_since_the_merge_base_with_the_upstream() {
    let mut fake = passing();
    let mut out = Vec::new();
    assert_eq!(
        run_steps(&rust_mutation_of_changes(), &mut fake, &mut out),
        Ok(()),
        "mutated"
    );
    assert_eq!(
        fake.ran,
        vec![
            "capture git ls-files -v -z",
            "capture git ls-files -z",
            "capture git ls-files -s -z",
            "capture git merge-base HEAD @{upstream}",
            "write target/xtask/mutants-base",
            "capture git rev-parse --git-common-dir",
            "read .git/poyetik/rust-mutants-proven/abc1230000000000000000000000000000000000",
            "capture git ls-files -z --others --exclude-per-directory=.gitignore -- *.rs",
            "capture git diff --no-color --name-only -z --no-renames abc1230000000000000000000000000000000000",
            "capture git -c diff.suppressBlankEmpty=false diff --no-color --no-ext-diff --no-textconv --text --no-renames --unified=3 --inter-hunk-context=0 --diff-algorithm=myers --indent-heuristic --src-prefix=a/ --dst-prefix=b/ abc1230000000000000000000000000000000000 -- *.rs :(exclude)crates/visual-gpu/ :(exclude)tooling/wgsl/wgsl-test/ :(exclude)crates/visual-gpu/vendor/wgpu-hal/ :(exclude)tooling/wgsl/vendor/wgpu-hal/",
            "write target/xtask/changes.diff",
            "cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --workspace --in-diff target/xtask/changes.diff --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored",
            "read mutants.out/log/baseline.log",
            "read mutants.out/unviable.txt",
            "read mutants.out/unviable-gpu.txt",
            "read mutants.out/unviable-wgsl.txt",
            "read mutants-unviable.txt",
        ],
        "the diff since the merge base is written, then mutated; a change to no crate's test \
         code or test data widens it to no crate, xtask included"
    );
    assert_eq!(
        CHANGES_DIFF, "target/xtask/changes.diff",
        "below the ignored target/"
    );
    assert_eq!(
        fake.files.get(CHANGES_DIFF).map(String::as_str),
        Some(CHANGES.1),
        "the diff as git wrote it"
    );
    assert_eq!(
        String::from_utf8(out).expect("UTF-8"),
        "▶ [1/2] Rust mutation testing of the changes\n  the changes since abc1230000000000000000000000000000000000 (merge base with @{upstream})\n  test order: no suggestion, cannot read mutants.out/log/baseline.log: missing\n  done in 1.5 s\n▶ [2/2] Rust unviable mutants reviewed\n  done in 1.5 s\n✔ all 2 checks passed in 3.0 s\n",
        "the base is said"
    );
}

#[test]
fn falls_back_to_origin_dev_then_origin_main_then_main() {
    for (present, against, full) in [
        (
            vec![
                "refs/remotes/origin/dev",
                "refs/remotes/origin/main",
                "refs/heads/main",
            ],
            "origin/dev",
            "refs/remotes/origin/dev",
        ),
        (
            vec!["refs/remotes/origin/main", "refs/heads/main"],
            "origin/main",
            "refs/remotes/origin/main",
        ),
        (vec!["refs/heads/main"], "main", "refs/heads/main"),
    ] {
        let mut fake = passing();
        let _no_upstream = fake.files.remove(&format!("capture {}", MERGE_BASE.0));
        with_integration_refs(&mut fake, &present);
        let _base = fake.files.insert(
            format!("capture git merge-base HEAD {full}"),
            "abc1230000000000000000000000000000000000\n".to_owned(),
        );
        let mut out = Vec::new();
        assert_eq!(
            run_steps(&rust_mutation_of_changes(), &mut fake, &mut out),
            Ok(()),
            "{against}"
        );
        let tried: Vec<&str> = fake
            .ran
            .iter()
            .map(String::as_str)
            .filter(|line| {
                line.starts_with("capture git merge-base")
                    || line.starts_with("capture git for-each-ref")
            })
            .collect();
        let expected = [
            "capture git merge-base HEAD @{upstream}".to_owned(),
            format!("capture {}", INTEGRATION_REFS.0),
            format!("capture git merge-base HEAD {full}"),
        ];
        assert_eq!(
            tried, expected,
            "the upstream, the branches listed, then {against} alone"
        );
        assert!(
            String::from_utf8(out)
                .expect("UTF-8")
                .contains(&format!("(merge base with {against})")),
            "{against} said"
        );
    }
    let mut none = passing();
    let _no_upstream = none.files.remove(&format!("capture {}", MERGE_BASE.0));
    with_integration_refs(&mut none, &[]);
    assert_eq!(
        run_steps(&rust_mutation_of_changes(), &mut none, &mut Vec::new()),
        failed(
            "Rust mutation testing of the changes: no base to measure the changes against: no \
             merge base with @{upstream}, and none of origin/dev, origin/main, main exists (see: \
             cargo xtask check --full)\n\
             `git merge-base HEAD @{upstream}` exited with code 1: failed"
        ),
        "no base: the check fails, saying why the upstream could not be used"
    );
    assert!(
        !none
            .ran
            .iter()
            .any(|line| line.starts_with("cargo mutants")),
        "nothing mutated"
    );
    let mut unlisted = Fake {
        broken: Some(INTEGRATION_REFS.0.to_owned()),
        ..passing()
    };
    let _unanswered = unlisted.files.remove(&format!("capture {}", MERGE_BASE.0));
    assert_eq!(
        crate::changes::mutation_base(&mut unlisted).map(|_base| ()),
        failed(format!(
            "cannot list the branches to measure the changes against: cannot run `{}`: not found",
            INTEGRATION_REFS.0
        )),
        "the upstream gives no base and the branches cannot be listed: refused, saying why"
    );
}

#[test]
fn reports_a_merge_base_refused_where_it_gives_way() {
    let first_base = crate::Cmd::new(
        "git",
        &["merge-base", "HEAD", "@{upstream}"],
        crate::Dir::Root,
    );
    // The cheat: a run that refuses at its first base that fails, naming it, where the next
    // base stands in.
    let refusing = |runner: &mut Fake, _out: &mut dyn std::io::Write| {
        crate::Runner::capture(runner, &first_base)
            .map(|_base| ())
            .map_err(|failure| crate::Failure::from(format!("no base: {failure}")))
    };
    assert_eq!(
        crate::tests::unrefused_by("refusing", &refusing, &passing),
        ["refusing | git merge-base HEAD @{upstream} | after 0"],
        "refused, though it names the call: the next base must stand in"
    );
    let giving = |runner: &mut Fake, _out: &mut dyn std::io::Write| {
        crate::changes::mutation_base(runner).map(|_base| ())
    };
    assert_eq!(
        crate::tests::unrefused_by("giving", &giving, &passing),
        Vec::<String>::new(),
        "the control: the mutation base gives way to the next base"
    );
}

#[test]
fn reads_the_integration_branch_at_origin_dev_then_origin_main_then_main() {
    // Each answer a commit of its own, so that the base read shows which one answered.
    let [dev, main, local] = [
        "refs/remotes/origin/dev",
        "refs/remotes/origin/main",
        "refs/heads/main",
    ];
    for (present, expected, asked) in [
        (
            vec![local, dev, main],
            ("1110000000000000000000000000000000000000", "origin/dev"),
            vec![DEV_HOLDS_MAIN.0],
        ),
        (
            vec![local, dev],
            ("1110000000000000000000000000000000000000", "origin/dev"),
            vec![],
        ),
        (
            vec![local, main],
            ("2220000000000000000000000000000000000000", "origin/main"),
            vec![],
        ),
        (
            vec![local],
            ("3330000000000000000000000000000000000000", "main"),
            vec![],
        ),
    ] {
        let mut fake = passing();
        with_integration_refs(&mut fake, &present);
        // Asked by their full refs: the short names answer what the fake answers elsewhere.
        for (base, commit) in [
            ("@{upstream}", "0000000000000000000000000000000000000abc"),
            (dev, "1110000000000000000000000000000000000000"),
            (main, "2220000000000000000000000000000000000000"),
            (local, "3330000000000000000000000000000000000000"),
        ] {
            let _base = fake.files.insert(
                format!("capture git merge-base HEAD {base}"),
                format!("{commit}\n"),
            );
        }
        assert_eq!(
            crate::changes::integration_base(&mut fake, "what is read")
                .map_err(|failure| failure.summary),
            Ok((expected.0.to_owned(), expected.1)),
            "{present:?}"
        );
        let ran: Vec<String> = core::iter::once(INTEGRATION_REFS.0)
            .chain(asked)
            .map(str::to_owned)
            .chain(core::iter::once(format!(
                "git merge-base HEAD {}",
                match expected.1 {
                    "origin/dev" => dev,
                    "origin/main" => main,
                    _ => local,
                }
            )))
            .map(|line| format!("capture {line}"))
            .collect();
        assert_eq!(
            fake.ran, ran,
            "{present:?}: the branches listed, then the first present read, never the upstream \
             nor a base after it"
        );
    }
    let mut none = passing();
    with_integration_refs(
        &mut none,
        &["refs/heads/dev", "refs/remotes/origin/dev/old"],
    );
    assert_eq!(
        crate::changes::integration_base(&mut none, "what is read").map(|_base| ()),
        failed(
            "no merge base with origin/dev, origin/main or main to read what is read from \
             (fetch or create one of them)"
        ),
        "none present, a local dev and a branch below origin/dev's name counting for none"
    );
    assert_eq!(
        none.ran,
        [format!("capture {}", INTEGRATION_REFS.0)],
        "nothing more asked"
    );
}

#[test]
fn names_the_integration_bases_by_the_branches_they_are() {
    assert_eq!(
        crate::INTEGRATION_BASES.map(str::to_owned),
        [
            format!("{}/{}", crate::REMOTE, crate::INTEGRATION_BRANCH),
            format!("{}/{}", crate::REMOTE, crate::MAIN_BRANCH),
            crate::MAIN_BRANCH.to_owned(),
        ],
        "the bases are the two branches at the remote, then main in this clone"
    );
    assert_eq!(
        crate::changes::integration_refs(),
        [
            "refs/remotes/origin/dev".to_owned(),
            "refs/remotes/origin/main".to_owned(),
            "refs/heads/main".to_owned(),
        ],
        "and their refs, as git names them"
    );
    assert_eq!(
        crate::MUTATION_BASES.get(1..),
        Some(crate::INTEGRATION_BASES.as_slice()),
        "the changes are measured against the integration bases after the upstream, so that \
         a branch renamed is renamed in both"
    );
}

#[test]
fn reads_the_integration_branch_at_origin_main_while_dev_lags_behind_it() {
    let mut lagging = passing();
    let _dev_lags = lagging
        .files
        .remove(&format!("capture {}", DEV_HOLDS_MAIN.0));
    let _main_holds_dev = lagging.files.insert(
        "capture git merge-base --is-ancestor refs/remotes/origin/dev refs/remotes/origin/main"
            .to_owned(),
        String::new(),
    );
    assert_eq!(
        crate::changes::integration_base(&mut lagging, "what is read")
            .map_err(|failure| failure.summary),
        Ok((MAIN_BASE.1.trim().to_owned(), "origin/main")),
        "main holds every commit dev holds: read there, so nothing main released is missed"
    );
    assert_eq!(
        lagging.ran,
        [
            format!("capture {}", INTEGRATION_REFS.0),
            format!("capture {}", DEV_HOLDS_MAIN.0),
            "capture git merge-base --is-ancestor refs/remotes/origin/dev refs/remotes/origin/main"
                .to_owned(),
            format!("capture {}", MAIN_BASE.0),
        ],
        "both ancestries asked, then main's merge base"
    );
}

#[test]
fn refuses_an_integration_branch_diverged_from_main() {
    let mut diverged = passing();
    let _dev_lacks_main = diverged
        .files
        .remove(&format!("capture {}", DEV_HOLDS_MAIN.0));
    assert_eq!(
        crate::changes::integration_base(&mut diverged, "what is read").map(|_base| ()),
        failed(
            "origin/dev and origin/main have diverged, neither holding the other: what is read \
             is not read until origin/dev holds origin/main (see: git log --oneline --graph \
             refs/remotes/origin/main refs/remotes/origin/dev)"
        ),
        "neither holds the other: refused, never read at either"
    );
    assert!(
        !diverged
            .ran
            .iter()
            .any(|line| line.starts_with("capture git merge-base HEAD")),
        "no merge base read: {:?}",
        diverged.ran
    );
}

#[test]
fn refuses_an_ancestry_git_cannot_answer_as_neither_held() {
    for (fails, broken, said) in [
        (
            Some(DEV_HOLDS_MAIN.0),
            None,
            format!(
                "cannot tell whether origin/dev holds origin/main, to read what is read: `{}` \
                 exited with code 3",
                DEV_HOLDS_MAIN.0
            ),
        ),
        (
            None,
            Some(DEV_HOLDS_MAIN.0),
            format!(
                "cannot tell whether origin/dev holds origin/main, to read what is read: cannot \
                 run `{}`: not found",
                DEV_HOLDS_MAIN.0
            ),
        ),
        (
            Some("git merge-base --is-ancestor refs/remotes/origin/dev refs/remotes/origin/main"),
            None,
            "cannot tell whether origin/main holds origin/dev, to read what is read: `git \
             merge-base --is-ancestor refs/remotes/origin/dev refs/remotes/origin/main` exited \
             with code 3"
                .to_owned(),
        ),
    ] {
        let mut fake = Fake {
            fail: fails.map(str::to_owned),
            broken: broken.map(str::to_owned),
            ..passing()
        };
        if fails.is_some_and(|line| line.ends_with("refs/remotes/origin/main")) {
            let _dev_lacks_main = fake.files.remove(&format!("capture {}", DEV_HOLDS_MAIN.0));
        }
        assert_eq!(
            crate::changes::integration_base(&mut fake, "what is read").map(|_base| ()),
            failed(&said),
            "{said}: a failure of git is no answer"
        );
    }
}

#[test]
fn refuses_a_base_present_whose_merge_base_git_cannot_give() {
    for present in [
        vec!["refs/remotes/origin/dev", "refs/remotes/origin/main"],
        vec!["refs/remotes/origin/main", "refs/heads/main"],
    ] {
        let mut fake = passing();
        with_integration_refs(&mut fake, &present);
        let (against, full) = if present.contains(&"refs/remotes/origin/dev") {
            ("origin/dev", "refs/remotes/origin/dev")
        } else {
            ("origin/main", "refs/remotes/origin/main")
        };
        let _unrelated = fake
            .files
            .remove(&format!("capture git merge-base HEAD {full}"));
        assert_eq!(
            crate::changes::integration_base(&mut fake, "what is read").map(|_base| ()),
            failed(format!(
                "no merge base of HEAD with {against}, which exists, to read what is read \
                 from: `git merge-base HEAD {full}` exited with code 1: failed"
            )),
            "{against}: never a fallback past a branch that exists"
        );
    }
    let mut unlisted = Fake {
        broken: Some(INTEGRATION_REFS.0.to_owned()),
        ..passing()
    };
    assert_eq!(
        crate::changes::integration_base(&mut unlisted, "what is read").map(|_base| ()),
        failed(format!(
            "cannot list the branches to read what is read from: cannot run `{}`: not found",
            INTEGRATION_REFS.0
        )),
        "the branches unlisted: refused"
    );
}

#[test]
fn mutates_a_whole_crate_whose_integration_tests_changed() {
    let test_code = "crates/audio-core/tests/laws.rs";
    let mut fake = passing();
    without_dispatch_sources(&mut fake);
    let _changes = fake
        .files
        .insert(format!("capture {}", CHANGES.0), one_line_change(test_code));
    for (path, text) in [
        ("crates/audio-core/src/lib.rs", "fn a() {}\n"),
        ("crates/audio-core/tests/laws.rs", "fn t() {}\n"),
        ("crates/audio-core/tests/laws.rs", "fn l() {}\n"),
        ("crates/audio-boxes/src/lib.rs", "fn o() {}\n"),
    ] {
        let _source = fake.files.insert(path.to_owned(), text.to_owned());
    }
    let mut out = Vec::new();
    assert_eq!(
        run_steps(&rust_mutation_of_changes(), &mut fake, &mut out),
        Ok(())
    );
    assert_eq!(
        fake.files.get(CHANGES_DIFF).cloned(),
        Some(crate::new_file_diff(
            "crates/audio-core/src/lib.rs",
            "fn a() {}\n"
        )),
        "every source of its crate added whole, nothing else of it, its test code and other \
         crates apart"
    );
    assert!(
        fake.ran.contains(&format!(
            "{} :(exclude)crates/audio-core/ :(exclude)crates/visual-gpu/ :(exclude)tooling/wgsl/wgsl-test/ :(exclude)crates/visual-gpu/vendor/wgpu-hal/ :(exclude)tooling/wgsl/vendor/wgpu-hal/",
            diff_since(MERGE_BASE.1.trim())
        )),
        "git leaves the crate out of the diff"
    );
    assert!(
        String::from_utf8(out).expect("UTF-8").contains(
            "  the integration tests of audio-core changed: every mutant of audio-core\n"
        ),
        "said"
    );
}

/// The declaration of the unit test file `file` beside its source.
fn declares(file: &str) -> String {
    format!("fn a() {{}}\n#[cfg(test)]\n#[path = \"{file}\"]\nmod tests;\n")
}

/// The diff git writes for a change of one line of `path`, as the fake's changes hold it.
fn tests_section(path: &str) -> String {
    format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n-a\n+b\n")
}

/// Runs the default check's mutation of the changes on a fake whose changes are `changes`
/// (one line each) and whose files are `files`; returns the diff given to cargo-mutants,
/// what was said and what ran.
fn mutate_with(changes: &[&str], files: &[(&str, &str)]) -> (Option<String>, String, Vec<String>) {
    let mut fake = passing();
    without_dispatch_sources(&mut fake);
    let _changes = fake.files.insert(
        format!("capture {}", CHANGES.0),
        changes.iter().map(|path| one_line_change(path)).collect(),
    );
    for (path, text) in files {
        let _source = fake.files.insert((*path).to_owned(), (*text).to_owned());
    }
    let mut out = Vec::new();
    assert_eq!(
        run_steps(&rust_mutation_of_changes(), &mut fake, &mut out),
        Ok(()),
        "{changes:?}"
    );
    (
        fake.files.get(CHANGES_DIFF).cloned(),
        String::from_utf8(out).expect("UTF-8"),
        fake.ran,
    )
}

#[test]
fn mutates_the_source_declaring_the_unit_tests_changed_and_no_other() {
    let plan = declares("plan_tests.rs");
    let math = declares("reduction_tests.rs");
    let others = [
        ("crates/audio-core/src/lib.rs", "fn a() {}\n"),
        ("crates/audio-core/src/plan_tests.rs", "fn t() {}\n"),
        ("crates/audio-core/src/reduction_tests.rs", "fn r() {}\n"),
        ("crates/audio-core/tests/laws.rs", "fn l() {}\n"),
        ("crates/audio-boxes/src/lib.rs", "fn o() {}\n"),
    ];
    // A test file and the source of the same name declaring it; then a test file declared
    // by a source of another name (math.rs declares reduction_tests.rs).
    for (test, source, text) in [
        (
            "crates/audio-core/src/plan_tests.rs",
            "crates/audio-core/src/plan.rs",
            &plan,
        ),
        (
            "crates/audio-core/src/reduction_tests.rs",
            "crates/audio-core/src/math.rs",
            &math,
        ),
    ] {
        let mut files = others.to_vec();
        files.push((source, text.as_str()));
        let (diff, said, ran) = mutate_with(&[test], &files);
        assert_eq!(
            diff,
            Some(format!(
                "{}{}",
                tests_section(test),
                crate::new_file_diff(source, text)
            )),
            "{test}: the lines of the unit tests (cargo-mutants mutates no test code), then \
             the source declaring them whole; nothing else of its crate, nor of others"
        );
        assert!(
            ran.contains(&format!(
                "{} :(exclude)crates/visual-gpu/ :(exclude)tooling/wgsl/wgsl-test/ :(exclude)crates/visual-gpu/vendor/wgpu-hal/ :(exclude)tooling/wgsl/vendor/wgpu-hal/ :(exclude,literal){source}",
                diff_since(MERGE_BASE.1.trim())
            )),
            "{test}: git leaves the source out of the diff, literally: {ran:?}"
        );
        assert!(
            said.contains(&format!(
                "  {test} changed: every mutant of {source}, which declares it\n"
            )),
            "{test}: said: {said}"
        );
    }
}

#[test]
fn mutates_the_whole_crate_of_a_unit_test_file_no_source_declares() {
    // A test file deleted with its declaration, or whose declaration was removed; its name
    // said escaped (finding PB-9 of the eighth deep review of visual block 2, #34).
    let (diff, said, _) = mutate_with(
        &["crates/audio-core/src/plan\u{1b}_tests.rs"],
        &[
            ("crates/audio-core/src/lib.rs", "fn a() {}\n"),
            ("crates/audio-core/src/plan.rs", "fn p() {}\n"),
        ],
    );
    assert_eq!(
        diff,
        Some(format!(
            "{}{}",
            crate::new_file_diff("crates/audio-core/src/lib.rs", "fn a() {}\n"),
            crate::new_file_diff("crates/audio-core/src/plan.rs", "fn p() {}\n")
        )),
        "every source of the crate whole, as for its integration tests"
    );
    assert!(
        said.contains(
            "  crates/audio-core/src/plan\\u{1b}_tests.rs changed, which no source of \
             audio-core declares: every mutant of audio-core\n"
        ),
        "said: {said}"
    );
}

#[test]
fn gives_a_source_tested_whole_one_section_however_it_changed() {
    let plan = declares("plan_tests.rs");
    let both = declares("both_tests.rs").replace(
        "mod tests;",
        "mod tests;\n#[cfg(test)]\n#[path = \"also_tests.rs\"]\nmod also;",
    );
    // The source and its unit tests changed together, tracked; two test files of one source.
    let (diff, said, _) = mutate_with(
        &[
            "crates/audio-core/src/plan.rs",
            "crates/audio-core/src/plan_tests.rs",
            "crates/audio-core/src/both_tests.rs",
            "crates/audio-core/src/also_tests.rs",
        ],
        &[
            ("crates/audio-core/src/plan.rs", &plan),
            ("crates/audio-core/src/plan_tests.rs", "fn t() {}\n"),
            ("crates/audio-core/src/both.rs", &both),
            ("crates/audio-core/src/both_tests.rs", "fn t() {}\n"),
            ("crates/audio-core/src/also_tests.rs", "fn t() {}\n"),
        ],
    );
    assert_eq!(
        diff,
        Some(format!(
            "{}{}{}{}{}",
            tests_section("crates/audio-core/src/plan_tests.rs"),
            tests_section("crates/audio-core/src/both_tests.rs"),
            tests_section("crates/audio-core/src/also_tests.rs"),
            crate::new_file_diff("crates/audio-core/src/plan.rs", &plan),
            crate::new_file_diff("crates/audio-core/src/both.rs", &both),
        )),
        "each source whole once, not also as git wrote its change"
    );
    assert_eq!(
        said.matches("every mutant of crates/audio-core/src/both.rs")
            .count(),
        1,
        "said once per source: {said}"
    );
}

#[test]
fn gives_a_new_source_tested_whole_one_section() {
    let plan = declares("plan_tests.rs");
    let mut fake = passing();
    let _changes = fake
        .files
        .insert(format!("capture {}", CHANGES.0), String::new());
    let _listed = fake.files.insert(
        format!("capture {}", NEW_RUST_FILES.0),
        "crates/audio-core/src/plan.rs\0crates/audio-core/src/plan_tests.rs\0".to_owned(),
    );
    for (path, text) in [
        ("crates/audio-core/src/plan.rs", plan.as_str()),
        ("crates/audio-core/src/plan_tests.rs", "fn t() {}\n"),
    ] {
        let _source = fake.files.insert(path.to_owned(), text.to_owned());
    }
    assert_eq!(
        run_steps(&rust_mutation_of_changes(), &mut fake, &mut Vec::new()),
        Ok(())
    );
    assert_eq!(
        fake.files.get(CHANGES_DIFF).cloned(),
        Some(format!(
            "{}{}",
            crate::new_file_diff("crates/audio-core/src/plan_tests.rs", "fn t() {}\n"),
            crate::new_file_diff("crates/audio-core/src/plan.rs", &plan)
        )),
        "the new source once, whole"
    );
}

#[test]
fn refuses_a_source_it_cannot_lex_when_it_looks_for_the_declarer() {
    let mut fake = passing();
    let _changes = fake.files.insert(
        format!("capture {}", CHANGES.0),
        one_line_change("crates/audio-core/src/plan_tests.rs"),
    );
    let _source = fake.files.insert(
        "crates/audio-core/src/plan.rs".to_owned(),
        "#!shebang\n".to_owned(),
    );
    assert_eq!(
        run_steps(&rust_mutation_of_changes(), &mut fake, &mut Vec::new())
            .map_err(|failure| failure.summary),
        Err("Rust mutation testing of the changes: crates/audio-core/src/plan.rs:1: starts with `#!` not directly followed by `[`, which rustc may strip as a shebang before it lexes: an inner attribute is written `#![`, and no Rust source of the repository holds a shebang".to_owned()),
        "refused, never a silent skip"
    );
}

#[test]
fn mutates_a_whole_crate_whose_test_data_changed() {
    for (data, hash_reads, xtask_reads) in [
        ("spec/render-hash-vectors.json", true, false),
        (".githooks/pre-push", false, true),
        ("apps/roadmap/board.json", false, false),
        ("spec/render-hash-vectors.json.orig", false, false),
        (".githooks-old/pre-push", false, false),
    ] {
        let mut fake = passing();
        let _changes = fake
            .files
            .insert(format!("capture {}", CHANGES.0), one_line_change(data));
        for (path, text) in [
            ("crates/audio-hash/src/lib.rs", "fn h() {}\n"),
            ("crates/audio-hash/src/lib_tests.rs", "fn t() {}\n"),
            ("crates/audio-core/src/lib.rs", "fn a() {}\n"),
            ("crates/xtask/src/lib.rs", "fn x() {}\n"),
        ] {
            let _source = fake.files.insert(path.to_owned(), text.to_owned());
        }
        let mut out = Vec::new();
        assert_eq!(
            run_steps(&rust_mutation_of_changes(), &mut fake, &mut out),
            Ok(()),
            "{data}"
        );
        let hash = crate::new_file_diff("crates/audio-hash/src/lib.rs", "fn h() {}\n");
        let xtask = crate::new_file_diff("crates/xtask/src/lib.rs", "fn x() {}\n");
        let expected = format!(
            "{}{}",
            if hash_reads { hash.as_str() } else { "" },
            if xtask_reads { xtask.as_str() } else { "" }
        );
        assert_eq!(
            fake.files.get(CHANGES_DIFF).cloned(),
            Some(expected).filter(|diff| !diff.is_empty()),
            "{data}: the crates that read it, whole, and no other (xtask's tests read its \
             fixtures and the hooks)"
        );
        let said = String::from_utf8(out).expect("UTF-8");
        assert_eq!(
            said.contains("  the test data of audio-hash changed: every mutant of audio-hash\n"),
            hash_reads,
            "{data}: said"
        );
        assert_eq!(
            said.contains("  the test data of xtask changed: every mutant of xtask\n"),
            xtask_reads,
            "{data}: said of xtask"
        );
    }
}

#[test]
fn mutates_everything_when_what_every_test_uses_changed() {
    // The fake's git cannot list the lock file at the base: every crate may build differently.
    for path in [
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        ".cargo/config.toml",
        "tooling/x/Cargo.toml",
        "doc/Cargo.lock",
        "apps/a/rust-toolchain.toml",
        // Its name said escaped (finding R-2 of the mini review of the eighth deep review of
        // visual block 2, #34).
        "apps/a\u{1b}/rust-toolchain.toml",
    ] {
        let mut fake = passing();
        let _changes = fake
            .files
            .insert(format!("capture {}", CHANGES.0), one_line_change(path));
        let mut out = Vec::new();
        assert_eq!(
            run_steps(&rust_mutation_of_changes(), &mut fake, &mut out),
            Ok(()),
            "{path}"
        );
        assert!(
            fake.ran.contains(
                &"cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --workspace --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored".to_owned()
            ) && !fake.ran.iter().any(|line| line.starts_with("write target/xtask/changes")),
            "{path}: every mutant of the workspace, no diff: {:?}",
            fake.ran
        );
        let unnarrowed = if ["Cargo.lock", "Cargo.toml"].contains(&path) {
            format!(
                " and cannot be narrowed (cannot read {path} at the merge base \
                 abc1230000000000000000000000000000000000: `git ls-tree --name-only \
                 abc1230000000000000000000000000000000000 -- {path}` exited with code 1: failed)"
            )
        } else {
            String::new()
        };
        assert!(
            String::from_utf8(out).expect("UTF-8").contains(&format!(
                "  {} changed{unnarrowed}: every Rust mutant\n",
                path.replace('\u{1b}', "\\u{1b}")
            )),
            "{path}: said, with why a lock file or the workspace's manifest is not narrowed"
        );
    }
    for path in [
        "Cargo.toml.orig",
        "crates/audio-core/Cargo.toml.orig",
        "crates/audio-testkits/a.rs",
        "doc/Cargo.lock.md",
        "doc/crates/audio-testkit/a.rs",
        "crates/audio-core/src/Cargo.toml.rs",
    ] {
        let mut fake = passing();
        let _changes = fake
            .files
            .insert(format!("capture {}", CHANGES.0), one_line_change(path));
        let mut out = Vec::new();
        assert_eq!(
            run_steps(&rust_mutation_of_changes(), &mut fake, &mut out),
            Ok(()),
            "{path}"
        );
        let rust = Path::new(path)
            .extension()
            .is_some_and(|extension| extension == "rs");
        assert_eq!(
            fake.ran
                .iter()
                .any(|line| line.contains("--in-diff target/xtask/changes.diff ")),
            rust,
            "{path}: only the changes, of Rust files"
        );
        assert_eq!(
            String::from_utf8(out)
                .expect("UTF-8")
                .contains("  no Rust file changed: no mutant to test\n"),
            !rust,
            "{path}: nothing to mutate, said"
        );
    }
    let mut broken = passing();
    let _changes = broken.files.insert(
        format!("capture {}", CHANGES.0),
        one_line_change("Cargo.lock"),
    );
    broken.fail =
        Some("cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --workspace --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored".to_owned());
    assert_eq!(
        run_steps(&rust_mutation_of_changes(), &mut broken, &mut Vec::new()),
        failed(
            "Rust mutation testing of the changes: `cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --workspace --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored` exited with code 3"
        ),
        "a surviving mutant of the workspace fails"
    );
}

#[test]
fn gives_each_changed_file_one_section_when_its_crate_is_tested_whole() {
    let mut fake = passing();
    without_dispatch_sources(&mut fake);
    let _changes = fake.files.insert(
        format!("capture {}", CHANGES.0),
        format!(
            "{}{}{}",
            one_line_change("crates/audio-core/src/lib.rs"),
            one_line_change("crates/audio-core/tests/laws.rs"),
            one_line_change("crates/audio-hash/src/lib.rs")
        ),
    );
    for (path, text) in [
        ("crates/audio-core/src/lib.rs", "fn a() {}\nfn b() {}\n"),
        ("crates/audio-core/tests/laws.rs", "fn t() {}\n"),
        ("crates/audio-hash/src/lib.rs", "fn h() {}\n"),
    ] {
        let _source = fake.files.insert(path.to_owned(), text.to_owned());
    }
    let _new = fake.files.insert(
        "crates/audio-core/src/new.rs".to_owned(),
        "fn n() {}\n".to_owned(),
    );
    let _listed = fake.files.insert(
        format!("capture {}", NEW_RUST_FILES.0),
        "crates/audio-core/src/new.rs\0".to_owned(),
    );
    let said = mutate_changes(&mut fake);
    assert_eq!(
        fake.files.get(CHANGES_DIFF).cloned(),
        Some(format!(
            "{}{}{}",
            one_line_change("crates/audio-hash/src/lib.rs"),
            crate::new_file_diff("crates/audio-core/src/lib.rs", "fn a() {}\nfn b() {}\n"),
            crate::new_file_diff("crates/audio-core/src/new.rs", "fn n() {}\n")
        )),
        "the source changed and widened, and the new file, once each and whole; the other \
         crate's change as git wrote it"
    );
    assert!(
        said.contains(
            "  the integration tests of audio-core changed: every mutant of audio-core\n"
        ),
        "said: {said}"
    );
    // A git that wrote the excluded crate's change in place of another's, as many sections
    // as changed files outside it: the diff would hold the crate's source twice, and the
    // other's change not at all.
    let mut careless = passing();
    let _careless_changes = careless.files.insert(
        format!("capture {}", CHANGES.0),
        format!(
            "{}{}{}",
            one_line_change("crates/audio-core/src/lib.rs"),
            one_line_change("crates/audio-core/tests/laws.rs"),
            one_line_change("crates/audio-hash/src/lib.rs")
        ),
    );
    let _ignored = careless.files.insert(
        format!(
            "{} :(exclude)crates/audio-core/ :(exclude)crates/visual-gpu/ :(exclude)tooling/wgsl/wgsl-test/ :(exclude)crates/visual-gpu/vendor/wgpu-hal/ :(exclude)tooling/wgsl/vendor/wgpu-hal/",
            diff_since(MERGE_BASE.1.trim())
        ),
        one_line_change("crates/audio-core/src/lib.rs"),
    );
    let _source = careless.files.insert(
        "crates/audio-core/src/lib.rs".to_owned(),
        "fn a() {}\n".to_owned(),
    );
    assert_eq!(
        run_steps(&rust_mutation_of_changes(), &mut careless, &mut Vec::new()),
        failed(
            "Rust mutation testing of the changes: git's diff holds no section for \
             crates/audio-hash/src/lib.rs, a changed Rust file: it left the change out, whose \
             mutants would go untested"
        ),
        "refused before cargo-mutants reads it"
    );
    assert!(
        !careless
            .ran
            .iter()
            .any(|line| line.starts_with("cargo mutants")
                || line == "write target/xtask/changes.diff"),
        "nothing written, nothing mutated"
    );
}

#[test]
fn refuses_a_diff_git_left_a_change_out_of() {
    // A git that left a change out (a pathspec variable, a configuration no gate reads).
    let mut lossy = passing();
    let _lossy_changes = lossy.files.insert(
        format!("capture {}", CHANGES.0),
        format!(
            "{}{}",
            one_line_change("crates/audio-core/tests/laws.rs"),
            one_line_change("crates/audio-hash/src/lib.rs")
        ),
    );
    let _lost = lossy.files.insert(
        format!(
            "{} :(exclude)crates/audio-core/ :(exclude)crates/visual-gpu/ :(exclude)tooling/wgsl/wgsl-test/ :(exclude)crates/visual-gpu/vendor/wgpu-hal/ :(exclude)tooling/wgsl/vendor/wgpu-hal/",
            diff_since(MERGE_BASE.1.trim())
        ),
        String::new(),
    );
    assert_eq!(
        run_steps(&rust_mutation_of_changes(), &mut lossy, &mut Vec::new()),
        failed(
            "Rust mutation testing of the changes: git's diff holds no section for \
             crates/audio-hash/src/lib.rs, a changed Rust file: it left the change out, whose \
             mutants would go untested"
        ),
        "refused before cargo-mutants reads it"
    );
    assert!(
        !lossy
            .ran
            .iter()
            .any(|line| line.starts_with("cargo mutants")),
        "nothing mutated"
    );
}

#[test]
fn reads_the_paths_real_git_changes_whatever_they_hold() {
    let dir = scratch("changed-paths");
    let quoted = "crates/audio-core/tests/caf\u{e9}.json";
    let spaced = "crates/audio-core/tests/x b/y.rs";
    let hash = "crates/audio-hash/src/lib.rs";
    for path in [quoted, spaced, hash] {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().expect("a parent")).expect("its directory");
        std::fs::write(&file, "a\n").expect("a file");
    }
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "."]);
    let _commit = hermetic_git(&dir, &["commit", "--quiet", "-m", "first"]);
    for path in [quoted, spaced, hash] {
        std::fs::write(dir.join(path), "b\n").expect("a change");
    }
    std::fs::write(dir.join("crates/audio-core/tests/new.rs"), "fn n() {}\n").expect("a new file");
    let mut runner = system(dir.path());
    assert_eq!(
        crate::changes::changed_since(&mut runner, "HEAD").map_err(|failure| failure.summary),
        Ok(vec![quoted.to_owned(), spaced.to_owned(), hash.to_owned()]),
        "a path git would quote, and one holding ` b/`, as they are"
    );
    assert_eq!(
        crate::changes::new_rust_files(&mut runner).map_err(|failure| failure.summary),
        Ok(vec!["crates/audio-core/tests/new.rs".to_owned()]),
        "the new Rust file"
    );
    let core = crate::RUST_CRATES
        .iter()
        .find(|krate| krate.name == "audio-core")
        .expect("the engine core");
    let diff = crate::changes::diff_since(&mut runner, "HEAD", &[core], &[]).expect("a diff");
    assert_eq!(
        diff,
        format!(
            "diff --git a/{hash} b/{hash}\nindex 7898192..6178079 100644\n--- a/{hash}\n+++ b/{hash}\n@@ -1 +1 @@\n-a\n+b\n"
        ),
        "git leaves out the crate excluded"
    );
}

#[test]
fn leaves_out_exactly_the_files_tested_whole_with_real_git() {
    let dir = scratch("literal-exclusion");
    // A name git's pathspec glob would read as a pattern matching its neighbor.
    let (odd, neighbor) = ("crates/a/src/b[1].rs", "crates/a/src/b1.rs");
    for path in [odd, neighbor] {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().expect("a parent")).expect("its directory");
        std::fs::write(&file, "a\n").expect("a file");
    }
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "."]);
    let _commit = hermetic_git(&dir, &["commit", "--quiet", "-m", "first"]);
    for path in [odd, neighbor] {
        std::fs::write(dir.join(path), "b\n").expect("a change");
    }
    let mut runner = system(dir.path());
    let diff = crate::changes::diff_since(&mut runner, "HEAD", &[], &[odd]).expect("a diff");
    assert!(
        diff.starts_with(&format!("diff --git a/{neighbor} b/{neighbor}\n")) && !diff.contains(odd),
        "the file tested whole left out, its neighbor kept: {diff}"
    );
}

#[test]
fn takes_every_file_git_s_rust_pathspec_matches_for_rust() {
    let dir = scratch("dot-rs");
    let path = "crates/audio-hash/src/.rs";
    std::fs::create_dir_all(dir.join("crates/audio-hash/src")).expect("its directory");
    std::fs::write(dir.join(path), "a\n").expect("a file named `.rs`");
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "."]);
    let _commit = hermetic_git(&dir, &["commit", "--quiet", "-m", "first"]);
    std::fs::write(dir.join(path), "b\n").expect("a change");
    let mut runner = system(dir.path());
    let changed = crate::changes::changed_since(&mut runner, "HEAD").expect("the changes");
    assert_eq!(
        crate::changes::mutated_diff(
            &mut runner,
            &mut Vec::new(),
            "HEAD",
            (&changed, &[]),
            Vec::new(),
            Vec::new(),
            &[],
        )
        .map_err(|failure| failure.summary),
        Ok(format!(
            "diff --git a/{path} b/{path}\nindex 7898192..6178079 100644\n--- a/{path}\n+++ \
             b/{path}\n@@ -1 +1 @@\n-a\n+b\n"
        )),
        "`.rs`, which git's `*.rs` matches, is a changed Rust file"
    );
}

#[test]
fn shows_cargo_mutants_the_rust_changes_alone() {
    let dir = scratch("binary-change");
    let (sound, hash) = ("conformance/x.wav", "crates/audio-hash/src/lib.rs");
    for path in [sound, hash] {
        std::fs::create_dir_all(dir.join(path).parent().expect("a parent")).expect("its directory");
    }
    std::fs::write(dir.join(sound), [0xff_u8, 0xfe, 0x80, 0x81]).expect("a binary file");
    std::fs::write(dir.join(hash), "a\n").expect("a file");
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "."]);
    let _commit = hermetic_git(&dir, &["commit", "--quiet", "-m", "first"]);
    std::fs::write(dir.join(sound), [0xff_u8, 0xfe, 0x80, 0x82, 0x00]).expect("a change");
    std::fs::write(dir.join(hash), "b\n").expect("a change");
    let mut runner = system(dir.path());
    assert_eq!(
        crate::changes::diff_since(&mut runner, "HEAD", &[], &[])
            .map_err(|failure| failure.summary),
        Ok(format!(
            "diff --git a/{hash} b/{hash}\nindex 7898192..6178079 100644\n--- a/{hash}\n+++ b/{hash}\n@@ -1 +1 @@\n-a\n+b\n"
        )),
        "the Rust file's section, never the bytes of a file no mutant is made from"
    );
}

#[test]
fn tells_a_file_turned_into_a_link_from_a_change_git_left_out() {
    let dir = scratch("type-change");
    let (markdown, hash, linked) = (
        "docs/a.md",
        "crates/audio-hash/src/lib.rs",
        "crates/audio-hash/src/b.rs",
    );
    for path in [markdown, hash, linked] {
        std::fs::create_dir_all(dir.join(path).parent().expect("a parent")).expect("its directory");
        std::fs::write(dir.join(path), "a\n").expect("a file");
    }
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "."]);
    let _commit = hermetic_git(&dir, &["commit", "--quiet", "-m", "first"]);
    let link = |path: &str| {
        std::fs::remove_file(dir.join(path)).expect("removed");
        std::os::unix::fs::symlink("elsewhere", dir.join(path)).expect("a link");
    };
    link(markdown);
    std::fs::write(dir.join(hash), "b\n").expect("a change");
    let mut runner = system(dir.path());
    let mutated = |git: &mut SystemRunner| {
        let changed = crate::changes::changed_since(git, "HEAD").expect("the changes");
        crate::changes::mutated_diff(
            git,
            &mut Vec::new(),
            "HEAD",
            (&changed, &[]),
            Vec::new(),
            Vec::new(),
            &[],
        )
        .map_err(|failure| failure.summary)
    };
    assert_eq!(
        mutated(&mut runner),
        Ok(format!(
            "diff --git a/{hash} b/{hash}\nindex 7898192..6178079 100644\n--- a/{hash}\n+++ b/{hash}\n@@ -1 +1 @@\n-a\n+b\n"
        )),
        "a document turned into a link is no Rust change"
    );
    link(linked);
    assert_eq!(
        mutated(&mut runner),
        Err(format!(
            "git's diff shows {linked} as two sections, a file deleted then one created: its type \
             changed (a file turned into a symbolic link, or the reverse), which cargo-mutants \
             would read as one change"
        )),
        "a Rust file turned into a link, said as such"
    );
}

#[test]
fn mutates_an_honest_change_staged_or_not() {
    let dir = scratch("honest-change");
    let (edited, deleted) = (
        "crates/audio-hash/src/lib.rs",
        "crates/audio-hash/src/b c.rs",
    );
    std::fs::create_dir_all(dir.join("crates/audio-hash/src")).expect("its directory");
    for path in [edited, deleted] {
        std::fs::write(dir.join(path), "a\n").expect("a file");
    }
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "."]);
    let _commit = hermetic_git(&dir, &["commit", "--quiet", "-m", "first"]);
    let mut runner = system(dir.path());
    for (state, expected) in [
        ("edited", " M crates/audio-hash/src/lib.rs\n"),
        ("staged", "M  crates/audio-hash/src/lib.rs\n"),
        ("edited again", "MM crates/audio-hash/src/lib.rs\n"),
        (
            "deleted",
            " D \"crates/audio-hash/src/b c.rs\"\nMM crates/audio-hash/src/lib.rs\n",
        ),
        (
            "every file deleted",
            " D \"crates/audio-hash/src/b c.rs\"\nMD crates/audio-hash/src/lib.rs\n",
        ),
    ] {
        match state {
            "staged" => drop(hermetic_git(&dir, &["add", "."])),
            "deleted" => std::fs::remove_file(dir.join(deleted)).expect("removed"),
            "every file deleted" => std::fs::remove_file(dir.join(edited)).expect("removed"),
            text => std::fs::write(dir.join(edited), text).expect("a change"),
        }
        assert_eq!(
            hermetic_git(&dir, &["status", "--porcelain"]),
            expected,
            "{state}: the state git shows"
        );
        assert_eq!(
            crate::changes::shown_whole(&mut runner),
            Ok(()),
            "{state}: a change git shows whole"
        );
    }
}

/// What the git-fed functions of the mutation step and of the tree gates answer in a
/// repository at `dir` holding two Rust files and a change, after `configure` ran there,
/// their git started with the variables of `env`.
fn git_answers(
    dir: &Path,
    env: &'static [(&'static str, &'static str)],
    configure: &dyn Fn(&Path),
) -> Vec<String> {
    let (first, second) = (
        "crates/audio-hash/src/lib.rs",
        "crates/audio-hash/src/b c.rs",
    );
    std::fs::create_dir_all(dir.join("crates/audio-hash/src")).expect("its directory");
    std::fs::write(dir.join(first), "a\n\nb\nc\n").expect("a file");
    std::fs::write(dir.join(second), "x\n").expect("a file");
    let _init = hermetic_git(dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(dir, &["add", "."]);
    let _commit = hermetic_git(dir, &["commit", "--quiet", "-m", "first"]);
    configure(dir);
    std::fs::write(dir.join(first), "a\n\nb\nd\n").expect("a change");
    std::fs::write(dir.join(second), "y\n").expect("a change");
    std::fs::write(dir.join("crates/audio-hash/src/new.rs"), "n\n").expect("a new file");
    let mut runner = SystemRunner {
        root: dir.to_path_buf(),
        env,
        jobs: Ok(None),
    };
    let changed = crate::changes::changed_since(&mut runner, "HEAD").expect("the changes");
    let new = crate::changes::new_rust_files(&mut runner).expect("the new files");
    let tree = crate::proof_record::tree_cleanliness(&mut runner).expect("the tree");
    vec![
        changed.join("|"),
        new.join("|"),
        crate::changes::mutated_diff(
            &mut runner,
            &mut Vec::new(),
            "HEAD",
            (&changed, &[]),
            Vec::new(),
            Vec::new(),
            &[],
        )
        .map_err(|failure| failure.summary)
        .unwrap_or_else(|reason| reason),
        crate::unclean(&tree).unwrap_or_default(),
    ]
}

#[test]
fn gives_the_same_answers_under_a_hostile_git_configuration() {
    let plain = scratch("plain-git");
    let hostile = scratch("hostile-git");
    let expected = git_answers(&plain, &HERMETIC, &|_| {});
    assert_eq!(
        expected.get(..3),
        Some(PLAIN_GIT_ANSWERS.map(str::to_owned).as_slice()),
        "the plain run's answers, as known"
    );
    let answers = git_answers(&hostile, &HERMETIC, &|dir| {
        for (key, value) in [
            ("diff.suppressBlankEmpty", "true"),
            ("diff.noprefix", "true"),
            ("diff.mnemonicPrefix", "true"),
            ("diff.renames", "copies"),
            ("diff.external", "false"),
            ("diff.orderFile", "order.txt"),
            ("diff.context", "0"),
            ("diff.interHunkContext", "9"),
            ("diff.algorithm", "histogram"),
            ("diff.indentHeuristic", "false"),
            ("diff.relative", "true"),
            ("color.ui", "always"),
            ("core.quotePath", "true"),
            ("status.showUntrackedFiles", "no"),
            ("status.relativePaths", "true"),
        ] {
            let _set = hermetic_git(dir, &["config", key, value]);
        }
        std::fs::write(dir.join("order.txt"), "*b*\n").expect("an order file");
        std::fs::write(
            dir.join(".git/info/attributes"),
            "*.rs -diff binary diff=nothing\n",
        )
        .expect("attributes no gate reads");
        std::fs::write(dir.join(".git/info/exclude"), "*.txt\n").expect("excludes");
    });
    assert_eq!(
        answers.get(..2),
        expected.get(..2),
        "the changed paths and the new Rust files"
    );
    assert_eq!(
        answers.get(2),
        expected.get(2),
        "the diff cargo-mutants reads"
    );
    assert_eq!(
        (
            expected.get(3).map(String::as_str),
            answers.get(3).map(String::as_str)
        ),
        (
            Some("` M \"crates/audio-hash/src/b c.rs\"` is not committed"),
            Some("` M \"crates/audio-hash/src/b c.rs\"` is not committed")
        ),
        "the tree is not clean, whatever the configuration"
    );
}

/// The changed paths, the new Rust files and the diff [`git_answers`] gives with no
/// configuration of git's: the reference every other configuration's answers must equal.
const PLAIN_GIT_ANSWERS: [&str; 3] = [
    "crates/audio-hash/src/b c.rs|crates/audio-hash/src/lib.rs",
    "crates/audio-hash/src/new.rs",
    "diff --git a/crates/audio-hash/src/b c.rs b/crates/audio-hash/src/b c.rs\n\
     index 587be6b..975fbec 100644\n\
     --- a/crates/audio-hash/src/b c.rs\t\n\
     +++ b/crates/audio-hash/src/b c.rs\t\n\
     @@ -1 +1 @@\n\
     -x\n\
     +y\n\
     diff --git a/crates/audio-hash/src/lib.rs b/crates/audio-hash/src/lib.rs\n\
     index 068025d..6b37b6d 100644\n\
     --- a/crates/audio-hash/src/lib.rs\n\
     +++ b/crates/audio-hash/src/lib.rs\n\
     @@ -1,4 +1,4 @@\n\
     \x20a\n\
     \x20\n\
     \x20b\n\
     -c\n\
     +d\n",
];

/// The variables of a test's git, and a user's `GIT_DIFF_OPTS` asking for diffs without
/// context, which git applies after the options of its command line.
static TERSE_DIFFS: [(&str, &str); 5] = [
    HERMETIC[0],
    HERMETIC[1],
    HERMETIC[2],
    HERMETIC[3],
    ("GIT_DIFF_OPTS", "--unified=0"),
];

#[test]
fn gives_the_same_diff_under_a_user_s_diff_options() {
    let dir = scratch("terse-git");
    assert_eq!(
        git_answers(&dir, &TERSE_DIFFS, &|_| {}).get(..3),
        Some(PLAIN_GIT_ANSWERS.map(str::to_owned).as_slice()),
        "the changed paths, the new Rust files and the diff with its context"
    );
}

#[test]
fn reads_the_changed_lines_whatever_git_attributes_say() {
    let dir = scratch("binary-attributes");
    let path = "crates/audio-hash/src/lib.rs";
    std::fs::create_dir_all(dir.join("crates/audio-hash/src")).expect("its directory");
    std::fs::write(dir.join(path), "a\n").expect("a file");
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "."]);
    let _commit = hermetic_git(&dir, &["commit", "--quiet", "-m", "first"]);
    std::fs::write(dir.join(path), "b\n").expect("a change");
    for attribute in ["-diff", "binary"] {
        std::fs::write(
            dir.join(".git/info/attributes"),
            format!("*.rs {attribute}\n"),
        )
        .expect("an attribute no gate sees");
        let mut runner = system(dir.path());
        let diff = crate::changes::diff_since(&mut runner, "HEAD", &[], &[]).expect("a diff");
        assert!(
            diff.ends_with("@@ -1 +1 @@\n-a\n+b\n"),
            "{attribute}: the changed line, never `Binary files … differ`: {diff}"
        );
        assert_eq!(
            crate::changes::incomplete_diff(&diff, &BTreeSet::from([path])),
            None,
            "{attribute}"
        );
    }
}

#[test]
fn takes_a_diff_git_wrote_from_its_directory_and_refuses_a_quoted_path() {
    // The GPU workspace's sections of a diff real git wrote, each path from its directory;
    // then a quoted header, git's for a path out of printable ASCII, refused rather than
    // left out as of no crate of the workspace.
    let dir = scratch("gpu-sections");
    let (path, odd) = (
        "crates/visual-gpu/src/lib.rs",
        "crates/visual-gpu/src/\u{e9}.rs",
    );
    std::fs::create_dir_all(dir.join("crates/visual-gpu/src")).expect("its directory");
    std::fs::write(dir.join(path), "a\n").expect("a file");
    std::fs::write(dir.join(odd), "a\n").expect("a file of an odd name");
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "."]);
    let _commit = hermetic_git(&dir, &["commit", "--quiet", "-m", "first"]);
    std::fs::write(dir.join(path), "b\n").expect("a change");
    let mut runner = system(dir.path());
    let diff = crate::changes::diff_since(&mut runner, "HEAD", &[], &[]).expect("a diff");
    assert_eq!(
        crate::changes::within("crates/visual-gpu", &diff),
        Ok(String::from(
            "diff --git a/src/lib.rs b/src/lib.rs\nindex 7898192..6178079 100644\n--- \
             a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-a\n+b\n"
        )),
        "{diff}"
    );
    std::fs::write(dir.join(odd), "b\n").expect("a change of the odd name");
    let quoted_diff = crate::changes::diff_since(&mut runner, "HEAD", &[], &[]).expect("a diff");
    let quoted = "diff --git \"a/crates/visual-gpu/src/\\303\\251.rs\" \
                  \"b/crates/visual-gpu/src/\\303\\251.rs\"";
    assert!(quoted_diff.contains(quoted), "git quotes it: {quoted_diff}");
    assert_eq!(
        crate::changes::within("crates/visual-gpu", &quoted_diff),
        Err(crate::Failure::from(format!(
            "git wrote `{quoted}`, a header whose path cannot be read (quoted)"
        )))
    );
}

#[test]
fn refuses_a_diff_that_is_not_every_change_in_text() {
    let (first, second) = ("crates/a/src/b.rs", "crates/a/src/c.rs");
    let one = one_line_change(first);
    let two = format!("{one}{}", one_line_change(second));
    let incomplete = |diff: &str, expected: &[&str]| {
        crate::changes::incomplete_diff(diff, &expected.iter().copied().collect())
    };
    assert_eq!(incomplete(&one, &[first]), None, "one section, one change");
    assert_eq!(
        incomplete(&two, &[second, first]),
        None,
        "two of each, in any order"
    );
    assert_eq!(incomplete("", &[]), None, "none of either");
    assert_eq!(
        incomplete(&one, &[first, second]),
        Some(format!(
            "git's diff holds no section for {second}, a changed Rust file: it left the change out, \
             whose mutants would go untested"
        )),
        "a change left out"
    );
    assert_eq!(
        incomplete(&two, &[first]),
        Some(format!(
            "git's diff holds a section for {second}, which is no changed Rust file outside the \
             crates left out"
        )),
        "a section of a file not changed"
    );
    assert_eq!(
        incomplete(&one, &[second]),
        Some(format!(
            "git's diff holds no section for {second}, a changed Rust file: it left the change out, \
             whose mutants would go untested"
        )),
        "as many sections as changes, but of another file"
    );
    let header = format!("diff --git a/{first} b/{first}");
    for binary in [
        format!("Binary files a/{first} and b/{first} differ\n"),
        "GIT binary patch\nliteral 2\n".to_owned(),
    ] {
        assert_eq!(
            incomplete(&format!("{header}\nindex 1..2 100644\n{binary}"), &[first]),
            Some(format!(
                "git wrote `{header}` as binary: cargo-mutants would see none of its changed \
                 lines"
            )),
            "{binary}"
        );
    }
    let content = format!(
        "{header}\n--- a/{first}\n+++ b/{first}\n@@ -1,3 +1,3 @@\n-Binary files\n \
         GIT binary patch\n\n+deleted file mode 100644\n+diff --git x\n"
    );
    assert_eq!(
        incomplete(&content, &[first]),
        None,
        "lines of a file, an empty one included, are no binary section, nor a section"
    );
    let deleted = format!("{header}\ndeleted file mode 100644\n--- a/{first}\n+++ /dev/null\n");
    let created = format!("{header}\nnew file mode 120000\n--- /dev/null\n+++ b/{first}\n");
    assert_eq!(
        incomplete(&format!("{deleted}{created}"), &[first]),
        Some(format!(
            "git's diff shows {first} as two sections, a file deleted then one created: its type \
             changed (a file turned into a symbolic link, or the reverse), which cargo-mutants \
             would read as one change"
        )),
        "a type change"
    );
    for twice in [
        format!("{one}{one}"),
        format!("{deleted}{}{created}", one_line_change(second)),
        format!("{one}{deleted}{created}"),
        format!("{one}diff --git a/{second} b/{second}\ndeleted file mode 100644\n{one}"),
    ] {
        assert_eq!(
            incomplete(&twice, &[first, second]),
            Some(format!("git's diff shows {first} in two sections")),
            "not a deletion followed by its creation: {twice}"
        );
    }
}

#[test]
fn refuses_a_section_header_whose_path_it_cannot_read() {
    let first = "crates/a/src/b.rs";
    let incomplete = |diff: &str, expected: &[&str]| {
        crate::changes::incomplete_diff(diff, &expected.iter().copied().collect())
    };
    let spaced = "crates/a/src/x b/y.rs";
    assert_eq!(
        incomplete(&one_line_change(spaced), &[spaced]),
        None,
        "a path holding ` b/`, read by the rule without renames"
    );
    for unread in [
        "diff --git \"a/crates/a/src/caf\\303\\251.rs\" \"b/crates/a/src/caf\\303\\251.rs\"",
        "diff --git a/crates/a/src/b.rs b/crates/a/src/c.rs",
        "diff --git a/crates/a/src/b.rs",
        "diff --git a/x",
        "diff --git a/",
        "diff --git a/b.rs c/b.rs",
        "diff --git a/\u{e9}.rs b/\u{e9}.rs\u{e9}",
    ] {
        assert_eq!(
            incomplete(&format!("{unread}\n"), &[first]),
            Some(format!(
                "git wrote `{unread}`, a header whose path cannot be read (quoted, or not \
                 `a/<path> b/<path>`)"
            )),
            "{unread}"
        );
    }
}

#[test]
fn reads_the_commits_objects_whatever_a_replace_ref_says() {
    let dir = scratch("replace-ref");
    let path = "crates/audio-hash/src/lib.rs";
    std::fs::create_dir_all(dir.join("crates/audio-hash/src")).expect("its directory");
    std::fs::write(dir.join(path), "a\n").expect("a file");
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "."]);
    let _base = hermetic_git(&dir, &["commit", "--quiet", "-m", "base"]);
    let base = hermetic_git(&dir, &["rev-parse", "HEAD"]);
    std::fs::write(dir.join(path), "b\n").expect("a change");
    let _change = hermetic_git(&dir, &["commit", "--quiet", "-am", "change"]);
    let tree = hermetic_git(&dir, &["rev-parse", "HEAD:"]);
    let lookalike = hermetic_git(&dir, &["commit-tree", "-m", "lookalike", tree.trim()]);
    let _replace = hermetic_git(&dir, &["replace", base.trim(), lookalike.trim()]);
    assert_eq!(
        hermetic_git(&dir, &["diff", "--name-only", base.trim()]),
        "",
        "the replace ref is in force for git"
    );
    assert_eq!(
        crate::changes::changed_since(&mut system(dir.path()), base.trim()).expect("the changes"),
        vec![path.to_owned()],
        "xtask's git reads the base's own tree"
    );
}

#[test]
fn mutates_nothing_without_a_change() {
    let mut fake = passing();
    let _changes = fake
        .files
        .insert(format!("capture {}", CHANGES.0), String::new());
    let _report = fake.files.remove(UNVIABLE_REPORT);
    let mut out = Vec::new();
    assert_eq!(
        run_steps(&rust_mutation_of_changes(), &mut fake, &mut out),
        Ok(()),
        "an empty diff passes"
    );
    assert!(
        !fake.ran.iter().any(|line| line.starts_with("cargo mutants")
            || line.starts_with("write target/xtask/changes")),
        "no diff written, nothing mutated: {:?}",
        fake.ran
    );
    assert!(
        String::from_utf8(out).expect("UTF-8").contains(
            "  no change since abc1230000000000000000000000000000000000 (merge base with @{upstream}): no mutant to test\n"
        ),
        "said"
    );
}

#[test]
fn mutates_new_rust_files_whole() {
    let mut fake = passing();
    for (path, text) in [
        ("crates/a/src/new.rs", "fn g() {}\nfn h() {}\n"),
        ("crates/a/src/open.rs", "fn k() {}"),
        ("crates/a/src/empty.rs", ""),
    ] {
        let _new = fake.files.insert(path.to_owned(), text.to_owned());
    }
    let _listed = fake.files.insert(
        format!("capture {}", NEW_RUST_FILES.0),
        "crates/a/src/new.rs\0crates/a/src/open.rs\0crates/a/src/empty.rs\0".to_owned(),
    );
    assert_eq!(
        run_steps(&rust_mutation_of_changes(), &mut fake, &mut Vec::new()),
        Ok(()),
        "mutated"
    );
    assert_eq!(
        fake.files.get(CHANGES_DIFF).map(String::as_str),
        Some(
            format!(
                "{}diff --git a/crates/a/src/new.rs b/crates/a/src/new.rs\nnew file mode 100644\n--- /dev/null\n+++ b/crates/a/src/new.rs\n@@ -0,0 +1,2 @@\n+fn g() {{}}\n+fn h() {{}}\n\
                 diff --git a/crates/a/src/open.rs b/crates/a/src/open.rs\nnew file mode 100644\n--- /dev/null\n+++ b/crates/a/src/open.rs\n@@ -0,0 +1,1 @@\n+fn k() {{}}\n\\ No newline at end of file\n",
                CHANGES.1
            )
            .as_str()
        ),
        "each new file added whole, the empty one apart"
    );
    let mut only_new = passing();
    let _changes = only_new
        .files
        .insert(format!("capture {}", CHANGES.0), String::new());
    let _new = only_new
        .files
        .insert("crates/a/src/new.rs".to_owned(), "fn g() {}\n".to_owned());
    let _only = only_new.files.insert(
        format!("capture {}", NEW_RUST_FILES.0),
        "crates/a/src/new.rs\0".to_owned(),
    );
    assert_eq!(
        run_steps(&rust_mutation_of_changes(), &mut only_new, &mut Vec::new()),
        Ok(()),
        "mutated"
    );
    assert!(
        only_new
            .ran
            .iter()
            .any(|line| line.starts_with("cargo mutants")),
        "a new file alone is a change"
    );
    let mut unreadable = passing();
    let _gone = unreadable.files.insert(
        format!("capture {}", NEW_RUST_FILES.0),
        "crates/a/src/gone.rs\0".to_owned(),
    );
    assert_eq!(
        run_steps(
            &rust_mutation_of_changes(),
            &mut unreadable,
            &mut Vec::new()
        ),
        failed("Rust mutation testing of the changes: cannot read crates/a/src/gone.rs: missing"),
        "a new file that cannot be read"
    );
}

#[test]
fn reports_why_the_changes_cannot_be_mutated() {
    // The changes of the root's workspace: git leaves the GPU workspace out.
    let root_changes = format!(
        "{} :(exclude)crates/visual-gpu/ :(exclude)tooling/wgsl/wgsl-test/ :(exclude)crates/visual-gpu/vendor/wgpu-hal/ :(exclude)tooling/wgsl/vendor/wgpu-hal/",
        CHANGES.0
    );
    for (broken, expected) in [
        (
            root_changes.as_str(),
            format!("cannot read the changes: cannot run `{root_changes}`: not found"),
        ),
        (
            NEW_RUST_FILES.0,
            format!(
                "cannot list the new Rust files: cannot run `{}`: not found",
                NEW_RUST_FILES.0
            ),
        ),
        (
            "write target/xtask/changes.diff",
            "cannot write target/xtask/changes.diff: read-only".to_owned(),
        ),
        (
            "cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --workspace --in-diff target/xtask/changes.diff --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored",
            "cannot run `cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --workspace --in-diff target/xtask/changes.diff --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored`: not found".to_owned(),
        ),
    ] {
        let mut fake = passing();
        fake.broken = Some(broken.to_owned());
        assert_eq!(
            run_steps(&rust_mutation_of_changes(), &mut fake, &mut Vec::new()),
            failed(format!("Rust mutation testing of the changes: {expected}")),
            "{broken}"
        );
    }
}

#[test]
fn reads_the_versions_spent_at_origin_dev_then_origin_main_then_main() {
    let mut fake = passing();
    assert_eq!(
        crate::changes::spent_base(&mut fake).map_err(|failure| failure.summary),
        Ok((
            "fed4560000000000000000000000000000000000".to_owned(),
            "origin/dev"
        )),
        "origin/dev, holding origin/main"
    );
    assert_eq!(
        fake.ran,
        [
            format!("capture {}", INTEGRATION_REFS.0),
            format!("capture {}", DEV_HOLDS_MAIN.0),
            format!("capture {}", INTEGRATION_BASE.0),
        ],
        "origin/dev first, never the upstream"
    );
    let mut fallen_back = passing();
    with_integration_refs(
        &mut fallen_back,
        &["refs/heads/main", "refs/remotes/origin/main"],
    );
    assert_eq!(
        crate::changes::spent_base(&mut fallen_back).map_err(|failure| failure.summary),
        Ok((
            "cab7890000000000000000000000000000000000".to_owned(),
            "origin/main"
        )),
        "origin/main, when origin/dev does not exist"
    );
    let mut none = passing();
    with_integration_refs(&mut none, &[]);
    assert_eq!(
        crate::changes::spent_base(&mut none).map(|_base| ()),
        failed(
            "no merge base with origin/dev, origin/main or main to read the algorithm versions \
             spent from (fetch or create one of them)"
        ),
        "none: said"
    );
}

#[test]
fn reads_the_versions_spent_where_real_git_says_dev_is() {
    let dir = scratch("spent-base");
    let (remote, clone) = (dir.join("remote.git"), dir.join("clone"));
    std::fs::create_dir_all(clone.join("conformance")).expect("the clone's directories");
    let _bare = hermetic_git(&dir, &["init", "--quiet", "--bare", "remote.git"]);
    let _init = hermetic_git(&clone, &["init", "--quiet", "--initial-branch=main"]);
    let record = |text: &str, message: &str| {
        std::fs::write(clone.join(crate::CONFORMANCE_RECORD), text).expect("the record");
        let _add = hermetic_git(&clone, &["add", "."]);
        let _commit = hermetic_git(&clone, &["commit", "--quiet", "-m", message]);
        hermetic_git(&clone, &["rev-parse", "HEAD"])
            .trim()
            .to_owned()
    };
    let on_main = record("{\"osc~\": 1}\n", "version 1 on main");
    let _remote = hermetic_git(
        &clone,
        &[
            "remote",
            "add",
            "origin",
            remote.to_str().expect("UTF-8 path"),
        ],
    );
    let _pushed_main = hermetic_git(&clone, &["push", "--quiet", "origin", "main"]);
    let _dev = hermetic_git(&clone, &["switch", "--quiet", "-c", "dev"]);
    let on_dev = record("{\"osc~\": 2}\n", "version 2 on dev, not yet on main");
    let _pushed_dev = hermetic_git(&clone, &["push", "--quiet", "origin", "dev"]);
    let _branch = hermetic_git(&clone, &["switch", "--quiet", "-c", "work"]);
    let pushed = record("{\"osc~\": 3}\n", "version 3 pushed on the branch");
    let _upstream = hermetic_git(&clone, &["push", "--quiet", "-u", "origin", "work"]);
    let mut runner = system(clone.clone());
    assert_eq!(
        crate::changes::mutation_base(&mut runner).map_err(|failure| failure.summary),
        Ok((pushed, "@{upstream}")),
        "the changes are measured from the upstream, ahead of dev"
    );
    assert_eq!(
        crate::changes::spent_base(&mut runner).map_err(|failure| failure.summary),
        Ok((on_dev.clone(), "origin/dev")),
        "the versions spent are those on dev, never the upstream's nor only main's"
    );
    assert_eq!(
        crate::file_at(&mut runner, &on_dev, crate::CONFORMANCE_RECORD)
            .map_err(|failure| failure.summary),
        Ok(Some("{\"osc~\": 2}\n".to_owned())),
        "version 2, on dev only, counts as spent"
    );
    let _gone = hermetic_git(&clone, &["push", "--quiet", "origin", "--delete", "dev"]);
    assert_eq!(
        crate::changes::spent_base(&mut runner).map_err(|failure| failure.summary),
        Ok((on_main.clone(), "origin/main")),
        "a remote without dev: origin/main"
    );
    let _forgotten = hermetic_git(&clone, &["remote", "remove", "origin"]);
    let _local_dev = hermetic_git(&clone, &["branch", "--quiet", "-D", "dev"]);
    assert_eq!(
        crate::changes::spent_base(&mut runner).map_err(|failure| failure.summary),
        Ok((on_main, "main")),
        "a clone with no remote: main"
    );
}

#[test]
fn reads_the_integration_branch_where_real_git_says_dev_is() {
    let dir = scratch("integration-base");
    let (remote, clone) = (dir.join("remote.git"), dir.join("clone"));
    std::fs::create_dir_all(&clone).expect("the clone's directory");
    let _bare = hermetic_git(&dir, &["init", "--quiet", "--bare", "remote.git"]);
    let _init = hermetic_git(&clone, &["init", "--quiet", "--initial-branch=main"]);
    let commit = |message: &str| {
        let _commit = hermetic_git(
            &clone,
            &["commit", "--quiet", "--allow-empty", "-m", message],
        );
        hermetic_git(&clone, &["rev-parse", "HEAD"])
            .trim()
            .to_owned()
    };
    let on_main = commit("on main");
    let _remote = hermetic_git(
        &clone,
        &[
            "remote",
            "add",
            "origin",
            remote.to_str().expect("UTF-8 path"),
        ],
    );
    let _pushed_main = hermetic_git(&clone, &["push", "--quiet", "origin", "main"]);
    let _dev = hermetic_git(&clone, &["switch", "--quiet", "-c", "dev"]);
    let on_dev = commit("on dev, not yet on main");
    let _pushed_dev = hermetic_git(&clone, &["push", "--quiet", "origin", "dev"]);
    let _branch = hermetic_git(&clone, &["switch", "--quiet", "-c", "work"]);
    let pushed = commit("pushed on the branch");
    let _upstream = hermetic_git(&clone, &["push", "--quiet", "-u", "origin", "work"]);
    let _local = commit("not pushed");
    // A local `dev` left behind its remote is never read: it would put the base back on main.
    let _behind = hermetic_git(&clone, &["branch", "--quiet", "--force", "dev", &on_main]);
    let mut runner = system(clone.clone());
    assert_eq!(
        crate::changes::mutation_base(&mut runner).map_err(|failure| failure.summary),
        Ok((pushed, "@{upstream}")),
        "the changes are measured from the upstream, ahead of dev"
    );
    assert_eq!(
        crate::changes::integration_base(&mut runner, "what is read")
            .map_err(|failure| failure.summary),
        Ok((on_dev.clone(), "origin/dev")),
        "what the integration branch holds is read at dev, ahead of main"
    );
    assert_each_reader_reads(
        &clone,
        &Reads::At {
            base: &on_dev,
            against: "origin/dev",
            full: "refs/remotes/origin/dev",
            asked: &[
                "git merge-base --is-ancestor refs/remotes/origin/main refs/remotes/origin/dev",
            ],
        },
    );
    assert_eq!(
        crate::changes::spent_base(&mut runner).map_err(|failure| failure.summary),
        Ok((on_dev.clone(), "origin/dev")),
        "the versions spent are those on dev, as everything final"
    );
    let _unset = hermetic_git(&clone, &["branch", "--quiet", "--unset-upstream"]);
    assert_eq!(
        crate::changes::mutation_base(&mut runner).map_err(|failure| failure.summary),
        Ok((on_dev, "origin/dev")),
        "without an upstream, the changes are measured from dev"
    );
    let _gone = hermetic_git(&clone, &["push", "--quiet", "origin", "--delete", "dev"]);
    assert_eq!(
        crate::changes::integration_base(&mut runner, "what is read")
            .map_err(|failure| failure.summary),
        Ok((on_main.clone(), "origin/main")),
        "a remote without dev: origin/main"
    );
    assert_eq!(
        crate::changes::mutation_base(&mut runner).map_err(|failure| failure.summary),
        Ok((on_main, "origin/main")),
        "a remote without dev and no upstream: origin/main"
    );
}

/// A remote and its clone in `dir`, the clone's `main` pushed and `dev` made from it and
/// pushed, then the branch `work` checked out from `main`, each commit written by `commit`
/// holding `files` (its path and text); returns the clone and the commit `main` and `dev`
/// start at.
fn integration_clone(dir: &Path, files: &[(&str, &str)]) -> (std::path::PathBuf, String) {
    let (remote, clone) = (
        dir.join("remote.git"),
        dir.join(
            hint_matrix("hint_repository")
                .as_str()
                .expect("a repository's name"),
        ),
    );
    std::fs::create_dir_all(clone.join("conformance")).expect("the clone's directories");
    let _bare = hermetic_git(dir, &["init", "--quiet", "--bare", "remote.git"]);
    let _init = hermetic_git(&clone, &["init", "--quiet", "--initial-branch=main"]);
    let start = commit_files(&clone, files, "the start of main and dev");
    let _remote = hermetic_git(
        &clone,
        &[
            "remote",
            "add",
            "origin",
            remote.to_str().expect("UTF-8 path"),
        ],
    );
    let _pushed_main = hermetic_git(&clone, &["push", "--quiet", "origin", "main"]);
    let _pushed_dev = hermetic_git(&clone, &["push", "--quiet", "origin", "main:dev"]);
    (clone, start)
}

/// The value of `key` in the shared test matrix: a hint is followed from a repository whose
/// path holds a space and a quote, from each of its directories.
fn hint_matrix(key: &str) -> serde_json::Value {
    let matrix: serde_json::Value =
        serde_json::from_str(include_str!("../../../conformance/test-matrix.json")).expect("JSON");
    matrix[key].clone()
}

/// The directories of the shared test matrix a hint is followed from, relative to the
/// repository's root.
fn hint_directories() -> Vec<String> {
    hint_matrix("hint_directories")
        .as_array()
        .expect("directories")
        .iter()
        .map(|directory| directory.as_str().expect("a directory").to_owned())
        .collect()
}

/// Writes `files` (each path and text) in `clone`, commits them as `message` and gives the
/// commit's hash.
fn commit_files(clone: &Path, files: &[(&str, &str)], message: &str) -> String {
    for (path, text) in files {
        std::fs::write(clone.join(path), text).expect("a file of the commit");
    }
    let _add = hermetic_git(clone, &["add", "."]);
    let _commit = hermetic_git(
        clone,
        &["commit", "--quiet", "--allow-empty", "-m", message],
    );
    hermetic_git(clone, &["rev-parse", "HEAD"])
        .trim()
        .to_owned()
}

/// A real runner at a clone that runs its git commands, each recorded, and refuses every
/// command of another program, as one not in the fixture: each reader of the integration
/// base runs on real git up to its first command that is not git's.
struct GitAlone {
    /// The runner of the clone.
    system: SystemRunner,
    /// The git commands run, in order, each as its line.
    ran: Vec<String>,
}

impl GitAlone {
    /// A runner of `clone`'s git, nothing run yet.
    fn at(clone: &Path) -> Self {
        Self {
            system: system(clone.to_path_buf()),
            ran: Vec::new(),
        }
    }

    /// Records `cmd` if it is git's, or refuses it.
    fn admit(&mut self, cmd: &crate::Cmd) -> Result<(), crate::CommandFailure> {
        if cmd.program == "git" {
            self.ran.push(cmd.line());
            Ok(())
        } else {
            Err(crate::CommandFailure::of(
                cmd,
                crate::Failed::NotStarted("not in the fixture".to_owned()),
            ))
        }
    }
}

impl crate::Runner for GitAlone {
    fn run(&mut self, cmd: &crate::Cmd) -> Result<(), crate::CommandFailure> {
        self.admit(cmd)?;
        self.system.run(cmd)
    }
    fn read(&mut self, path: &str) -> std::io::Result<String> {
        self.system.read(path)
    }
    fn read_bytes(&mut self, path: &str) -> std::io::Result<Vec<u8>> {
        self.system.read_bytes(path)
    }
    fn fresh_dir(&mut self, path: &str) -> std::io::Result<()> {
        self.system.fresh_dir(path)
    }
    fn sha256(&mut self, path: &str) -> std::io::Result<String> {
        self.system.sha256(path)
    }
    fn files_below(&mut self, dir: &str) -> std::io::Result<Vec<String>> {
        self.system.files_below(dir)
    }
    fn tracked(&mut self, patterns: &[&str]) -> Result<Vec<String>, crate::CommandFailure> {
        self.system.tracked(patterns)
    }
    fn capture(&mut self, cmd: &crate::Cmd) -> Result<String, crate::CommandFailure> {
        self.admit(cmd)?;
        self.system.capture(cmd)
    }
    fn run_for_stdout(&mut self, cmd: &crate::Cmd) -> crate::Ran {
        match self.admit(cmd) {
            Ok(()) => self.system.run_for_stdout(cmd),
            Err(refused) => crate::Ran {
                stdout: String::new(),
                stderr: String::new(),
                ended: Err(refused),
            },
        }
    }
    fn write(&mut self, path: &str, text: &str) -> std::io::Result<()> {
        self.system.write(path, text)
    }
    fn parallelism(&mut self) -> core::num::NonZeroUsize {
        self.system.parallelism()
    }
    fn jobs_cap(&mut self) -> Result<Option<core::num::NonZeroUsize>, String> {
        self.system.jobs_cap()
    }
    fn environment(&mut self) -> crate::Environment {
        self.system.environment()
    }
    fn clock(&mut self) -> core::time::Duration {
        self.system.clock()
    }
}

#[test]
fn runs_the_git_of_a_clone_and_refuses_every_other_program() {
    let dir = scratch("git-alone");
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let mut runner = GitAlone::at(&dir);
    let git = crate::Cmd::new(
        "git",
        &["rev-parse", "--is-inside-work-tree"],
        crate::Dir::Root,
    );
    assert_eq!(
        crate::Runner::capture(&mut runner, &git),
        Ok("true\n".to_owned()),
        "git runs"
    );
    let cargo = crate::Cmd::new("cargo", &["--version"], crate::Dir::Root);
    let refused = Err(crate::CommandFailure::of(
        &cargo,
        crate::Failed::NotStarted("not in the fixture".to_owned()),
    ));
    assert_eq!(
        crate::Runner::capture(&mut runner, &cargo).map(|_out| ()),
        refused,
        "capture"
    );
    assert_eq!(crate::Runner::run(&mut runner, &cargo), refused, "run");
    assert_eq!(
        crate::Runner::run_for_stdout(&mut runner, &cargo).ended,
        refused,
        "run for its output"
    );
    assert_eq!(
        runner.ran,
        ["git rev-parse --is-inside-work-tree"],
        "only git's recorded"
    );
}

/// What each reader of the integration base is expected to read in a clone.
enum Reads<'a> {
    /// At `base`, the merge base with `against` (its short name, then its ref), after the
    /// ancestry questions `asked`, each a line of git.
    At {
        /// The merge base.
        base: &'a str,
        /// The branch read, as its messages name it.
        against: &'static str,
        /// The branch read, as git is asked it.
        full: &'static str,
        /// The ancestry questions asked first.
        asked: &'a [&'a str],
    },
    /// Nothing: the integration branch and `main` have diverged.
    Diverged,
}

/// Runs each reader of the integration base in `clone`, the light selection, the native
/// parts, the history gate's pins and the versions spent, through real git
/// ([`GitAlone`]), and asserts what each read and how it ended, as `reads` says: a reader
/// reading its base itself (`git merge-base HEAD origin/dev`) shows in the git it ran.
fn assert_each_reader_reads(clone: &Path, reads: &Reads<'_>) {
    const ASKED: &str = "the integration refs listed";
    let listed = INTEGRATION_REFS.0.to_owned();
    let diverged = "origin/dev and origin/main have diverged, neither holding the other";
    let hint = "(see: git log --oneline --graph refs/remotes/origin/main refs/remotes/origin/dev)";
    let refusal = |reading: &str| {
        failed(format!(
            "{diverged}: {reading} is not read until origin/dev holds origin/main {hint}"
        ))
    };
    let both = [
        "git merge-base --is-ancestor refs/remotes/origin/main refs/remotes/origin/dev",
        "git merge-base --is-ancestor refs/remotes/origin/dev refs/remotes/origin/main",
    ];
    let prefix: Vec<String> = match reads {
        Reads::At { asked, full, .. } => core::iter::once(listed)
            .chain(asked.iter().map(|line| (*line).to_owned()))
            .chain(core::iter::once(format!("git merge-base HEAD {full}")))
            .collect(),
        Reads::Diverged => core::iter::once(listed)
            .chain(both.map(str::to_owned))
            .collect(),
    };
    let then = |next: &[String]| -> Vec<String> { prefix.iter().chain(next).cloned().collect() };
    let crates = format!(
        "cannot list the crates: cannot run `{}`: not in the fixture",
        crate::metadata_command(crate::CargoWorkspace::Root).line()
    );
    let (diff, log) = match reads {
        Reads::At { base, .. } => (
            vec![format!(
                "git diff --no-color --name-only -z --no-renames {base}"
            )],
            vec![format!("git log --format=%H {base}")],
        ),
        Reads::Diverged => (Vec::new(), Vec::new()),
    };
    let mut light = GitAlone::at(clone);
    assert_eq!(
        crate::light::light_selection(&mut light, &mut Vec::new()).map(|_selected| ()),
        match reads {
            Reads::At { .. } => failed(&crates),
            Reads::Diverged => refusal("the changes of the light check"),
        },
        "the light selection"
    );
    assert_eq!(light.ran, then(&diff), "the light selection: {ASKED} first");
    let mut native = GitAlone::at(clone);
    assert_eq!(
        crate::changes::native_parts(&mut native, &mut Vec::new(), "HEAD", "a host")
            .map(|_parts| ()),
        match reads {
            Reads::At { .. } => failed(&crates),
            Reads::Diverged => refusal("the changes of the native check"),
        },
        "the native parts"
    );
    assert_eq!(native.ran, then(&diff), "the native parts: {ASKED} first");
    let mut history = GitAlone::at(clone);
    assert_eq!(
        crate::actions::history(&mut history),
        match reads {
            Reads::At { base, against, .. } => crate::tests::found(
                "the history gate is pinned to commits the integration branch does not hold",
                &crate::tests::PINS
                    .iter()
                    .map(|(name, hash)| {
                        format!(
                            "{name} names {hash}, which is not in the history of {base} \
                             (merge base with {against}): pin a commit the integration branch \
                             holds"
                        )
                    })
                    .collect::<Vec<_>>(),
            ),
            Reads::Diverged => refusal("the commits the history gate is pinned to"),
        },
        "the history gate's pins, none of them in the clone's history"
    );
    assert_eq!(history.ran, then(&log), "the history gate: {ASKED} first");
    let mut spent = GitAlone::at(clone);
    assert_eq!(
        crate::changes::spent_base(&mut spent).map_err(|failure| failure.summary),
        match reads {
            Reads::At { base, against, .. } => Ok(((*base).to_owned(), *against)),
            Reads::Diverged => Err(refusal("the algorithm versions spent")
                .map_err(|failure| failure.summary)
                .expect_err("a refusal")),
        },
        "the versions spent"
    );
    assert_eq!(spent.ran, then(&[]), "the versions spent: {ASKED} first");
}

/// A changelog whose released sections are `released`, below an `[Unreleased]` holding
/// `unreleased`.
fn final_changelog(unreleased: &str, released: &str) -> String {
    format!("# Changelog\n\n## [Unreleased]\n\n{unreleased}{released}")
}

#[test]
fn reads_what_is_final_at_main_where_real_git_has_dev_behind_it() {
    let dir = scratch("dev-behind-main");
    let one = "## [0.1.0] - 2026-12-01\n\n- One.\n";
    let two = "## [0.2.0] - 2026-12-02\n\n- Two.\n\n";
    let (clone, start) = integration_clone(
        &dir,
        &[
            ("CHANGELOG.md", &final_changelog("", one)),
            (crate::CONFORMANCE_RECORD, "{\"osc~\": 1}\n"),
            ("names.rs", "fn on_both() {}\n"),
        ],
    );
    let released = commit_files(
        &clone,
        &[
            ("CHANGELOG.md", &final_changelog("", &format!("{two}{one}"))),
            (crate::CONFORMANCE_RECORD, "{\"osc~\": 2}\n"),
            ("names.rs", "fn on_both() {}\nfn only_on_main() {}\n"),
        ],
        "0.2.0 released on main, dev not yet holding it",
    );
    let _pushed = hermetic_git(&clone, &["push", "--quiet", "origin", "main"]);
    let _branch = hermetic_git(&clone, &["switch", "--quiet", "-c", "work"]);
    let _work = commit_files(&clone, &[], "work on the branch");
    let mut runner = system(clone.clone());
    assert_eq!(
        crate::changes::integration_base(&mut runner, "what is read")
            .map_err(|failure| failure.summary),
        Ok((released.clone(), "origin/main")),
        "dev lags main: read at main, never at dev's older merge base {start}"
    );
    assert_each_reader_reads(
        &clone,
        &Reads::At {
            base: &released,
            against: "origin/main",
            full: "refs/remotes/origin/main",
            asked: &[
                "git merge-base --is-ancestor refs/remotes/origin/main refs/remotes/origin/dev",
                "git merge-base --is-ancestor refs/remotes/origin/dev refs/remotes/origin/main",
            ],
        },
    );
    let edited = final_changelog(
        "",
        &format!("## [0.2.0] - 2026-12-02\n\n- Edited.\n\n{one}"),
    );
    assert_eq!(
        crate::release::released_sections(&mut runner, &edited).map_err(|failure| failure.summary),
        Err(format!(
            "the released changelog sections: CHANGELOG.md:7: the released section [0.2.0] \
             differs from the one at {released} (merge base with origin/main): a released \
             section is never edited: copy it back as {released} holds it (see: git show \
             {released}:CHANGELOG.md)"
        )),
        "the section main released is kept, though dev does not hold it"
    );
    let (spent, _against) = crate::changes::spent_base(&mut runner).expect("a base");
    assert_eq!(
        crate::file_at(&mut runner, &spent, crate::CONFORMANCE_RECORD)
            .map_err(|failure| failure.summary),
        Ok(Some("{\"osc~\": 2}\n".to_owned())),
        "version 2, on main, counts as spent"
    );
    let renamed = final_changelog(
        "### Changed\n\n- **Breaking:** `only_on_main` is renamed.\n\n",
        &format!("{two}{one}"),
    );
    assert_eq!(
        crate::release::breaking_names(&mut runner, &renamed).map_err(|failure| failure.summary),
        Ok(()),
        "a name main released is a name of the last version, though dev lacks it"
    );
}

#[test]
fn refuses_what_is_final_where_real_git_has_dev_diverged_from_main() {
    let dir = scratch("dev-diverged");
    let (clone, _start) = integration_clone(&dir, &[("a.txt", "a\n")]);
    let _on_main = commit_files(&clone, &[("a.txt", "main\n")], "on main only");
    let _pushed_main = hermetic_git(&clone, &["push", "--quiet", "origin", "main"]);
    let _dev = hermetic_git(&clone, &["switch", "--quiet", "-c", "dev", "origin/dev"]);
    let _on_dev = commit_files(&clone, &[("b.txt", "dev\n")], "on dev only");
    let _pushed_dev = hermetic_git(&clone, &["push", "--quiet", "origin", "dev"]);
    let mut runner = system(clone.clone());
    let refused = crate::changes::integration_base(&mut runner, "what is read");
    assert_eq!(
        refused.clone().map(|_base| ()),
        failed(
            "origin/dev and origin/main have diverged, neither holding the other: what is read \
             is not read until origin/dev holds origin/main (see: git log --oneline --graph \
             refs/remotes/origin/main refs/remotes/origin/dev)"
        ),
        "neither holds the other"
    );
    assert_each_reader_reads(&clone, &Reads::Diverged);
    // A branch named like the remote's, which a short name in the hint would show instead.
    let _shadow = hermetic_git(&clone, &["branch", "--quiet", "origin/main", "dev~1"]);
    let summary = refused.expect_err("refused").summary;
    let (_, rest) = summary.split_once(crate::HINT_OPENING).expect("a hint");
    let command = rest.strip_suffix(')').expect("the hint closed");
    for below in hint_directories() {
        let directory = clone.join(&below);
        std::fs::create_dir_all(&directory).expect("a directory of the clone");
        let ran = crate::Runner::run_for_stdout(
            &mut system(directory),
            &crate::Cmd::new("sh", &["-c", command], crate::Dir::Root),
        );
        assert_eq!(
            ran.ended,
            Ok(()),
            "{command} from {below:?}: {}",
            ran.stderr
        );
        let shown: BTreeSet<&str> = ran
            .stdout
            .lines()
            .map(|line| line.trim_start_matches(['*', '|', '/', '\\', ' ']))
            .filter_map(|line| line.split_once(' ').map(|(_, subject)| subject))
            .collect();
        assert_eq!(
            shown,
            BTreeSet::from(["on dev only", "on main only", "the start of main and dev"]),
            "the hint run from {below:?} shows both sides, from the remote's branches: {}",
            ran.stdout
        );
    }
    let _merged = hermetic_git(
        &clone,
        &["merge", "--quiet", "--no-edit", "refs/remotes/origin/main"],
    );
    let held = hermetic_git(&clone, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    let _pushed = hermetic_git(&clone, &["push", "--quiet", "origin", "dev"]);
    assert_eq!(
        crate::changes::integration_base(&mut runner, "what is read")
            .map_err(|failure| failure.summary),
        Ok((held, "origin/dev")),
        "once dev holds main again, read at dev"
    );
}

#[test]
fn reads_the_remote_s_branches_whatever_a_local_branch_or_tag_of_their_name_says() {
    // A local branch named `origin/dev` (`git checkout -b origin/dev`, a slip) wins over the
    // remote's branch for a short name, and a tag `main` over the branch: git only warns.
    let dir = scratch("integration-shadowed");
    let (clone, start) = integration_clone(&dir, &[("a.txt", "a\n")]);
    let _dev = hermetic_git(
        &clone,
        &["switch", "--quiet", "-c", "dev", "refs/remotes/origin/dev"],
    );
    let on_dev = commit_files(&clone, &[("b.txt", "dev\n")], "on dev, ahead of main");
    let _pushed_dev = hermetic_git(&clone, &["push", "--quiet", "origin", "dev"]);
    let _work = hermetic_git(&clone, &["switch", "--quiet", "-c", "work"]);
    let _shadow = hermetic_git(&clone, &["branch", "--quiet", "origin/dev", &start]);
    let mut runner = system(clone.clone());
    assert_eq!(
        crate::changes::integration_base(&mut runner, "what is read")
            .map_err(|failure| failure.summary),
        Ok((on_dev, "origin/dev")),
        "the remote's dev, never a local branch named origin/dev at {start}"
    );
    let _main = hermetic_git(&clone, &["switch", "--quiet", "main"]);
    let on_main = commit_files(&clone, &[("c.txt", "main\n")], "on main, in this clone");
    let _tag = hermetic_git(&clone, &["tag", "main", &start]);
    let _branch = hermetic_git(&clone, &["switch", "--quiet", "-c", "local"]);
    let _forgotten = hermetic_git(&clone, &["remote", "remove", "origin"]);
    let _no_shadow = hermetic_git(&clone, &["branch", "--quiet", "-D", "origin/dev"]);
    assert_eq!(
        crate::changes::integration_base(&mut runner, "what is read")
            .map_err(|failure| failure.summary),
        Ok((on_main, "main")),
        "this clone's main, never a tag named main at {start}"
    );
}

#[test]
fn measures_the_changes_against_the_remote_s_branches_whatever_a_local_branch_or_tag_says() {
    // The default check's mutation base, as the integration base above: a local branch named
    // `origin/dev` and a tag `main` win over the branches for a short name, git only warning.
    let dir = scratch("mutation-shadowed");
    let (clone, start) = integration_clone(&dir, &[("a.txt", "a\n")]);
    let _dev = hermetic_git(
        &clone,
        &["switch", "--quiet", "-c", "dev", "refs/remotes/origin/dev"],
    );
    let on_dev = commit_files(&clone, &[("b.txt", "dev\n")], "on dev, ahead of main");
    let _pushed_dev = hermetic_git(&clone, &["push", "--quiet", "origin", "dev"]);
    let _work = hermetic_git(&clone, &["switch", "--quiet", "-c", "work"]);
    let _shadow = hermetic_git(&clone, &["branch", "--quiet", "origin/dev", &start]);
    let mut runner = system(clone.clone());
    assert_eq!(
        crate::changes::mutation_base(&mut runner).map_err(|failure| failure.summary),
        Ok((on_dev, "origin/dev")),
        "the remote's dev, never a local branch named origin/dev at {start}"
    );
    let _main = hermetic_git(&clone, &["switch", "--quiet", "main"]);
    let on_main = commit_files(&clone, &[("c.txt", "main\n")], "on main, in this clone");
    let _tag = hermetic_git(&clone, &["tag", "main", &start]);
    let _branch = hermetic_git(&clone, &["switch", "--quiet", "-c", "local"]);
    let _forgotten = hermetic_git(&clone, &["remote", "remove", "origin"]);
    let _no_shadow = hermetic_git(&clone, &["branch", "--quiet", "-D", "origin/dev"]);
    assert_eq!(
        crate::changes::mutation_base(&mut runner).map_err(|failure| failure.summary),
        Ok((on_main, "main")),
        "this clone's main, never a tag named main at {start}"
    );
}

#[test]
fn refuses_a_mutation_base_that_exists_but_shares_no_history_with_head() {
    // The remote's dev rewritten to a history of its own: it exists, so the changes are
    // measured against it or refused, never measured against origin/main in its place.
    let dir = scratch("mutation-unrelated");
    let (clone, _start) = integration_clone(&dir, &[("a.txt", "a\n")]);
    let _orphan = hermetic_git(&clone, &["switch", "--quiet", "--orphan", "other"]);
    let _other = commit_files(&clone, &[("o.txt", "other\n")], "a history of its own");
    let _pushed = hermetic_git(
        &clone,
        &["push", "--quiet", "--force", "origin", "other:dev"],
    );
    let _fetched = hermetic_git(&clone, &["fetch", "--quiet", "origin"]);
    let _work = hermetic_git(&clone, &["switch", "--quiet", "-c", "work", "main"]);
    let asked = ["merge-base", "HEAD", "refs/remotes/origin/dev"];
    let (code, said) = crate::tests::hermetic_git_refusal(&clone, &asked);
    assert_eq!(
        said, "",
        "git says nothing when two histories share no commit"
    );
    let mut runner = system(clone);
    assert_eq!(
        crate::changes::mutation_base(&mut runner).map_err(|failure| failure.summary),
        Err(format!(
            "no merge base of HEAD with origin/dev, which exists, to measure the changes \
             against: `git {}` exited with code {code}",
            asked.join(" ")
        )),
        "refused: an existing base is never passed over for origin/main"
    );
}

#[test]
fn refuses_a_branch_of_the_remote_whose_commit_is_missing() {
    let dir = scratch("integration-broken");
    let (clone, _start) = integration_clone(&dir, &[("a.txt", "a\n")]);
    let _packed = hermetic_git(&clone, &["pack-refs", "--all"]);
    let _gone = hermetic_git(&clone, &["update-ref", "-d", "refs/remotes/origin/dev"]);
    let loose = clone.join(".git/refs/remotes/origin/dev");
    std::fs::create_dir_all(loose.parent().expect("its directory")).expect("the refs' directory");
    std::fs::write(&loose, format!("{}1\n", "0".repeat(39))).expect("a ref to no commit");
    let asked = [
        "merge-base",
        "--is-ancestor",
        "refs/remotes/origin/main",
        "refs/remotes/origin/dev",
    ];
    let (code, said) = crate::tests::hermetic_git_refusal(&clone, &asked);
    let mut runner = system(clone);
    assert_eq!(
        crate::changes::integration_base(&mut runner, "what is read").map(|_base| ()),
        failed(format!(
            "cannot tell whether origin/dev holds origin/main, to read what is read: `git {}` \
             exited with code {code}: {said}",
            asked.join(" ")
        )),
        "listed, so refused: never read as absent, which would fall back to origin/main"
    );
}

/// The command reading the tree of the proven commit.
fn proven_tree_command() -> String {
    format!(
        "capture git rev-parse --verify --quiet {}^{{tree}}",
        PROVEN[0]
    )
}

/// Cargo metadata where the render hash depends on the engine core when `linked`, and on
/// no crate of the workspace otherwise; the boxes always depend on the engine core.
fn closure_metadata(linked: bool) -> String {
    let hash = if linked {
        r#"[{"name":"audio-core","kind":null,"path":"/r/crates/audio-core"},{"name":"sha2","kind":null}]"#
    } else {
        r#"[{"name":"sha2","kind":null}]"#
    };
    format!(
        r#"{{"workspace_root":"/r","packages":[{{"name":"audio-hash","dependencies":{hash}}},{{"name":"audio-boxes","dependencies":[{{"name":"audio-core","kind":null,"path":"/r/crates/audio-core"}},{{"name":"audio-testkit","kind":"dev","path":"/r/crates/audio-testkit"}}]}},{{"name":"audio-core","dependencies":[]}},{{"name":"serde","dependencies":[]}}]}}"#
    )
}

/// A passing fake whose base is [`PROVEN`]'s, holding `record` as its proof record, the
/// tree of the proven commit, `since_commit` as the changes since it, no untracked file,
/// [`since_base`] as the changes since the base, and [`closure_metadata`] unlinked.
fn proven_fake(record: &crate::ProofRecord, since_commit: &str) -> Fake {
    let mut fake = passing();
    for (key, value) in [
        (record_path(PROVEN[2]), record.text()),
        (proven_tree_command(), format!("{}\n", PROVEN[1])),
        (diff_since(PROVEN[0]), since_commit.to_owned()),
        (diff_since(PROVEN[2]), since_base()),
        (UNTRACKED.to_owned(), String::new()),
        (
            format!("capture {}", MERGE_BASE.0),
            format!("{}\n", PROVEN[2]),
        ),
        (
            format!(
                "capture {}",
                crate::metadata_command(crate::CargoWorkspace::Root).line()
            ),
            closure_metadata(false),
        ),
    ] {
        drop(fake.files.insert(key, value));
    }
    fake
}

/// What the default check says of a crate a record still proves.
fn proven_line(name: &str) -> String {
    format!(
        "  {name}: proven by an earlier check at {}, unchanged since\n",
        PROVEN[0]
    )
}

#[test]
fn skips_only_the_crates_a_valid_proof_record_still_proves() {
    let plan = one_line_change("crates/audio-core/src/plan.rs");
    let mut fake = proven_fake(&proof_record(PROVEN[2]), &plan);
    let said = mutate_changes(&mut fake);
    assert_eq!(
        fake.files.get(CHANGES_DIFF).cloned(),
        Some(plan.clone()),
        "the changes since the base of the crate changed since the record; the render hash, \
         unchanged since and depending on nothing changed, left out"
    );
    assert!(
        said.contains(&format!(
            "  the changes since {} (merge base with @{{upstream}})\n",
            PROVEN[2]
        )) && said.contains(&proven_line("audio-hash"))
            && !said.contains(&proven_line("audio-core")),
        "said: {said}"
    );
    assert_eq!(
        fake.files.get(MEASURED_BASE).cloned(),
        Some(format!("{}\n", PROVEN[2])),
        "the base noted for the record of this run"
    );
    let mut linked = proven_fake(&proof_record(PROVEN[2]), &plan);
    drop(linked.files.insert(
        format!(
            "capture {}",
            crate::metadata_command(crate::CargoWorkspace::Root).line()
        ),
        closure_metadata(true),
    ));
    let linked_said = mutate_changes(&mut linked);
    assert_eq!(
        linked.files.get(CHANGES_DIFF).cloned(),
        Some(since_base()),
        "a crate whose dependency changed since the record is mutated as without it"
    );
    assert!(
        !linked_said.contains("proven by an earlier check"),
        "linked_said: {linked_said}"
    );
    // A line changed since the base, its neighbor since the record: the crate's changes
    // since the base are mutated whole, not only what changed since the record.
    let mut neighbor = proven_fake(&proof_record(PROVEN[2]), &plan);
    let two = "diff --git a/crates/audio-core/src/plan.rs b/crates/audio-core/src/plan.rs\n--- a/crates/audio-core/src/plan.rs\n+++ b/crates/audio-core/src/plan.rs\n@@ -1 +1 @@\n-a\n+b\n@@ -9 +9 @@\n-c\n+d\n";
    drop(neighbor.files.insert(diff_since(PROVEN[2]), two.to_owned()));
    let _said = mutate_changes(&mut neighbor);
    assert_eq!(
        neighbor.files.get(CHANGES_DIFF).map(String::as_str),
        Some(two),
        "every change of the crate since the base"
    );
}

#[test]
fn mutates_nothing_when_every_change_is_proven() {
    for since_commit in [
        String::new(),
        one_line_change("apps/roadmap/board.json"),
        one_line_change("crates/audio-cli/src/lib.rs"),
    ] {
        let mut fake = proven_fake(&proof_record(PROVEN[2]), &since_commit);
        drop(fake.files.remove(UNVIABLE_REPORT));
        let said = mutate_changes(&mut fake);
        assert!(
            said.contains(&proven_line("audio-core"))
                && said.contains(&proven_line("audio-hash"))
                && said.contains(
                    "  no Rust file changed outside the crates proven: no mutant to test\n"
                ),
            "{since_commit}: said: {said}"
        );
        assert!(
            !fake
                .ran
                .iter()
                .any(|line| line.starts_with("cargo mutants")),
            "{since_commit}: nothing mutated"
        );
    }
}

#[test]
fn widens_a_crate_that_changed_since_the_record_as_without_it() {
    // Test code changed since the base, before the record: proven, not widened again.
    let mut before = proven_fake(&proof_record(PROVEN[2]), "");
    drop(before.files.insert(
        diff_since(PROVEN[2]),
        format!(
            "{}{}",
            since_base(),
            one_line_change("crates/audio-hash/tests/vectors.rs")
        ),
    ));
    let said = mutate_changes(&mut before);
    assert!(
        !said.contains("the integration tests of audio-hash changed"),
        "said: {said}"
    );
    // The same, with the render hash changed since the record: widened whole.
    let mut after = proven_fake(
        &proof_record(PROVEN[2]),
        &one_line_change("crates/audio-hash/src/lib.rs"),
    );
    drop(after.files.insert(
        diff_since(PROVEN[2]),
        format!(
            "{}{}",
            since_base(),
            one_line_change("crates/audio-hash/tests/vectors.rs")
        ),
    ));
    drop(after.files.insert(
        "crates/audio-hash/src/lib.rs".to_owned(),
        "fn h() {}\n".to_owned(),
    ));
    let after_said = mutate_changes(&mut after);
    assert!(
        after_said.contains(
            "  the integration tests of audio-hash changed: every mutant of audio-hash\n"
        ) && after_said.contains(&proven_line("audio-core")),
        "after_said: {after_said}"
    );
    assert_eq!(
        after.files.get(CHANGES_DIFF).cloned(),
        Some(crate::new_file_diff(
            "crates/audio-hash/src/lib.rs",
            "fn h() {}\n"
        )),
        "the render hash widened, its source once and whole, the engine core left out"
    );
    // Its test data changed since the record, or an untracked file under it appeared.
    let mut data = proven_fake(
        &proof_record(PROVEN[2]),
        &one_line_change("spec/render-hash-vectors.json"),
    );
    assert!(
        !mutate_changes(&mut data).contains(&proven_line("audio-hash")),
        "test data changed since the record"
    );
    let mut untracked = proven_fake(&proof_record(PROVEN[2]), "");
    drop(untracked.files.insert(
        UNTRACKED.to_owned(),
        "conformance/new.json\0crates/audio-hash/notes.txt\0".to_owned(),
    ));
    let untracked_said = mutate_changes(&mut untracked);
    assert!(
        !untracked_said.contains(&proven_line("audio-hash"))
            && untracked_said.contains(&proven_line("audio-core")),
        "an untracked file in a crate: untracked_said: {untracked_said}"
    );
}

#[test]
fn mutates_every_crate_not_proven_whole_when_what_every_test_uses_changed() {
    // What every test depends on changed since the base, before the record: every crate
    // not proven, whole; the proven ones left out.
    let mut everything = proven_fake(
        &proof_record(PROVEN[2]),
        &one_line_change("crates/audio-hash/src/lib.rs"),
    );
    drop(everything.files.insert(
        diff_since(PROVEN[2]),
        format!("{}{}", since_base(), one_line_change("Cargo.lock")),
    ));
    drop(everything.files.insert(
        "crates/audio-hash/src/lib.rs".to_owned(),
        "fn h() {}\n".to_owned(),
    ));
    drop(everything.files.insert(
        "crates/audio-core/src/plan.rs".to_owned(),
        "fn p() {}\n".to_owned(),
    ));
    let everything_said = mutate_changes(&mut everything);
    let diff = everything
        .files
        .get(CHANGES_DIFF)
        .cloned()
        .unwrap_or_default();
    let proven: String = [
        "audio-core",
        "audio-boxes",
        "audio-patch",
        "audio-host",
        "visual-core",
        "visual-boxes",
        "visual-hash",
        "visual-testkit",
        "visual-cli",
        "visual-host",
        "visual-gpu",
        "visual-wasm",
        "alloc-counter",
        "fpenv",
        "audio-battery",
        "audio-testkit",
        "audio-cli",
        "audio-wasm",
        "coordinator",
        "web-page",
        "wgsl-test",
        "xtask",
    ]
    .iter()
    .map(|name| proven_line(name))
    .collect();
    assert_eq!(
        everything_said,
        format!(
            "▶ [1/2] Rust mutation testing of the changes\n  the changes since {} (merge base \
             with @{{upstream}})\n  Cargo.lock changed and cannot be narrowed (cannot read Cargo.lock at \
             the merge base {}: `git ls-tree --name-only {} -- Cargo.lock` exited with code 1: \
             failed): every Rust mutant but the crates proven below\n{proven}  test order: no \
             suggestion, cannot read mutants.out/log/baseline.log: missing\n  done in 1.5 s\n▶ [2/2] Rust unviable mutants reviewed\n  done in \
             1.5 s\n✔ all 2 checks passed in 3.0 s\n",
            PROVEN[2], PROVEN[2], PROVEN[2]
        ),
        "every crate proven named, the render hash mutated whole"
    );
    assert_eq!(
        diff,
        crate::new_file_diff("crates/audio-hash/src/lib.rs", "fn h() {}\n"),
        "every crate is tested whole or proven: git keeps only the Rust files no crate holds"
    );
}

#[test]
fn names_each_proven_crate_the_check_would_otherwise_have_tested() {
    // The shared test crate changed since the base, before the record: the boxes, which
    // only it widens, are proven, and said so; the render hash, out of scope, is not named.
    let mut fake = proven_fake(&proof_record(PROVEN[2]), "");
    drop(fake.files.insert(
        diff_since(PROVEN[2]),
        one_line_change("crates/audio-testkit/src/lib.rs"),
    ));
    drop(fake.files.remove(UNVIABLE_REPORT));
    let said = mutate_changes(&mut fake);
    assert_eq!(
        said,
        format!(
            "▶ [1/2] Rust mutation testing of the changes\n  the changes since {} (merge base \
             with @{{upstream}})\n{}{}  no Rust file changed outside the crates proven: no mutant to test\n  done in \
             1.5 s\n▶ [2/2] Rust unviable mutants reviewed\n  done in 1.5 s\n✔ all 2 checks \
             passed in 3.0 s\n",
            PROVEN[2],
            proven_line("audio-boxes"),
            proven_line("audio-testkit")
        ),
        "the crates in scope only through the widening are named"
    );
}

#[test]
fn reuses_no_record_of_a_crate_whose_quoted_path_changed() {
    let mut fake = proven_fake(&proof_record(PROVEN[2]), "");
    drop(fake.files.insert(
        format!(
            "capture git diff --no-color --name-only -z --no-renames {}",
            PROVEN[0]
        ),
        "crates/audio-hash/tests/caf\u{e9}.json\0".to_owned(),
    ));
    let said = mutate_changes(&mut fake);
    assert!(
        !said.contains(&proven_line("audio-hash")) && said.contains(&proven_line("audio-core")),
        "a path git would quote is a change of its crate: {said}"
    );
}

#[test]
fn ignores_a_proof_record_it_cannot_trust() {
    let other = |edit: &dyn Fn(&mut crate::ProofRecord)| {
        let mut record = proof_record(PROVEN[2]);
        edit(&mut record);
        proven_fake(&record, "")
    };
    ignored(
        &mut other(&|record| record.base = "4".repeat(40)),
        &format!("it is of the base {}", "4".repeat(40)),
    );
    ignored(
        &mut other(&|record| record.tools.mutants = "cargo-mutants 27.0.0".to_owned()),
        "it was made with the cargo-mutants cargo-mutants 27.0.0, not cargo-mutants 27.1.0",
    );
    ignored(
        &mut other(&|record| record.tools.toolchain = "1.98.0".to_owned()),
        "it was made with the toolchain 1.98.0, not 1.99.1",
    );
    ignored(
        &mut other(&|record| record.tools.host = "x86_64-apple-darwin".to_owned()),
        "it was made with the host x86_64-apple-darwin, not aarch64-apple-darwin",
    );
    let mut gone = proven_fake(&proof_record(PROVEN[2]), "");
    drop(gone.files.remove(&proven_tree_command()));
    ignored(
        &mut gone,
        &format!(
            "git cannot find the tree of its commit {0}: `git rev-parse --verify --quiet {0}^{{tree}}` exited with code 1: failed",
            PROVEN[0]
        ),
    );
    let mut retreed = proven_fake(&proof_record(PROVEN[2]), "");
    drop(
        retreed
            .files
            .insert(proven_tree_command(), format!("{}\n", PROVEN[2])),
    );
    ignored(
        &mut retreed,
        &format!("git has no commit {} of tree {}", PROVEN[0], PROVEN[1]),
    );
    let mut malformed = proven_fake(&proof_record(PROVEN[2]), "");
    drop(
        malformed
            .files
            .insert(record_path(PROVEN[2]), "nonsense\n".to_owned()),
    );
    ignored(
        &mut malformed,
        "its first line is not `poyetik rust-mutants-proven 6`",
    );
    let mut unreadable = proven_fake(&proof_record(PROVEN[2]), "");
    unreadable.broken = Some(format!("read {}", record_path(PROVEN[2])));
    ignored(&mut unreadable, "cannot read it: not UTF-8");
    let mut no_tools = proven_fake(&proof_record(PROVEN[2]), "");
    no_tools.broken = Some("cargo mutants --version".to_owned());
    ignored(
        &mut no_tools,
        "cannot read the version of cargo-mutants: cannot run `cargo mutants --version`: not found",
    );
    let mut no_host = proven_fake(&proof_record(PROVEN[2]), "");
    no_host.broken = Some("rustc -vV".to_owned());
    ignored(
        &mut no_host,
        "cannot read the host of rustc: cannot run `rustc -vV`: not found",
    );
    let mut hostless = proven_fake(&proof_record(PROVEN[2]), "");
    drop(hostless.files.insert(
        format!("capture {}", HOST.0),
        "rustc 1.99.1\nhost: \n".to_owned(),
    ));
    ignored(&mut hostless, "`rustc -vV` names no host");
    let mut absent = proven_fake(&proof_record(PROVEN[2]), "");
    drop(absent.files.remove(&record_path(PROVEN[2])));
    assert!(
        !mutate_changes(&mut absent).contains("proof record"),
        "no record: nothing to say"
    );
}

#[test]
fn ignores_a_proof_record_when_its_rules_or_shared_inputs_changed() {
    for (path, what, tracked) in [
        ("crates/xtask/src/lib.rs", "the mutation rules", true),
        ("mutants-unviable.txt", "the mutation rules", true),
        (".cargo/config.toml", "the mutation rules", true),
        (".cargo/mutants.toml", "the mutation rules", false),
        (
            "Cargo.lock",
            "and cannot be narrowed (cannot read Cargo.lock at the merge base \
             1111111111111111111111111111111111111111: `git ls-tree --name-only \
             1111111111111111111111111111111111111111 -- Cargo.lock` exited with code 1: failed), what \
             every test depends on",
            true,
        ),
        ("rust-toolchain.toml", "what every test depends on", true),
        // Finding R-2 of the mini review of the eighth: its name said escaped.
        (
            "a\u{1b}/rust-toolchain.toml",
            "what every test depends on",
            true,
        ),
        (
            "Cargo.toml",
            "and cannot be narrowed (cannot read Cargo.toml at the merge base \
             1111111111111111111111111111111111111111: `git ls-tree --name-only \
             1111111111111111111111111111111111111111 -- Cargo.toml` exited with code 1: failed), what \
             every test depends on",
            true,
        ),
    ] {
        let mut fake = if tracked {
            proven_fake(&proof_record(PROVEN[2]), &one_line_change(path))
        } else {
            let mut untracked = proven_fake(&proof_record(PROVEN[2]), "");
            drop(
                untracked
                    .files
                    .insert(UNTRACKED.to_owned(), format!("{path}\0")),
            );
            untracked
        };
        let said = mutate_changes(&mut fake);
        let comma = if what.starts_with("and ") { " " } else { ", " };
        assert!(
            said.contains(&format!(
                "  ignored the mutation proof record of {}: {} changed since{comma}{what}\n",
                PROVEN[0],
                path.replace('\u{1b}', "\\u{1b}")
            )) && !said.contains("proven by an earlier check"),
            "{path}: said: {said}"
        );
        assert_eq!(
            fake.files.get(CHANGES_DIFF).cloned(),
            Some(since_base()),
            "{path}: as without a record"
        );
    }
    let mut tests = proven_fake(
        &proof_record(PROVEN[2]),
        &one_line_change("crates/xtask/src/lib_tests.rs"),
    );
    let said = mutate_changes(&mut tests);
    assert!(
        !said.contains("ignored the mutation proof record")
            && said.contains(&proven_line("audio-core")),
        "xtask's tests are not its rules: said: {said}"
    );
}

#[test]
fn falls_back_without_a_common_directory() {
    let mut fake = proven_fake(&proof_record(PROVEN[2]), "");
    drop(fake.files.remove(&format!("capture {}", COMMON_DIR.0)));
    let said = mutate_changes(&mut fake);
    assert!(
        said.contains(
            "  no mutation proof record: cannot find git's common directory: `git rev-parse --git-common-dir` exited with code 1: failed\n"
        ),
        "said: {said}"
    );
    assert_eq!(
        fake.files.get(CHANGES_DIFF).cloned(),
        Some(since_base()),
        "the diff since the base"
    );
    let mut unwritable = passing();
    unwritable.broken = Some(format!("write {MEASURED_BASE}"));
    assert_eq!(
        run_steps(
            &rust_mutation_of_changes(),
            &mut unwritable,
            &mut Vec::new()
        ),
        failed(format!(
            "Rust mutation testing of the changes: cannot write {MEASURED_BASE}: read-only"
        )),
        "the base measured cannot be noted"
    );
    for (broken, expected) in [
        (
            UNTRACKED
                .strip_prefix("capture ")
                .unwrap_or_default()
                .to_owned(),
            "cannot list the untracked files: cannot run `git ls-files -z --others --exclude-standard`: not found",
        ),
        (
            crate::metadata_command(crate::CargoWorkspace::Root).line(),
            "cannot list the crates: cannot run `cargo metadata --format-version 1 --no-deps \
             --locked`: not found",
        ),
    ] {
        let mut broken_fake = proven_fake(&proof_record(PROVEN[2]), "");
        broken_fake.broken = Some(broken.clone());
        assert_eq!(
            run_steps(
                &rust_mutation_of_changes(),
                &mut broken_fake,
                &mut Vec::new()
            ),
            failed(format!("Rust mutation testing of the changes: {expected}")),
            "{broken}: the record cannot be weighed"
        );
    }
    let mut invalid = proven_fake(&proof_record(PROVEN[2]), "");
    drop(invalid.files.insert(
        format!(
            "capture {}",
            crate::metadata_command(crate::CargoWorkspace::Root).line()
        ),
        "{}".to_owned(),
    ));
    assert_eq!(
        run_steps(&rust_mutation_of_changes(), &mut invalid, &mut Vec::new()),
        failed("Rust mutation testing of the changes: cargo metadata lists no packages"),
        "metadata without packages"
    );
}

/// The names of `crates`, sorted.
fn sorted_names(crates: &[&RustCrate]) -> Vec<&'static str> {
    let mut names: Vec<&'static str> = crates.iter().map(|krate| krate.name).collect();
    names.sort_unstable();
    names
}

#[test]
fn reads_the_crates_each_crate_compiles_for_its_tests() {
    let closures = crate::changes::crate_closures(&closure_metadata(true)).expect("valid metadata");
    let names = |name: &str| -> Vec<&str> {
        closures
            .get(name)
            .map(|closure| sorted_names(closure))
            .unwrap_or_default()
    };
    assert_eq!(
        names("audio-boxes"),
        ["audio-boxes", "audio-core", "audio-testkit"],
        "its dependencies of every kind, and itself"
    );
    assert_eq!(names("audio-hash"), ["audio-core", "audio-hash"], "linked");
    assert_eq!(
        names("xtask"),
        ["xtask"],
        "a crate the metadata does not list"
    );
    let deep = r#"{"workspace_root":"/r","packages":[{"name":"audio-cli","dependencies":[{"name":"audio-hash","path":"/r/crates/audio-hash"}]},{"name":"audio-hash","dependencies":[{"name":"audio-core","path":"/r/crates/audio-core"},{"name":"other","path":"/r/crates/other"},{"name":"audio-patch","path":"/r/vendor/crates/audio-patch"}]}]}"#;
    let deep_closures = crate::changes::crate_closures(deep).expect("valid metadata");
    assert_eq!(
        deep_closures
            .get("audio-cli")
            .map(|closure| sorted_names(closure)),
        Some(vec!["audio-cli", "audio-core", "audio-hash"]),
        "at any depth, crates outside the workspace apart, one named like a crate elsewhere \
         included"
    );
    assert_eq!(
        crate::changes::crate_closures(r#"{"workspace_root":"/r","packages":[{"name":"audio-hash","dependencies":[{"path":"/r/crates/audio-core"}]}]}"#).map_err(|failure| failure.summary), Err("cargo metadata lists a dependency without a name".to_owned()), "a dependency without a name");
    assert_eq!(
        crate::changes::crate_closures("not json").map_err(|failure| failure.summary),
        Err("invalid cargo metadata: expected ident at line 1 column 2".to_owned()),
        "not JSON"
    );
}

#[test]
fn reads_the_crates_real_cargo_metadata_lists() {
    let (metadata, _) = fixture_metadata();
    let closures = crate::changes::crate_closures(&metadata).expect("valid metadata");
    let of = |name: &str| closures.get(name).map(|closure| sorted_names(closure));
    assert_eq!(
        of("audio-boxes"),
        Some(vec![
            "alloc-counter",
            "audio-battery",
            "audio-boxes",
            "audio-cli",
            "audio-core",
            "audio-testkit",
            "visual-core"
        ]),
        "normal and development dependencies, at any depth"
    );
    assert_eq!(
        of("audio-core"),
        Some(vec![
            "alloc-counter",
            "audio-battery",
            "audio-core",
            "audio-testkit",
            "visual-core"
        ]),
        "a development dependency's own"
    );
    assert_eq!(
        of("fpenv"),
        Some(vec!["fpenv"]),
        "a crate with no dependency"
    );
    assert_eq!(
        of("xtask"),
        Some(vec!["xtask"]),
        "a crate the metadata does not list"
    );
}

#[test]
fn widens_each_kind_of_shared_input_as_far_as_it_reaches() {
    use crate::changes::Widening;
    for (path, expected) in [
        ("Cargo.toml", Some(Widening::Workspace)),
        ("rust-toolchain.toml", Some(Widening::Everything)),
        (".cargo/config.toml", Some(Widening::Everything)),
        ("crates/audio-core/.cargo/config.toml", None),
        ("Cargo.lock", Some(Widening::Lock)),
        (
            "crates/audio-core/Cargo.toml",
            Some(Widening::Manifest("audio-core")),
        ),
        (
            "bindings/audio-wasm/Cargo.toml",
            Some(Widening::Manifest("audio-wasm")),
        ),
        (
            "crates/audio-testkit/Cargo.toml",
            Some(Widening::Manifest("audio-testkit")),
        ),
        (
            "crates/audio-testkit/src/lib.rs",
            Some(Widening::SharedTests("audio-testkit")),
        ),
        (
            "crates/alloc-counter/src/lib.rs",
            Some(Widening::SharedTests("alloc-counter")),
        ),
        ("tooling/x/Cargo.toml", Some(Widening::Everything)),
        ("doc/Cargo.lock", Some(Widening::Everything)),
        // The WGSL tools workspace's own Cargo files, at its root, below none of its crates.
        ("tooling/wgsl/Cargo.lock", Some(Widening::Everything)),
        ("tooling/wgsl/Cargo.toml", Some(Widening::Everything)),
        (
            "tooling/wgsl/wgsl-test/Cargo.toml",
            Some(Widening::Manifest("wgsl-test")),
        ),
        // The WGSL tools' vendored copy, below none of their crates, its manifest and its
        // code alike: the crates of the workspace that patches it in.
        (
            "tooling/wgsl/vendor/wgpu-hal/src/metal/mod.rs",
            Some(Widening::Vendored(crate::ApartWorkspace::Wgsl)),
        ),
        (
            "tooling/wgsl/vendor/wgpu-hal/Cargo.toml",
            Some(Widening::Vendored(crate::ApartWorkspace::Wgsl)),
        ),
        // A file beside it, of no copy, a sibling its name extends, and the GPU renderer's
        // copy, a file of its crate.
        ("tooling/wgsl/vendor/README.md", None),
        ("tooling/wgsl/vendor/wgpu-hal-x/src/lib.rs", None),
        ("crates/visual-gpu/vendor/wgpu-hal/src/metal/mod.rs", None),
        ("apps/a/rust-toolchain.toml", Some(Widening::Everything)),
        ("crates/xtask/tests/fixtures/workspace/Cargo.toml", None),
        (
            "crates/xtask/tests/fixtures/workspace/crates/audio-core/Cargo.toml",
            None,
        ),
        ("crates/audio-core/src/Cargo.lock", None),
        ("crates/audio-core/src/lib.rs", None),
        ("Cargo.toml.orig", None),
        ("crates/audio-testkits/a.rs", None),
        ("doc/crates/audio-testkit/a.rs", None),
    ] {
        assert_eq!(crate::changes::widening(path), expected, "{path}");
    }
}

#[test]
fn reaches_the_crates_of_the_workspace_whose_vendored_copy_changed() {
    let builds = crate::changes::crate_builds(DECLARING_METADATA).expect("valid metadata");
    let path = "tooling/wgsl/vendor/wgpu-hal/src/metal/mod.rs";
    // A widening of this kind reads nothing: a runner that answers nothing.
    let mut fake = Fake::default();
    assert_eq!(
        crate::changes::reach(&mut fake, "base", [path], &builds),
        crate::changes::Reach::Crates(alloc::collections::BTreeMap::from([(
            "wgsl-test",
            path.to_owned()
        )])),
        "the WGSL tools' crates, and none of another workspace"
    );
}

/// A registry package of a lock file: name, version, checksum, dependencies.
type Registered<'text> = (&'text str, &'text str, &'text str, &'text [&'text str]);

/// The crates of [`crate::RUST_CRATES`] in the root's workspace, the only ones its lock file
/// holds.
fn root_crates() -> impl Iterator<Item = &'static RustCrate> {
    crate::RUST_CRATES
        .iter()
        .filter(|krate| krate.workspace == crate::CargoWorkspace::Root)
}

/// A lock file as Cargo writes the root's: every crate of the root's workspace at 0.1.0, with
/// the dependencies `workspace` gives it (none for the others), then the `registry` packages;
/// no crate of another workspace, which has a lock file of its own.
fn lock_text(workspace: &[(&str, &[&str])], registry: &[Registered<'_>]) -> String {
    let dependencies = |names: &[&str]| {
        if names.is_empty() {
            String::new()
        } else {
            let mut list = "dependencies = [\n".to_owned();
            for name in names {
                list.push_str(" \"");
                list.push_str(name);
                list.push_str("\",\n");
            }
            list.push_str("]\n");
            list
        }
    };
    let mut text = "# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\nversion = 4\n".to_owned();
    for krate in root_crates() {
        let names = workspace
            .iter()
            .find(|(name, _)| *name == krate.name)
            .map_or(&[][..], |(_, names)| *names);
        let _written = write!(
            text,
            "\n[[package]]\nname = \"{}\"\nversion = \"0.1.0\"\n{}",
            krate.name,
            dependencies(names)
        );
    }
    for (name, version, checksum, names) in registry {
        let _written = write!(
            text,
            "\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"{checksum}\"\n{}",
            dependencies(names)
        );
    }
    text
}

/// What the workspace of the lock tests depends on.
const LOCKED_WORKSPACE: [(&str, &[&str]); 4] = [
    ("audio-core", &["libm"]),
    ("audio-boxes", &["audio-core"]),
    ("audio-testkit", &["audio-core", "proptest"]),
    ("xtask", &["serde_json"]),
];

/// The registry packages of the lock tests.
const LOCKED_REGISTRY: [Registered<'static>; 5] = [
    ("libm", "0.2.16", "c1", &[]),
    ("proptest", "1.0.0", "c2", &["rand"]),
    ("rand", "0.8.0", "c3", &[]),
    ("serde_json", "1.0.0", "c4", &["itoa"]),
    ("itoa", "1.0.0", "c5", &[]),
];

/// The crates [`crate::changes::lock_widened`] finds between the lock of the tests and the one with
/// `registry` instead.
fn widened_by(registry: &[Registered<'_>]) -> Result<Vec<&'static str>, String> {
    crate::changes::lock_widened(
        &lock_text(&LOCKED_WORKSPACE, &LOCKED_REGISTRY),
        &lock_text(&LOCKED_WORKSPACE, registry),
    )
    .map(|crates| crates.into_iter().collect())
}

#[test]
fn widens_to_the_crates_whose_build_reaches_a_changed_lock_entry() {
    let mut registry = LOCKED_REGISTRY.to_vec();
    assert_eq!(widened_by(&registry), Ok(Vec::new()), "nothing changed");
    registry[0] = ("libm", "0.2.16", "c9", &[]);
    assert_eq!(
        widened_by(&registry),
        Ok(vec!["audio-boxes", "audio-core", "audio-testkit"]),
        "a checksum: every crate reaching it, however deep"
    );
    let mut registry2 = LOCKED_REGISTRY.to_vec();
    registry2[4] = ("itoa", "1.0.1", "c5", &[]);
    assert_eq!(
        widened_by(&registry2),
        Ok(vec!["xtask"]),
        "a version, reached through another package"
    );
    let mut registry3 = LOCKED_REGISTRY.to_vec();
    registry3[1] = ("proptest", "1.0.0", "c2", &[]);
    let _removed = registry3.remove(2);
    assert_eq!(
        widened_by(&registry3),
        Ok(vec!["audio-testkit"]),
        "a package removed: the one that reached it changed"
    );
    let mut registry4 = LOCKED_REGISTRY.to_vec();
    registry4.push(("unused", "1.0.0", "c6", &[]));
    assert_eq!(
        widened_by(&registry4),
        Ok(Vec::new()),
        "a package no crate reaches"
    );
    let workspace = [
        ("audio-core", &["libm"][..]),
        ("audio-boxes", &["audio-core"]),
        ("audio-testkit", &["audio-core", "proptest"]),
        ("xtask", &["serde_json", "itoa"]),
    ];
    assert_eq!(
        crate::changes::lock_widened(
            &lock_text(&LOCKED_WORKSPACE, &LOCKED_REGISTRY),
            &lock_text(&workspace, &LOCKED_REGISTRY)
        )
        .map(|crates| crates.into_iter().collect::<Vec<_>>()),
        Ok(vec!["xtask"]),
        "a crate's own dependencies"
    );
}

#[test]
fn follows_a_lock_dependency_by_name_version_and_source() {
    let two = [
        ("serde_json", "1.0.0", "c4", &["itoa 1.0.0"][..]),
        ("itoa", "1.0.0", "c5", &[]),
        ("itoa", "2.0.0", "c7", &[]),
    ];
    let before = lock_text(&[("xtask", &["serde_json"])], &two);
    let mut changed = two;
    changed[2] = ("itoa", "2.0.0", "c8", &[]);
    assert_eq!(
        crate::changes::lock_widened(&before, &lock_text(&[("xtask", &["serde_json"])], &changed))
            .map(|crates| crates.into_iter().collect::<Vec<_>>()),
        Ok(Vec::new()),
        "the version named, not the other"
    );
    changed[1] = ("itoa", "1.0.0", "c9", &[]);
    assert_eq!(
        crate::changes::lock_widened(&before, &lock_text(&[("xtask", &["serde_json"])], &changed))
            .map(|crates| crates.into_iter().collect::<Vec<_>>()),
        Ok(vec!["xtask"]),
        "the version named"
    );
    let sourced = [
        (
            "serde_json",
            "1.0.0",
            "c4",
            &["itoa 1.0.0 (registry+https://github.com/rust-lang/crates.io-index)"][..],
        ),
        ("itoa", "1.0.0", "c5", &[]),
    ];
    let lock = lock_text(&[("xtask", &["serde_json"])], &sourced);
    assert_eq!(
        crate::changes::lock_widened(&lock, &lock).map(|crates| crates.len()),
        Ok(0),
        "a source named"
    );
    for dependencies in [
        &["itoa"][..],
        &["itoa 3.0.0"],
        &["itoa 1.0.0 (git+https://example.invalid)"],
        &["itoa 1.0.0 registry"],
        &["missing"],
    ] {
        let unresolved = lock_text(
            &[("xtask", &["serde_json"])],
            &[
                ("serde_json", "1.0.0", "c4", dependencies),
                ("itoa", "1.0.0", "c5", &[]),
                ("itoa", "2.0.0", "c7", &[]),
            ],
        );
        assert_eq!(
            crate::changes::lock_widened(&unresolved, &unresolved),
            Err(format!(
                "a dependency, `{}`, names no one entry",
                dependencies.join("")
            )),
            "{dependencies:?}: ambiguous, missing or malformed"
        );
    }
}

/// The reasons the lock reader gives for the malformed forms of `lock` the test below
/// writes around `libm`'s entry and after the last one. The fixture lists the registry's
/// packages after every crate of the registry, so these lines are counted from the first
/// registry entry, `libm`'s, and from the end, never retyped.
fn malformed_lock_reasons(lock: &str) -> [String; 8] {
    let libm = lock
        .lines()
        .position(|line| line == "name = \"libm\"")
        .map_or(0, |index| index.saturating_add(1));
    let after = lock.lines().count().saturating_add(2);
    let at = |line: usize, what: &str| format!("line {line} {what}");
    [
        at(libm, "is not `name = \"…\"`"),
        at(libm.saturating_add(1), "is not `version = \"…\"`"),
        at(libm.saturating_add(3), "is not `checksum = \"…\"`"),
        at(
            libm.saturating_add(4),
            "is not the blank line ending an entry",
        ),
        at(
            libm.saturating_sub(2),
            "is not the blank line ending an entry",
        ),
        at(after, "is not `[[package]]`"),
        format!("the entry of line {after} repeats an earlier one"),
        at(libm.saturating_add(2), "is not `source = \"…\"`"),
    ]
}

#[test]
fn reads_a_lock_file_only_as_cargo_writes_it() {
    let lock = lock_text(&LOCKED_WORKSPACE, &LOCKED_REGISTRY);
    assert!(crate::changes::lock_entries(&lock).is_ok(), "as written");
    assert_eq!(
        crate::changes::lock_entries(&lock).map(|entries| entries.len()),
        Ok(root_crates().count() + LOCKED_REGISTRY.len()),
        "every crate of the root's workspace and every package"
    );
    let around = malformed_lock_reasons(&lock);
    let first = "it does not start with `version = 4` after its comments";
    for (malformed, reason) in [
        (lock.replacen("version = 4", "version = 3", 1), first),
        (lock.replacen("version = 4\n", "", 1), first),
        (
            lock.replacen(
                "\n[[package]]\nname = \"libm\"",
                "\n[[package]]\nnamee = \"libm\"",
                1,
            ),
            &around[0],
        ),
        (
            lock.replacen("version = \"0.2.16\"", "version = 0.2.16", 1),
            &around[1],
        ),
        (
            lock.replacen("checksum = \"c1\"", "checksum = c1", 1),
            &around[2],
        ),
        (
            lock.replacen("checksum = \"c1\"", "checksum = \"c1\"\nyanked = true", 1),
            &around[3],
        ),
        (
            lock.replacen(" \"libm\",", "  \"libm\",", 1),
            "line 9 is not ` \"<dependency>\",`",
        ),
        (
            lock.replacen(" \"libm\",", " \"libm\"", 1),
            "line 9 is not ` \"<dependency>\",`",
        ),
        (
            lock.replacen(" \"libm\",\n]", " \"libm\",", 1),
            "line 10 is not ` \"<dependency>\",`",
        ),
        (
            format!(
                "{lock}\n[[package]]\nname = \"a\"\nversion = \"1\"\ndependencies = [\n \"b\",\n"
            ),
            "it ends in a list of dependencies",
        ),
        (
            lock.replacen(
                "\n\n[[package]]\nname = \"libm\"",
                "\n[[package]]\nname = \"libm\"",
                1,
            ),
            &around[4],
        ),
        (format!("{lock}\n[metadata]\n"), &around[5]),
        (
            format!(
                "{lock}\n[[package]]\nname = \"libm\"\nversion = \"0.2.16\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"c1\"\n"
            ),
            &around[6],
        ),
        (
            format!("{lock}\n[[package]]\nname = \"a\"\n"),
            "it ends where `version = \"…\"` is expected",
        ),
        (
            format!("{lock}\n[[package]]\n"),
            "it ends where `name = \"…\"` is expected",
        ),
        (
            lock.replacen(
                "source = \"registry+https://github.com/rust-lang/crates.io-index\"",
                "source = registry",
                1,
            ),
            &around[7],
        ),
    ] {
        assert_eq!(
            crate::changes::lock_entries(&malformed).err(),
            Some(reason.to_owned()),
            "{reason}"
        );
        assert_eq!(
            crate::changes::lock_widened(&lock, &malformed),
            Err(reason.to_owned()),
            "{reason}: after"
        );
        assert_eq!(
            crate::changes::lock_widened(&malformed, &lock),
            Err(format!("its earlier version: {reason}")),
            "{reason}: before"
        );
    }
}

#[test]
fn narrows_a_root_lock_that_holds_no_crate_of_another_workspace() {
    let others: Vec<&str> = crate::RUST_CRATES
        .iter()
        .filter(|krate| krate.workspace != crate::CargoWorkspace::Root)
        .map(|krate| krate.name)
        .collect();
    assert_eq!(
        others,
        ["visual-gpu", "wgsl-test"],
        "the crates of another workspace"
    );
    let lock = lock_text(&LOCKED_WORKSPACE, &LOCKED_REGISTRY);
    for other in others {
        assert!(
            !lock.contains(&format!("name = \"{other}\"")),
            "the root's lock holds no entry of {other}, a crate of a workspace apart"
        );
    }
    let mut registry = LOCKED_REGISTRY.to_vec();
    registry[3] = ("serde_json", "1.0.0", "c9", &["itoa"]);
    assert_eq!(
        widened_by(&registry),
        Ok(vec!["xtask"]),
        "one changed entry: the one crate reaching it, not every mutant"
    );
}

#[test]
fn needs_one_entry_of_each_crate_of_the_workspace() {
    let lock = lock_text(&LOCKED_WORKSPACE, &LOCKED_REGISTRY);
    let without = lock.replacen(
        "\n[[package]]\nname = \"audio-cli\"\nversion = \"0.1.0\"\n",
        "",
        1,
    );
    assert!(
        crate::changes::lock_entries(&without).is_ok(),
        "still a lock file"
    );
    assert_eq!(
        crate::changes::lock_widened(&lock, &without),
        Err("it does not hold exactly one entry of audio-cli".to_owned()),
        "a crate of the workspace missing"
    );
}

/// A passing fake whose base holds [`LOCKED_REGISTRY`]'s lock file and whose tree holds
/// `registry`'s, every crate of the workspace with one source file, and `changes` as the
/// changes since the base.
fn locked_fake(registry: &[Registered<'_>], changes: &str) -> Fake {
    let mut fake = passing();
    without_dispatch_sources(&mut fake);
    for (key, value) in [
        (format!("capture {}", CHANGES.0), changes.to_owned()),
        (
            format!(
                "capture git ls-tree --name-only {} -- Cargo.lock",
                MERGE_BASE.1.trim()
            ),
            "Cargo.lock\n".to_owned(),
        ),
        (
            format!("capture git show {}:Cargo.lock", MERGE_BASE.1.trim()),
            lock_text(&LOCKED_WORKSPACE, &LOCKED_REGISTRY),
        ),
        (
            "Cargo.lock".to_owned(),
            lock_text(&LOCKED_WORKSPACE, registry),
        ),
        (
            format!(
                "capture {}",
                crate::metadata_command(crate::CargoWorkspace::Root).line()
            ),
            closure_metadata(false),
        ),
    ] {
        drop(fake.files.insert(key, value));
    }
    for krate in crate::RUST_CRATES {
        drop(fake.files.insert(
            format!("{}/src/lib.rs", krate.dir),
            "fn a() {}\n".to_owned(),
        ));
    }
    fake
}

/// The diff of [`locked_fake`]'s change, unless it is not of a Rust file or of a file of a
/// crate of `whole`, then the source of each crate of `whole`, added whole, in the order of
/// the workspace.
fn whole_crates(change: &str, whole: &[&str]) -> String {
    let mut diff = if change
        .lines()
        .next()
        .and_then(|header| Path::new(header).extension())
        .is_none_or(|extension| extension != "rs")
        || crate::RUST_CRATES.iter().any(|krate| {
            whole.contains(&krate.name) && change.contains(&format!(" b/{}/", krate.dir))
        }) {
        String::new()
    } else {
        change.to_owned()
    };
    for krate in crate::RUST_CRATES {
        if whole.contains(&krate.name) {
            diff.push_str(&crate::new_file_diff(
                &format!("{}/src/lib.rs", krate.dir),
                "fn a() {}\n",
            ));
        }
    }
    diff
}

#[test]
fn mutates_the_crates_a_change_of_the_lock_file_reaches() {
    let mut registry = LOCKED_REGISTRY.to_vec();
    registry[4] = ("itoa", "1.0.1", "c5", &[]);
    let change = one_line_change("Cargo.lock");
    let mut fake = locked_fake(&registry, &change);
    let said = mutate_changes(&mut fake);
    assert_eq!(
        fake.files.get(CHANGES_DIFF).cloned(),
        Some(whole_crates(&change, &["xtask"])),
        "xtask alone, whole"
    );
    assert!(
        said.contains("  Cargo.lock changed: every mutant of xtask\n")
            && !said.contains("every Rust mutant"),
        "said: {said}"
    );
    let mut same = locked_fake(&LOCKED_REGISTRY, &change);
    let _quiet = mutate_changes(&mut same);
    assert_eq!(
        same.files.get(CHANGES_DIFF).cloned(),
        None,
        "an entry-for-entry identical lock widens nothing, and is no Rust file to mutate"
    );
    let mut unreadable = locked_fake(&registry, &change);
    drop(unreadable.files.remove("Cargo.lock"));
    assert!(
        mutate_changes(&mut unreadable).contains(
            "  Cargo.lock changed and cannot be narrowed (cannot read it: missing): every Rust \
             mutant\n"
        ),
        "a lock file that cannot be read here widens to everything, saying why"
    );
    let mut malformed = locked_fake(&registry, &change);
    drop(
        malformed
            .files
            .insert("Cargo.lock".to_owned(), "nonsense\n".to_owned()),
    );
    assert!(
        mutate_changes(&mut malformed).contains(
            "  Cargo.lock changed and cannot be narrowed (it does not start with `version = 4` \
             after its comments): every Rust mutant\n"
        ),
        "a lock file not as Cargo writes it widens to everything, saying where"
    );
}

#[test]
fn mutates_the_crates_that_build_a_changed_manifest_or_the_shared_test_crate() {
    for (path, whole) in [
        (
            "crates/audio-core/Cargo.toml",
            &["audio-core", "audio-boxes"][..],
        ),
        ("crates/audio-hash/Cargo.toml", &["audio-hash"]),
        (
            "crates/audio-testkit/src/runner.rs",
            &["audio-boxes", "audio-testkit"],
        ),
    ] {
        let change = one_line_change(path);
        let mut fake = locked_fake(&LOCKED_REGISTRY, &change);
        let said = mutate_changes(&mut fake);
        assert_eq!(
            fake.files.get(CHANGES_DIFF).cloned(),
            Some(whole_crates(&change, whole)),
            "{path}"
        );
        for name in whole {
            assert!(
                said.contains(&format!("  {path} changed: every mutant of {name}\n")),
                "{path}: said of {name}: {said}"
            );
        }
    }
    let fixture = one_line_change("crates/xtask/tests/fixtures/workspace/Cargo.toml");
    let mut fake = locked_fake(&LOCKED_REGISTRY, &fixture);
    let said = mutate_changes(&mut fake);
    assert_eq!(
        fake.files.get(CHANGES_DIFF).cloned(),
        Some(whole_crates(&fixture, &["xtask"])),
        "a fixture manifest is xtask's test code"
    );
    assert!(
        said.contains("  the integration tests of xtask changed: every mutant of xtask\n"),
        "said: {said}"
    );
}

#[test]
fn keeps_the_crates_a_record_proves_that_a_lock_change_does_not_reach() {
    let mut registry = LOCKED_REGISTRY.to_vec();
    registry[4] = ("itoa", "1.0.1", "c5", &[]);
    let mut fake = proven_fake(&proof_record(PROVEN[2]), &one_line_change("Cargo.lock"));
    for (key, value) in [
        (
            format!(
                "capture git ls-tree --name-only {} -- Cargo.lock",
                PROVEN[0]
            ),
            "Cargo.lock\n".to_owned(),
        ),
        (
            format!("capture git show {}:Cargo.lock", PROVEN[0]),
            lock_text(&LOCKED_WORKSPACE, &LOCKED_REGISTRY),
        ),
        (
            "Cargo.lock".to_owned(),
            lock_text(&LOCKED_WORKSPACE, &registry),
        ),
    ] {
        drop(fake.files.insert(key, value));
    }
    let said = mutate_changes(&mut fake);
    assert!(
        said.contains(&proven_line("audio-core"))
            && said.contains(&proven_line("audio-hash"))
            && !said.contains("ignored the mutation proof record"),
        "the record still proves what the change does not reach: {said}"
    );
    let mut xtask = proven_fake(&proof_record(PROVEN[2]), &one_line_change("Cargo.lock"));
    let mut reaching = LOCKED_REGISTRY.to_vec();
    reaching[0] = ("libm", "0.2.16", "c9", &[]);
    for (key, value) in [
        (
            format!(
                "capture git ls-tree --name-only {} -- Cargo.lock",
                PROVEN[0]
            ),
            "Cargo.lock\n".to_owned(),
        ),
        (
            format!("capture git show {}:Cargo.lock", PROVEN[0]),
            lock_text(&LOCKED_WORKSPACE, &LOCKED_REGISTRY),
        ),
        (
            "Cargo.lock".to_owned(),
            lock_text(&LOCKED_WORKSPACE, &reaching),
        ),
    ] {
        drop(xtask.files.insert(key, value));
    }
    let reached = mutate_changes(&mut xtask);
    assert!(
        !reached.contains(&proven_line("audio-core"))
            && reached.contains(&proven_line("audio-hash")),
        "the engine core reaches the changed entry, the render hash does not: {reached}"
    );
}

#[test]
fn ignores_a_proof_record_of_another_compiler_or_linker() {
    let other = |edit: &dyn Fn(&mut crate::ProofRecord)| {
        let mut record = proof_record(PROVEN[2]);
        edit(&mut record);
        proven_fake(&record, "")
    };
    ignored(
        &mut other(&|record| record.tools.compiler = "0000 LLVM 23.1.1".to_owned()),
        "it was made with the compiler 0000 LLVM 23.1.1, not \
         58cf8f9c35b355199727627d07ae34a4e2846d67 LLVM 23.1.1",
    );
    ignored(
        &mut other(&|record| record.tools.linker = "Apple clang version 17.0.0".to_owned()),
        "it was made with the linker Apple clang version 17.0.0, not Apple clang version 14.0.3 \
         (clang-1403.0.22.14.1)",
    );
    for (missing, key) in [
        (
            "commit-hash: 58cf8f9c35b355199727627d07ae34a4e2846d67\n",
            "commit-hash",
        ),
        ("LLVM version: 23.1.1\n", "LLVM version"),
    ] {
        let mut unbuilt = proven_fake(&proof_record(PROVEN[2]), "");
        drop(unbuilt.files.insert(
            format!("capture {}", HOST.0),
            HOST.1.replacen(missing, "", 1),
        ));
        ignored(&mut unbuilt, &format!("`rustc -vV` names no {key}"));
    }
    let mut no_linker = proven_fake(&proof_record(PROVEN[2]), "");
    no_linker.broken = Some(LINKER.0.to_owned());
    ignored(
        &mut no_linker,
        "cannot read the version of the linker driver: cannot run `cc --version`: not found",
    );
    ignored(
        &mut other(&|record| record.tools.git = "git version 2.30.0".to_owned()),
        "it was made with the git git version 2.30.0, not git version 2.39.2 (Apple Git-143)",
    );
    let mut no_git = proven_fake(&proof_record(PROVEN[2]), "");
    no_git.broken = Some("git --version".to_owned());
    ignored(
        &mut no_git,
        "cannot read the version of git: cannot run `git --version`: not found",
    );
    for silent in ["", "\nclang\n", "  \n"] {
        let mut unnamed = proven_fake(&proof_record(PROVEN[2]), "");
        drop(
            unnamed
                .files
                .insert(format!("capture {}", LINKER.0), silent.to_owned()),
        );
        ignored(&mut unnamed, "`cc --version` names no version");
    }
}

/// A workspace manifest shaped as the project's: members, package fields, shared
/// dependencies with a comment, lints and a profile.
const MANIFEST: &str = "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n\n[workspace.package]\nversion = \"0.1.0\"\n\n[workspace.dependencies]\n# Pinned.\nlibm = { version = \"=0.2.16\", default-features = false }\nsha2 = { version = \"=0.11.1\", default-features = false }\n\n[workspace.lints.rust]\nunsafe_code = \"deny\"\n\n[profile.release]\nlto = \"fat\"\n";

/// [`MANIFEST`] with `from` replaced by `to`, which it holds.
fn manifest_with(from: &str, to: &str) -> String {
    assert!(MANIFEST.contains(from), "{from}");
    MANIFEST.replacen(from, to, 1)
}

/// What [`crate::changes::manifest_widened`] finds from [`MANIFEST`] to `manifest`, names sorted.
fn widened_entries(manifest: &str) -> Result<Vec<String>, String> {
    crate::changes::manifest_widened(MANIFEST, manifest).map(|names| names.into_iter().collect())
}

#[test]
fn finds_the_shared_dependencies_a_workspace_manifest_changes() {
    let libm = "libm = { version = \"=0.2.16\", default-features = false }";
    let sha2 = "sha2 = { version = \"=0.11.1\", default-features = false }";
    for (manifest, expected, what) in [
        (MANIFEST.to_owned(), &[][..], "unchanged"),
        (
            manifest_with("# Pinned.\n", "# Pinned exactly.\n\n  # Twice.\n"),
            &[],
            "a comment or a blank line of the table",
        ),
        (
            manifest_with(&format!("{libm}\n{sha2}"), &format!("{sha2}\n{libm}")),
            &[],
            "the same entries in another order",
        ),
        (
            manifest_with("=0.2.16", "=0.2.17"),
            &["libm"],
            "an entry changed",
        ),
        (
            manifest_with(
                "default-features = false }\nsha2",
                "default-features = true }\nsha2",
            ),
            &["libm"],
            "its features",
        ),
        (
            manifest_with(libm, &format!("\t {libm} # {{ it's \"")),
            &["libm"],
            "indented, with a comment holding anything",
        ),
        (
            manifest_with(
                "# Pinned.\n",
                "audio-core = { path = \"crates/audio-core\" }\na_b  =\t[\"x\", { y = \"#{[\" }]\n",
            ),
            &["a_b", "audio-core"],
            "entries added, names with a dash or an underscore, any value on one line",
        ),
        (
            manifest_with(
                "sha2 = { version = \"=0.11.1\", default-features = false }\n",
                "",
            ),
            &["sha2"],
            "an entry removed",
        ),
    ] {
        assert_eq!(
            widened_entries(&manifest),
            Ok(expected.iter().map(|name| (*name).to_owned()).collect()),
            "{what}"
        );
    }
}

#[test]
fn leaves_out_a_change_of_the_workspace_lints_alone() {
    let lint =
        |manifest: &str| manifest.replacen("unsafe_code = \"deny\"", "unsafe_code = \"forbid\"", 1);
    for (manifest, expected, what) in [
        (lint(MANIFEST), &[][..], "a lint level changed"),
        (
            manifest_with(
                "[profile.release]",
                "[workspace.lints.rustdoc]\nbroken_intra_doc_links = \"deny\"\n\n[profile.release]",
            ),
            &[],
            "a lint table added",
        ),
        (
            manifest_with(
                "[workspace.lints.rust]\nunsafe_code = \"deny\"\n",
                "[workspace.lints.rust]\nunsafe_code = \"deny\"\ncheck = [\n  \"x\",\n]\n",
            ),
            &[],
            "a lint written on several lines",
        ),
        (
            lint(&manifest_with("=0.2.16", "=0.2.17")),
            &["libm"],
            "a lint and an entry changed: the entry",
        ),
    ] {
        assert_eq!(
            widened_entries(&manifest),
            Ok(expected.iter().map(|name| (*name).to_owned()).collect()),
            "{what}"
        );
    }
    let outside = "it changed outside the entries of `[workspace.dependencies]`".to_owned();
    let under = |header: &str| {
        let before = manifest_with("[workspace.lints.rust]", header);
        let after = lint(&before);
        crate::changes::manifest_widened(&before, &after)
    };
    for header in [
        "[workspace.lints.rust]",
        "[workspace.lints]",
        "[workspace.lints.a-b_9]",
    ] {
        assert_eq!(under(header), Ok(BTreeSet::new()), "{header}");
    }
    for header in [
        "[workspace.lints.rust] # x",
        "[workspace.lints.rust]\r",
        "[workspace.lintsx]",
        "[workspace.lints.]",
        "[workspace.lints.rust.x]",
        "[workspace.lints.\"rust\"]",
        "[ workspace.lints.rust ]",
        " [workspace.lints.rust]",
        "[[workspace.lints.rust]]",
        "[workspace.lints.r\u{fc}st]",
    ] {
        assert_eq!(under(header), Err(outside.clone()), "{header:?}");
    }
    let continued = manifest_with(
        "unsafe_code = \"deny\"\n",
        "unsafe_code = \"deny\"\nx = [\n[\"a\"],\n]\ny = 1\n",
    );
    assert_eq!(
        crate::changes::manifest_widened(&continued, &continued.replacen("y = 1", "y = 2", 1)),
        Err(outside.clone()),
        "a line of a lint's value beginning with `[` ends what is left out"
    );
    assert_eq!(
        widened_entries(&lint(&manifest_with("lto = \"fat\"", "lto = \"thin\""))),
        Err(outside),
        "a lint and a profile changed: the profile"
    );
}

#[test]
fn widens_to_everything_a_workspace_manifest_changed_elsewhere_or_unread() {
    let outside = "it changed outside the entries of `[workspace.dependencies]`".to_owned();
    for (manifest, what) in [
        (
            manifest_with("lto = \"fat\"", "lto = \"thin\""),
            "a profile",
        ),
        (
            manifest_with("[\"crates/*\"]", "[\"crates/*\", \"x\"]"),
            "the members",
        ),
        (
            manifest_with("resolver = \"3\"", "resolver = \"2\""),
            "the resolver",
        ),
        (manifest_with("0.1.0", "0.2.0"), "a package field"),
        (
            format!("{MANIFEST}\n[patch.crates-io]\nlibm = {{ path = \"x\" }}\n"),
            "a patch",
        ),
        (
            format!("{MANIFEST}\n[replace]\n\"libm:0.2.16\" = {{ path = \"x\" }}\n"),
            "a replacement",
        ),
        (
            manifest_with(
                "\n[workspace.lints.rust]",
                "[workspace.dependencies.serde]\nversion = \"1\"\n\n[workspace.lints.rust]",
            ),
            "an entry written as a table of its own",
        ),
        (
            manifest_with("[workspace]\n", "[workspace]\nx = 1\n"),
            "a key not understood",
        ),
        (format!("{MANIFEST}\n"), "the last line"),
    ] {
        assert_eq!(widened_entries(&manifest), Err(outside.clone()), "{what}");
    }
    let one_header = "it does not hold exactly one line `[workspace.dependencies]`".to_owned();
    let not_entry =
        |line: usize| format!("line {line} is not one entry `<name> = <value>` on one line");
    for (manifest, expected, what) in [
        (
            "not a manifest {{{".to_owned(),
            one_header.clone(),
            "unparsable",
        ),
        (
            manifest_with("[workspace.dependencies]", "[workspace.dependencies] # x"),
            one_header.clone(),
            "a header written otherwise",
        ),
        (
            format!("{MANIFEST}[workspace.dependencies]\n"),
            one_header,
            "the table twice",
        ),
        (
            manifest_with("version = \"0.1.0\"", "description = \"\"\"\nx\"\"\""),
            "it holds a multi-line string".to_owned(),
            "a multi-line basic string",
        ),
        (
            manifest_with("version = \"0.1.0\"", "description = '''\nx'''"),
            "it holds a multi-line string".to_owned(),
            "a multi-line literal string",
        ),
        (
            manifest_with("sha2", "libm"),
            "line 11 repeats an entry".to_owned(),
            "an entry twice",
        ),
    ] {
        assert_eq!(widened_entries(&manifest), Err(expected), "{what}");
    }
    for refused in [
        "libm.version = \"1\"",
        "\"libm\" = \"1\"",
        "= \"1\"",
        "libm \"1\"",
        "libm = {",
        "libm = { version = \"1\", features = [",
        "libm = { version = \"1\" # }",
        "libm = \"1",
        "libm = \"\\\\\"",
        "libm = 'x'",
        "libm = { a = [1 }",
        "libm = { a = [1 } ]",
        "libm = 1 }",
        "libm = ]",
        "lïbm = \"1\"",
    ] {
        assert_eq!(
            widened_entries(&manifest_with("# Pinned.", refused)),
            Err(not_entry(9)),
            "{refused}"
        );
    }
    assert_eq!(
        crate::changes::manifest_widened("[workspace]\n", MANIFEST),
        Err(
            "its earlier version: it does not hold exactly one line `[workspace.dependencies]`"
                .to_owned()
        ),
        "the earlier version, said as such"
    );
}

/// What the crates of the manifest tests declare: the engine core `libm`, the render hash
/// `sha2`, xtask `serde_json` under the name `json`; the boxes build the engine core.
const DECLARING_METADATA: &str = r#"{"workspace_root":"/r","packages":[{"name":"audio-core","dependencies":[{"name":"libm","kind":null,"rename":null}]},{"name":"audio-hash","dependencies":[{"name":"sha2","kind":null}]},{"name":"audio-boxes","dependencies":[{"name":"audio-core","kind":null,"path":"/r/crates/audio-core"}]},{"name":"xtask","dependencies":[{"name":"serde_json","kind":null,"rename":"json"}]},{"name":"other","dependencies":[{"name":"libm","kind":null}]}]}"#;

#[test]
fn reads_the_name_each_crate_gives_its_dependencies() {
    let builds = crate::changes::crate_builds(DECLARING_METADATA).expect("valid metadata");
    let declaring: Vec<(&str, Vec<&str>)> = builds
        .declaring
        .iter()
        .map(|(name, crates)| (name.as_str(), crates.iter().copied().collect()))
        .collect();
    assert_eq!(
        declaring,
        [
            ("audio-core", vec!["audio-boxes"]),
            ("json", vec!["xtask"]),
            ("libm", vec!["audio-core"]),
            ("sha2", vec!["audio-hash"]),
        ],
        "by its name in the manifest, a crate outside the workspace apart"
    );
    assert_eq!(
        builds.closures,
        crate::changes::crate_closures(DECLARING_METADATA).expect("valid metadata"),
        "and the closures"
    );
    assert_eq!(
        crate::changes::crate_builds(
            r#"{"workspace_root":"/r","packages":[{"name":"audio-hash","dependencies":[{"rename":null}]}]}"#
        ).map_err(|failure| failure.summary), Err("cargo metadata lists a dependency without a name".to_owned()), "a dependency without a name");
    assert_eq!(
        crate::changes::crate_builds("not json").map_err(|failure| failure.summary),
        Err("invalid cargo metadata: expected ident at line 1 column 2".to_owned()),
        "not JSON"
    );
}

#[test]
fn narrows_a_change_of_the_workspace_manifest_real_git_shows() {
    let dir = scratch("workspace-manifest");
    std::fs::write(dir.join("Cargo.toml"), MANIFEST).expect("a manifest");
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "."]);
    let _commit = hermetic_git(&dir, &["commit", "--quiet", "-m", "base"]);
    let base = hermetic_git(&dir, &["rev-parse", "HEAD"]);
    let builds = crate::changes::crate_builds(DECLARING_METADATA).expect("valid metadata");
    let reach = |manifest: Option<&str>| {
        match manifest {
            Some(text) => std::fs::write(dir.join("Cargo.toml"), text).expect("written"),
            None => std::fs::remove_file(dir.join("Cargo.toml")).expect("removed"),
        }
        crate::changes::reach(
            &mut system(dir.path()),
            base.trim(),
            ["Cargo.toml"],
            &builds,
        )
    };
    let crates = |names: &[&'static str]| {
        crate::changes::Reach::Crates(
            names
                .iter()
                .map(|name| (*name, "Cargo.toml".to_owned()))
                .collect(),
        )
    };
    let everything = |why: &str| crate::changes::Reach::Everything {
        path: "Cargo.toml".to_owned(),
        unnarrowed: Some(why.to_owned()),
    };
    assert_eq!(
        reach(Some(&manifest_with("=0.2.16", "=0.2.17"))),
        crates(&["audio-core", "audio-boxes"]),
        "an entry changed: the crate declaring it, and every crate building that one"
    );
    assert_eq!(
        reach(Some(&manifest_with(
            "sha2 = { version = \"=0.11.1\", default-features = false }\n",
            ""
        ))),
        crates(&["audio-hash"]),
        "an entry removed"
    );
    assert_eq!(
        reach(Some(&manifest_with(
            "# Pinned.\n",
            "json = { package = \"serde_json\", version = \"1\" }\nserde = \"1\"\n"
        ))),
        crates(&["xtask"]),
        "entries added: one declared under its name, one by no crate"
    );
    assert_eq!(
        reach(Some(&manifest_with("# Pinned.", "# Pinned exactly."))),
        crates(&[]),
        "a comment: nothing"
    );
    let outside = "it changed outside the entries of `[workspace.dependencies]`";
    assert_eq!(
        reach(Some(&manifest_with("lto = \"fat\"", "lto = \"thin\""))),
        everything(outside),
        "a profile: every Rust mutant, said why"
    );
    assert_eq!(
        reach(Some(&manifest_with(
            "unsafe_code = \"deny\"",
            "unsafe_code = \"forbid\""
        ))),
        crates(&[]),
        "a lint: nothing"
    );
    assert_eq!(
        reach(Some(&manifest_with("=0.2.16\"", "=0.2.16"))),
        everything("line 10 is not one entry `<name> = <value>` on one line"),
        "unparsable"
    );
    assert!(
        matches!(
            reach(None),
            crate::changes::Reach::Everything { unnarrowed: Some(why), .. }
                if why.starts_with("cannot read it: ")
        ),
        "a manifest that cannot be read"
    );
    std::fs::write(dir.join("Cargo.toml"), MANIFEST).expect("restored");
    let unrooted = crate::changes::reach(
        &mut system(dir.path()),
        "0000000000000000000000000000000000000000",
        ["Cargo.toml"],
        &builds,
    );
    assert!(
        matches!(
            &unrooted,
            crate::changes::Reach::Everything { unnarrowed: Some(why), .. }
                if why.starts_with("cannot read Cargo.toml at the merge base 0000000000000000000000000000000000000000: `git ls-tree --name-only 0000000000000000000000000000000000000000 -- Cargo.toml` exited with code ")
        ),
        "a commit git cannot show it at: {unrooted:?}"
    );
}

#[test]
fn says_a_shared_input_the_base_lacks_is_missing_there() {
    let dir = scratch("missing-at-base");
    std::fs::write(dir.join("Cargo.toml"), MANIFEST).expect("a manifest");
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "."]);
    let _commit = hermetic_git(&dir, &["commit", "--quiet", "-m", "base"]);
    let base = hermetic_git(&dir, &["rev-parse", "HEAD"]);
    std::fs::write(dir.join("Cargo.lock"), "version = 4\n").expect("a lock file");
    let builds = crate::changes::crate_builds(DECLARING_METADATA).expect("valid metadata");
    assert_eq!(
        crate::changes::reach(
            &mut system(dir.path()),
            base.trim(),
            ["Cargo.lock"],
            &builds
        ),
        crate::changes::Reach::Everything {
            path: "Cargo.lock".to_owned(),
            unnarrowed: Some(format!("missing at {}", base.trim())),
        },
        "a file the base lacks, said as such"
    );
}

#[test]
fn mutates_the_crates_a_change_of_the_workspace_manifest_reaches() {
    let change = one_line_change("Cargo.toml");
    let removed = manifest_with(
        "sha2 = { version = \"=0.11.1\", default-features = false }\n",
        "",
    );
    let manifest_fake = |base: &str, manifest: &str| {
        let mut fake = locked_fake(&LOCKED_REGISTRY, &change);
        for (key, value) in [
            (
                format!("capture git ls-tree --name-only {base} -- Cargo.toml"),
                "Cargo.toml\n".to_owned(),
            ),
            (
                format!("capture git show {base}:Cargo.toml"),
                MANIFEST.to_owned(),
            ),
            ("Cargo.toml".to_owned(), manifest.to_owned()),
        ] {
            drop(fake.files.insert(key, value));
        }
        fake
    };
    let mut fake = manifest_fake(MERGE_BASE.1.trim(), &removed);
    let said = mutate_changes(&mut fake);
    assert_eq!(
        fake.files.get(CHANGES_DIFF).cloned(),
        Some(whole_crates(&change, &["audio-hash"])),
        "the render hash alone, whole"
    );
    assert!(
        said.contains("  Cargo.toml changed: every mutant of audio-hash\n")
            && !said.contains("every Rust mutant"),
        "said: {said}"
    );
    let mut profile = manifest_fake(
        MERGE_BASE.1.trim(),
        &manifest_with("lto = \"fat\"", "lto = \"thin\""),
    );
    assert!(
        mutate_changes(&mut profile).contains(
            "  Cargo.toml changed and cannot be narrowed (it changed outside the entries of \
             `[workspace.dependencies]`): every Rust mutant\n"
        ),
        "a profile widens to everything, saying why"
    );
    let mut lints = manifest_fake(
        MERGE_BASE.1.trim(),
        &manifest_with("unsafe_code = \"deny\"", "unsafe_code = \"forbid\""),
    );
    let linted = mutate_changes(&mut lints);
    assert!(
        linted.contains("  no Rust file changed: no mutant to test\n")
            && !linted.contains("Cargo.toml changed")
            && !linted.contains("every Rust mutant"),
        "a lint widens to nothing: {linted}"
    );
    assert_eq!(lints.files.get(CHANGES_DIFF), None, "nothing mutated");
    let mut record = proven_fake(&proof_record(PROVEN[2]), &change);
    for (key, value) in [
        (
            format!(
                "capture git ls-tree --name-only {} -- Cargo.toml",
                PROVEN[0]
            ),
            "Cargo.toml\n".to_owned(),
        ),
        (
            format!("capture git show {}:Cargo.toml", PROVEN[0]),
            MANIFEST.to_owned(),
        ),
        ("Cargo.toml".to_owned(), removed),
    ] {
        drop(record.files.insert(key, value));
    }
    let kept = mutate_changes(&mut record);
    assert!(
        kept.contains(&proven_line("audio-core"))
            && !kept.contains(&proven_line("audio-hash"))
            && !kept.contains("ignored the mutation proof record"),
        "a record still proves what the change does not reach: {kept}"
    );
}

/// Checks that `fake` ignores its proof record for `reason`, saying so, and mutates the
/// changes since the base as without it.
fn ignored(fake: &mut Fake, reason: &str) {
    let said = mutate_changes(fake);
    assert!(
        said.contains(&format!(
            "  ignored the mutation proof record {}: {reason}\n",
            record_path(PROVEN[2])
        )) && !said.contains("proven by an earlier check"),
        "{reason}: said, then nothing proven: {said}"
    );
    assert_eq!(
        fake.files.get(CHANGES_DIFF).cloned(),
        Some(since_base()),
        "{reason}: the diff since the base"
    );
}

/// The steps of `cargo xtask mutants --changed dsp/block-2`, with the fake's jobs.
fn changed_lines_steps() -> Vec<Step> {
    mutants_steps(&Target::ChangedLines(fake_revision()), FAKE_JOBS)
}

/// A passing fake that answers `cargo xtask mutants --changed dsp/block-2`.
fn changed_lines_fake() -> Fake {
    let mut fake = passing();
    revision_answers(&mut fake);
    fake
}

#[test]
fn mutates_the_lines_changed_and_never_widens() {
    // Each change the default check widens: unit tests (to their source), integration tests
    // and test data (to the crate), a lock entry (to the crates reaching it).
    let rust = [
        "crates/audio-core/src/lib.rs",
        "crates/audio-core/src/plan_tests.rs",
        "crates/audio-core/tests/laws.rs",
    ];
    let changes: String = rust
        .iter()
        .chain(&["spec/render-hash-vectors.json", "Cargo.lock"])
        .map(|path| one_line_change(path))
        .collect();
    let rust_changes: String = rust.iter().map(|path| one_line_change(path)).collect();
    let files = [
        ("crates/audio-core/src/lib.rs", "fn a() {}\n".to_owned()),
        ("crates/audio-core/src/plan.rs", declares("plan_tests.rs")),
        (
            "crates/audio-core/src/plan_tests.rs",
            "fn t() {}\n".to_owned(),
        ),
        ("crates/audio-hash/src/lib.rs", "fn h() {}\n".to_owned()),
    ];
    let fake_with = || {
        let mut fake = changed_lines_fake();
        let _changes = fake
            .files
            .insert(format!("capture {}", CHANGES.0), changes.clone());
        for (path, text) in &files {
            let _source = fake.files.insert((*path).to_owned(), text.clone());
        }
        fake
    };
    let mut fake = fake_with();
    let mut out = Vec::new();
    assert_eq!(
        run_steps(&changed_lines_steps(), &mut fake, &mut out),
        Ok(())
    );
    assert_eq!(
        fake.files.get(CHANGES_DIFF).cloned(),
        Some(rust_changes),
        "the Rust lines git wrote, nothing added whole"
    );
    assert!(
        fake.ran
            .contains(&changes_mutants_command(FAKE_JOBS).line()),
        "mutated: {:?}",
        fake.ran
    );
    let record = |line: &str| line.contains(PROOF_RECORDS) || line.contains(MEASURED_BASE);
    assert!(
        !fake.ran.iter().any(|line| record(line)),
        "no proof record read or written: {:?}",
        fake.ran
    );
    assert!(
        fake.ran.contains(&format!("capture {}", LISTED.0))
            && !fake.ran.contains(&format!("capture {}", MERGE_BASE.0)),
        "listed, measured from the revision, never from the upstream: {:?}",
        fake.ran
    );
    let said = String::from_utf8(out).expect("UTF-8");
    assert!(
        said.contains(
            "  the Rust lines changed since abc1230 feat: the base (merge base of HEAD with \
             dsp/block-2), not widened: 2 mutants to run\n"
        ),
        "said: {said}"
    );
    // The default check on the same changes widens, and reads and writes its record.
    let mut widened = fake_with();
    let _said = mutate_changes(&mut widened);
    assert_ne!(
        widened.files.get(CHANGES_DIFF),
        fake.files.get(CHANGES_DIFF),
        "the default check widens the same changes"
    );
    assert!(
        widened.ran.iter().any(|line| record(line)),
        "the default check reads or writes its record: {:?}",
        widened.ran
    );
}

#[test]
fn mutates_nothing_when_no_rust_line_changed() {
    let mut fake = changed_lines_fake();
    let _changes = fake
        .files
        .insert(format!("capture {}", CHANGES.0), String::new());
    let mut out = Vec::new();
    assert_eq!(
        run_steps(&changed_lines_steps(), &mut fake, &mut out),
        Ok(())
    );
    assert!(
        !fake
            .ran
            .iter()
            .any(|line| line.starts_with("cargo mutants")
                || line == "write target/xtask/changes.diff"),
        "nothing written, nothing mutated: {:?}",
        fake.ran
    );
    assert!(
        String::from_utf8(out).expect("UTF-8").contains(
            "  no Rust line changed since abc1230 feat: the base (merge base of HEAD with \
             dsp/block-2): no mutant to test\n"
        ),
        "said"
    );
}

#[test]
fn reports_why_the_lines_changed_cannot_be_mutated() {
    let changes = format!(
        "{} :(exclude)crates/visual-gpu/ :(exclude)tooling/wgsl/wgsl-test/ :(exclude)crates/visual-gpu/vendor/wgpu-hal/ :(exclude)tooling/wgsl/vendor/wgpu-hal/",
        CHANGES.0
    );
    for (broken, expected) in [
        (
            "git ls-files -v -z",
            "cannot read the work tree: cannot run `git ls-files -v -z`: not found".to_owned(),
        ),
        (
            // The root's diff, the GPU workspace left out.
            changes.as_str(),
            format!("cannot read the changes: cannot run `{changes}`: not found"),
        ),
        (
            NEW_RUST_FILES.0,
            format!(
                "cannot list the new Rust files: cannot run `{}`: not found",
                NEW_RUST_FILES.0
            ),
        ),
        (
            "git merge-base HEAD fed4560000000000000000000000000000000000",
            "cannot find the merge base of HEAD with dsp/block-2: cannot run `git merge-base \
             HEAD fed4560000000000000000000000000000000000`: not found"
                .to_owned(),
        ),
        (
            "git show -s --format=%h %s abc1230000000000000000000000000000000000",
            "cannot describe the merge base: cannot run `git show -s --format=%h %s \
             abc1230000000000000000000000000000000000`: not found"
                .to_owned(),
        ),
        (
            "write target/xtask/changes.diff",
            "cannot write target/xtask/changes.diff: read-only".to_owned(),
        ),
        (
            LISTED.0,
            format!("cannot list the mutants: cannot run `{}`: not found", LISTED.0),
        ),
        (
            "cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --workspace --in-diff target/xtask/changes.diff --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored",
            "cannot run `cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --workspace --in-diff target/xtask/changes.diff --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored`: not found".to_owned(),
        ),
    ] {
        let mut fake = changed_lines_fake();
        fake.broken = Some(broken.to_owned());
        assert_eq!(
            run_steps(&changed_lines_steps(), &mut fake, &mut Vec::new()),
            failed(format!(
                "Rust mutation testing of the lines changed: {expected}"
            )),
            "{broken}"
        );
    }
}

#[test]
fn counts_one_mutant_in_the_singular() {
    let mut fake = changed_lines_fake();
    let _one = fake.files.insert(
        format!("capture {}", LISTED.0),
        "crates/a/src/b.rs:1:16: replace f -> u8 with 0\n".to_owned(),
    );
    let mut out = Vec::new();
    assert_eq!(
        run_steps(&changed_lines_steps(), &mut fake, &mut out),
        Ok(())
    );
    let said = String::from_utf8(out).expect("UTF-8");
    assert!(
        said.contains(
            "  the Rust lines changed since abc1230 feat: the base (merge base of HEAD with \
             dsp/block-2), not widened: 1 mutant to run\n"
        ),
        "said: {said}"
    );
}

/// Each workspace apart, written out: its directory, a source of one of its crates, that
/// source from the workspace's root (as its cargo-mutants names it), its name in what the
/// check says, and where its report goes; held to [`crate::ApartWorkspace::ALL`].
const APART: [(crate::ApartWorkspace, &str, &str, &str, &str, &str, &str); 2] = [
    (
        crate::ApartWorkspace::Gpu,
        "crates/visual-gpu",
        "crates/visual-gpu/src/lib.rs",
        "src/lib.rs",
        "GPU workspace",
        "mutants.out/gpu/mutants.out",
        "mutants.out/unviable-gpu.txt",
    ),
    (
        crate::ApartWorkspace::Wgsl,
        "tooling/wgsl",
        "tooling/wgsl/wgsl-test/src/lib.rs",
        "wgsl-test/src/lib.rs",
        "WGSL tools workspace",
        "mutants.out/wgsl/mutants.out",
        "mutants.out/unviable-wgsl.txt",
    ),
];

#[test]
fn writes_out_every_workspace_apart() {
    assert_eq!(
        APART.map(|(workspace, ..)| workspace),
        crate::ApartWorkspace::ALL,
        "each, in order"
    );
}

#[test]
fn mutates_each_workspace_apart_whole_when_its_lines_changed() {
    for (workspace, dir, source, _, name, _, _) in APART {
        mutates_whole_when_its_lines_changed(workspace, dir, source, name);
    }
}

#[test]
fn mutates_each_workspace_apart_whole_when_a_file_outside_its_crates_changed() {
    // The targeted review of the fixes of the fourth deep review of the WGSL proof suite: a
    // change of the WGSL tools' vendored copy, manifest or lock, outside the directory of any
    // of its crates, mutated nothing, said as no Rust line changed.
    for (workspace, dir, _, _, name, _, _) in APART {
        for file in ["Cargo.toml", "Cargo.lock", "vendor/wgpu-hal/src/lib.rs"] {
            mutates_whole_when_its_lines_changed(workspace, dir, &format!("{dir}/{file}"), name);
        }
    }
}

/// The law of [`mutates_each_workspace_apart_whole_when_its_lines_changed`] for `workspace`,
/// in `dir`, named `name`, a line of `source` changed.
fn mutates_whole_when_its_lines_changed(
    workspace: crate::ApartWorkspace,
    dir: &str,
    source: &str,
    name: &str,
) {
    let mut apart_only = changed_lines_fake();
    let _apart_change = apart_only
        .files
        .insert(format!("capture {}", CHANGES.0), one_line_change(source));
    let mut out = Vec::new();
    assert_eq!(
        run_steps(&changed_lines_steps(), &mut apart_only, &mut out),
        Ok(()),
        "{name}"
    );
    let said = String::from_utf8(out).expect("UTF-8");
    assert!(
        said.contains(&format!(
            "  no Rust line of the root's workspace changed since abc1230 feat: the base \
             (merge base of HEAD with dsp/block-2)\n  {dir} changed: every mutant of the \
             {name}, its lines not mutated alone\n"
        )),
        "the root's diff leaves the {name} out, which is mutated whole: {said}"
    );
    assert!(
        apart_only
            .ran
            .contains(&crate::apart_mutants_command(workspace).line())
            && !apart_only
                .ran
                .contains(&changes_mutants_command(FAKE_JOBS).line()),
        "the {name}'s run, and none of the root's: {:?}",
        apart_only.ran
    );
    let mut both = changed_lines_fake();
    let _changes = both.files.insert(
        format!("capture {}", CHANGES.0),
        format!(
            "{}{}",
            one_line_change("crates/audio-core/src/lib.rs"),
            one_line_change(source)
        ),
    );
    let _source = both.files.insert(
        "crates/audio-core/src/lib.rs".to_owned(),
        "fn a() {}\n".to_owned(),
    );
    assert_eq!(
        run_steps(&changed_lines_steps(), &mut both, &mut Vec::new()),
        Ok(()),
        "{name}"
    );
    assert_eq!(
        both.files.get(CHANGES_DIFF).cloned(),
        Some(one_line_change("crates/audio-core/src/lib.rs")),
        "the root's lines alone in the root's diff, beside the {name}"
    );
    let root = both
        .ran
        .iter()
        .position(|line| *line == changes_mutants_command(FAKE_JOBS).line());
    let apart = both
        .ran
        .iter()
        .position(|line| *line == crate::apart_mutants_command(workspace).line());
    assert!(
        matches!((root, apart), (Some(root), Some(apart)) if root < apart),
        "the root's lines, then the {name}: {:?}",
        both.ran
    );
}

#[test]
fn every_mutants_target_reaching_another_workspace_reviews_its_unviable_mutants() {
    // The law over every target of `cargo xtask mutants` that reaches a crate outside the
    // root's workspace (the crate, one of its files, its lines changed): that workspace's
    // run reports one unviable mutant, which the target's review gate must then read, from
    // the root, and refuse as unreviewed. The root's cargo-mutants runs nothing and writes
    // no report. `mutants --changed` once ran the GPU workspace without that merge.
    let others: Vec<RustCrate> = crate::RUST_CRATES
        .into_iter()
        .filter(|krate| krate.workspace != crate::CargoWorkspace::Root)
        .collect();
    assert!(!others.is_empty(), "the GPU workspace at least");
    for krate in others {
        let source = format!("{}/src/lib.rs", krate.dir);
        for target in [
            Target::Crate(krate),
            Target::RustFile {
                krate,
                path: source.clone(),
            },
            Target::ChangedLines(fake_revision()),
        ] {
            let mut fake = changed_lines_fake();
            let _change = fake
                .files
                .insert(format!("capture {}", CHANGES.0), one_line_change(&source));
            let _report = fake.files.insert(
                format!("{}/unviable.txt", krate.workspace.mutants_report()),
                // cargo-mutants names a file from the root of the workspace it runs in.
                format!(
                    "{}:1:1: replace f -> T with Default::default()\n",
                    crate::workspace::below(krate.workspace.dir(), &source)
                        .expect("a crate of its workspace")
                ),
            );
            let _none = fake.files.remove(UNVIABLE_REPORT);
            let refused = run_steps(
                &mutants_steps(&target, FAKE_JOBS),
                &mut fake,
                &mut Vec::new(),
            );
            let written = match krate.workspace {
                crate::CargoWorkspace::Root => UNVIABLE_REPORT,
                crate::CargoWorkspace::Apart(crate::ApartWorkspace::Gpu) => {
                    "mutants.out/unviable-gpu.txt"
                }
                crate::CargoWorkspace::Apart(crate::ApartWorkspace::Wgsl) => {
                    "mutants.out/unviable-wgsl.txt"
                }
            };
            assert_eq!(
                fake.files.get(written).cloned(),
                Some(format!(
                    "{}/src/lib.rs:1:1: replace f -> T with Default::default()\n",
                    krate.dir
                )),
                "{target:?}: its workspace's unviable mutants in the report, from the root"
            );
            assert_eq!(
                refused,
                Err(crate::Failure::from(format!(
                    "Rust unviable mutants reviewed: unviable mutants must be reviewed in \
                     mutants-unviable.txt: not reviewed: {source}: replace f -> T with \
                     Default::default()"
                ))),
                "{target:?}: the review gate refuses it"
            );
        }
    }
}

#[test]
fn mutates_each_workspace_apart_whole_when_the_changes_reach_it() {
    let mutation: Vec<Step> = rust_mutation_of_changes().into_iter().take(1).collect();
    for (workspace, dir, source, from_its_root, name, report, unviable) in APART {
        let mut fake = passing();
        let _apart_change = fake
            .files
            .insert(format!("capture {}", CHANGES.0), one_line_change(source));
        let _apart_report = fake.files.insert(
            format!("{report}/unviable.txt"),
            format!("{from_its_root}:1:1: replace f -> T with Default::default()\n"),
        );
        // The root's run tests no mutant here, so it writes no report.
        let _none = fake.files.remove(UNVIABLE_REPORT);
        let mut out = Vec::new();
        assert_eq!(
            run_steps(&mutation, &mut fake, &mut out),
            Ok(()),
            "{name}: mutated"
        );
        let said = String::from_utf8(out).expect("UTF-8");
        assert!(
            said.contains(&format!(
                "  no Rust file changed: no mutant to test\n  {dir} reached: every mutant of \
                 the {name}\n"
            )),
            "the root's diff leaves the {name} out; that workspace is tested whole: {said}"
        );
        assert!(
            fake.ran
                .contains(&crate::apart_mutants_command(workspace).line())
                && !fake.ran.iter().any(|line| line.contains("--in-diff")),
            "the {name}'s run, and none of the root's: {:?}",
            fake.ran
        );
        assert_eq!(
            fake.files.get(unviable).cloned(),
            Some(format!(
                "{source}:1:1: replace f -> T with Default::default()\n"
            )),
            "the {name}'s unviable mutants in a report of their own, from the root"
        );
        assert_eq!(
            fake.files.get(UNVIABLE_REPORT),
            None,
            "and none written for the root's run, which wrote none"
        );
        // Unchanged, it is not tested.
        let mut root_only = passing();
        let mut quiet = Vec::new();
        assert_eq!(run_steps(&mutation, &mut root_only, &mut quiet), Ok(()));
        assert!(
            !root_only
                .ran
                .contains(&crate::apart_mutants_command(workspace).line()),
            "a change of the root's crates only leaves the {name} untested"
        );
    }
}

#[test]
fn every_mutation_run_of_the_changes_is_followed_by_its_doc_test_pass() {
    let name = "crates/audio-core/src/block.rs:61:5: replace engine_block with ()";
    // A run that misses `name`, then the doc-test pass that catches it.
    let check = |mut fake: Fake, steps: &[Step], first: &crate::Cmd, report: &str, what: &str| {
        fake.refuse = Some(first.line());
        let _missed = fake
            .files
            .insert(format!("{report}/missed.txt"), format!("{name}\n"));
        let _caught = fake.files.insert(
            format!("{report}/doc-tests/mutants.out/caught.txt"),
            format!("{name}\n"),
        );
        let mut out = Vec::new();
        assert_eq!(run_steps(steps, &mut fake, &mut out), Ok(()), "{what}");
        let pass = crate::steps::doc_test_pass_command(first, report, &[name]);
        assert!(
            fake.ran.contains(&pass.line()),
            "{what}: the doc-test pass ran: {:?}",
            fake.ran
        );
        let said = String::from_utf8(out).expect("UTF-8");
        assert!(
            said.contains(&format!(
                "    {name}\n  caught with the doc tests: 1 mutant\n"
            )),
            "{what}: said: {said}"
        );
    };
    let root = crate::MUTANTS_OUT;
    check(
        passing(),
        &rust_mutation_of_changes(),
        &changes_mutants_command(FAKE_JOBS),
        root,
        "the changes",
    );
    let mut everything = passing();
    let _lock = everything.files.insert(
        format!("capture {}", CHANGES.0),
        one_line_change("Cargo.lock"),
    );
    check(
        everything,
        &rust_mutation_of_changes(),
        &crate::steps::tested_mutants_command(&["--workspace"], FAKE_JOBS),
        root,
        "every mutant of the workspace",
    );
    for (workspace, _, source, _, workspace_name, report, _) in APART {
        let mut apart = passing();
        let _apart_change = apart
            .files
            .insert(format!("capture {}", CHANGES.0), one_line_change(source));
        let _apart_unviable = apart
            .files
            .insert(format!("{report}/unviable.txt"), String::new());
        check(
            apart,
            &rust_mutation_of_changes(),
            &crate::apart_mutants_command(workspace),
            report,
            workspace_name,
        );
    }
    let mut lines = changed_lines_fake();
    let _changes = lines.files.insert(
        format!("capture {}", CHANGES.0),
        one_line_change("crates/audio-core/src/lib.rs"),
    );
    let _source = lines.files.insert(
        "crates/audio-core/src/lib.rs".to_owned(),
        "fn a() {}\n".to_owned(),
    );
    check(
        lines,
        &changed_lines_steps(),
        &changes_mutants_command(FAKE_JOBS),
        root,
        "the lines changed",
    );
}

/// The parts of the native check `paths` select, changed, each with the path that selects
/// it, when `reach` is what they widen to; the crates as [`crate::tests::NATIVE_METADATA`]
/// and the GPU workspace's build them.
fn native_selection(
    paths: &[&str],
    reach: &crate::changes::Reach,
) -> Vec<(crate::NativePart, String)> {
    let metadata = crate::merged_metadata(
        crate::tests::NATIVE_METADATA,
        &[crate::tests::GPU_METADATA.to_owned()],
    )
    .expect("merged");
    let closures = crate::changes::crate_closures(&metadata).expect("valid metadata");
    let changed: Vec<String> = paths.iter().map(|&path| path.to_owned()).collect();
    crate::NativePart::ALL
        .into_iter()
        .filter_map(|part| {
            crate::changes::native_reached(part, &changed, reach, &closures)
                .map(|(path, _why)| (part, path))
        })
        .collect()
}

#[test]
fn selects_each_native_part_by_the_inputs_of_the_crates_it_runs() {
    use crate::NativePart::{Audio, Gpu, Tests, Visual, Wgsl};
    let none = crate::changes::Reach::Crates(alloc::collections::BTreeMap::new());
    let at = |part, path: &str| (part, path.to_owned());
    for (paths, parts, why) in [
        (
            &["crates/audio-core/src/lib.rs"][..],
            vec![
                at(Tests, "crates/audio-core/src/lib.rs"),
                at(Audio, "crates/audio-core/src/lib.rs"),
            ],
            "a crate the native shell builds",
        ),
        (
            &["crates/fpenv/src/word.rs"],
            vec![
                at(Tests, "crates/fpenv/src/word.rs"),
                at(Audio, "crates/fpenv/src/word.rs"),
            ],
            "the floating-point mode itself",
        ),
        (
            &["conformance/references.json"],
            vec![
                at(Tests, "conformance/references.json"),
                at(Audio, "conformance/references.json"),
            ],
            "the native shell's test data",
        ),
        (
            &["crates/visual-cli/src/main.rs"],
            vec![
                at(Tests, "crates/visual-cli/src/main.rs"),
                at(Visual, "crates/visual-cli/src/main.rs"),
            ],
            "the visual tool alone",
        ),
        (
            &["conformance/visual/cases.json"],
            vec![
                at(Tests, "conformance/visual/cases.json"),
                at(Audio, "conformance/visual/cases.json"),
                at(Visual, "conformance/visual/cases.json"),
            ],
            "the visual corpus, below the audio shell's test data too",
        ),
        (
            &["crates/visual-core/src/image.rs"],
            vec![
                at(Tests, "crates/visual-core/src/image.rs"),
                at(Visual, "crates/visual-core/src/image.rs"),
                at(Gpu, "crates/visual-core/src/image.rs"),
            ],
            "the visual core, which the GPU workspace builds too",
        ),
        (
            &["crates/visual-gpu/Cargo.lock"],
            vec![at(Gpu, "crates/visual-gpu/Cargo.lock")],
            "the GPU workspace's own lock file",
        ),
        (
            &["tooling/wgsl/wgsl-test/src/lib.rs"],
            vec![at(Wgsl, "tooling/wgsl/wgsl-test/src/lib.rs")],
            "the WGSL tools, a workspace of their own",
        ),
        (
            &["spec/gpu-time-baseline.txt"],
            vec![at(Gpu, "spec/gpu-time-baseline.txt")],
            "the GPU's time baseline",
        ),
        (&["apps/roadmap/board.json"], vec![], "a file no part reads"),
        (
            &["crates/coordinator/src/lib.rs"],
            vec![at(Tests, "crates/coordinator/src/lib.rs")],
            "a crate of the root workspace no corpus's tool builds: its tests alone",
        ),
        (
            &[
                "README.md",
                "crates/visual-gpu/src/lib.rs",
                "crates/fpenv/src/lib.rs",
            ],
            vec![
                at(Tests, "crates/fpenv/src/lib.rs"),
                at(Audio, "crates/fpenv/src/lib.rs"),
                at(Gpu, "crates/visual-gpu/src/lib.rs"),
            ],
            "each part by the first path that selects it",
        ),
    ] {
        assert_eq!(native_selection(paths, &none), parts, "{why}");
    }
}

#[test]
fn selects_every_native_part_a_shared_input_widens_to() {
    use crate::NativePart::{Audio, Gpu, Tests, Visual, Wgsl};
    let at = |part, path: &str| (part, path.to_owned());
    let everything = crate::changes::Reach::Everything {
        path: "rust-toolchain.toml".to_owned(),
        unnarrowed: None,
    };
    assert_eq!(
        native_selection(&["rust-toolchain.toml"], &everything),
        [Tests, Audio, Visual, Wgsl, Gpu].map(|part| at(part, "rust-toolchain.toml")),
        "what every crate depends on selects every part"
    );
    let widened = crate::changes::Reach::Crates(alloc::collections::BTreeMap::from([(
        "visual-cli",
        "Cargo.lock".to_owned(),
    )]));
    assert_eq!(
        native_selection(&["README.md", "Cargo.lock"], &widened),
        [at(Tests, "Cargo.lock"), at(Visual, "Cargo.lock")],
        "a change widened to one of the part's crates"
    );
    // A lock change narrowed to xtask and to a part's crate: every part, as what builds xtask
    // (a rule over the reason the part's own crates would give).
    let both = crate::changes::Reach::Crates(alloc::collections::BTreeMap::from([
        ("xtask", "Cargo.lock".to_owned()),
        ("visual-cli", "Cargo.lock".to_owned()),
    ]));
    let metadata = crate::merged_metadata(
        crate::tests::NATIVE_METADATA,
        &[crate::tests::GPU_METADATA.to_owned()],
    )
    .expect("merged");
    let closures = crate::changes::crate_closures(&metadata).expect("valid metadata");
    let changed = ["README.md".to_owned(), "Cargo.lock".to_owned()];
    for part in crate::NativePart::ALL {
        assert_eq!(
            crate::changes::native_reached(part, &changed, &both, &closures),
            Some(("Cargo.lock".to_owned(), ", what builds xtask".to_owned())),
            "{part:?}"
        );
    }
}

/// The lines `native_parts` says for the changes `paths` (through the fake's diff since
/// the merge base), with what it selects.
fn native_said(fake: &mut Fake) -> (Result<Vec<crate::NativePart>, String>, String) {
    let mut out = Vec::new();
    let parts = crate::changes::native_host(fake)
        .and_then(|host| crate::changes::native_parts(fake, &mut out, NATIVE_COMMIT, &host))
        .map_err(|failure| failure.summary);
    (parts, String::from_utf8(out).expect("UTF-8"))
}

/// The commit the native check is told it checks: unlike the merge base, so that a line
/// naming one for the other shows.
const NATIVE_COMMIT: &str = "c0ffee0c0ffee0c0ffee0c0ffee0c0ffee0c0ffe";

#[test]
fn names_the_host_the_native_check_ran_on() {
    // Finding B29 of the fifth catch-up review of xtask and CI: the native check said what it
    // checked, never on which host, which is what it proves beyond CI.
    let base = INTEGRATION_BASE.1.trim();
    let mut linux = crate::tests::native_fake(&[]);
    let _host = linux.files.insert(
        format!("capture {}", HOST.0),
        HOST.1.replace(
            "host: aarch64-apple-darwin",
            "host: x86_64-unknown-linux-gnu",
        ),
    );
    // Another host is refused (choice 8 of the same review), before anything is said.
    assert_eq!(
        native_said(&mut linux),
        (
            Err(
                "the native check runs on aarch64-apple-darwin, the host CI cannot run, not on \
                 x86_64-unknown-linux-gnu"
                    .to_owned()
            ),
            String::new()
        )
    );
    let (_, said) = native_said(&mut crate::tests::native_fake(&[]));
    assert_eq!(
        said.lines().next(),
        Some(
            format!(
                "  the changes of {NATIVE_COMMIT} since {base} (merge base with origin/dev), \
                 on aarch64-apple-darwin"
            )
            .as_str()
        )
    );
    let mut hostless = crate::tests::native_fake(&[]);
    let _gone = hostless.files.remove(&format!("capture {}", HOST.0));
    assert_eq!(
        native_said(&mut hostless),
        (
            Err("cannot read the host of rustc: `rustc -vV` exited with code 1: failed".to_owned()),
            String::new()
        )
    );
}

#[test]
fn says_which_native_parts_the_changes_since_the_integration_branch_reach() {
    use crate::NativePart::{Audio, Gpu, Tests, Visual, Wgsl};
    let base = INTEGRATION_BASE.1.trim();
    let head = format!(
        "  the changes of {NATIVE_COMMIT} since {base} (merge base with origin/dev), on \
         aarch64-apple-darwin\n"
    );
    // Why a lock that cannot be narrowed selects every part, as the default check says it.
    let unreadable_lock: String = ["Rust tests", "audio", "visual", "WGSL", "GPU"]
        .map(|part| {
            format!(
                "  Cargo.lock changed and cannot be narrowed (cannot read Cargo.lock at the merge \
                 base {base}: `git ls-tree --name-only {base} -- Cargo.lock` exited with code 1: \
                 failed), what every test depends on: the {part} part runs\n"
            )
        })
        .concat();
    for (paths, parts, lines, what) in [
        (
            vec!["crates/visual-gpu/src/lib.rs", "crates/fpenv/src/new.rs"],
            vec![Tests, Audio, Gpu],
            "  crates/fpenv/src/new.rs changed: the Rust tests part runs\n  \
             crates/fpenv/src/new.rs changed: the audio part runs\n  \
             no change reaches the visual part: not run\n  \
             no change reaches the WGSL part: not run\n  \
             crates/visual-gpu/src/lib.rs changed: the GPU part runs\n",
            "the crates of two parts",
        ),
        (
            vec![],
            vec![],
            "  no change reaches the Rust tests part: not run\n  \
             no change reaches the audio part: not run\n  \
             no change reaches the visual part: not run\n  \
             no change reaches the WGSL part: not run\n  \
             no change reaches the GPU part: not run\n",
            "no change",
        ),
        (
            vec!["README.md", "crates/xtask/src/actions.rs"],
            vec![Tests, Audio, Visual, Wgsl, Gpu],
            "  crates/xtask/src/actions.rs changed, the mutation rules: the Rust tests part runs\n  \
             crates/xtask/src/actions.rs changed, the mutation rules: the audio part runs\n  \
             crates/xtask/src/actions.rs changed, the mutation rules: the visual part runs\n  \
             crates/xtask/src/actions.rs changed, the mutation rules: the WGSL part runs\n  \
             crates/xtask/src/actions.rs changed, the mutation rules: the GPU part runs\n",
            "what decides xtask's checks, and why",
        ),
        (
            vec!["crates/xtask/Cargo.toml"],
            vec![Tests, Audio, Visual, Wgsl, Gpu],
            "  crates/xtask/Cargo.toml changed, what builds xtask: the Rust tests part runs\n  \
             crates/xtask/Cargo.toml changed, what builds xtask: the audio part runs\n  \
             crates/xtask/Cargo.toml changed, what builds xtask: the visual part runs\n  \
             crates/xtask/Cargo.toml changed, what builds xtask: the WGSL part runs\n  \
             crates/xtask/Cargo.toml changed, what builds xtask: the GPU part runs\n",
            "xtask's build",
        ),
        (
            vec!["Cargo.lock"],
            vec![Tests, Audio, Visual, Wgsl, Gpu],
            &unreadable_lock,
            "a lock whose base cannot be read",
        ),
        (
            // Through `reach`, which widens what every test depends on to every crate.
            vec!["rust-toolchain.toml"],
            vec![Tests, Audio, Visual, Wgsl, Gpu],
            "  rust-toolchain.toml changed, what every test depends on: the Rust tests part runs\n  \
             rust-toolchain.toml changed, what every test depends on: the audio part runs\n  \
             rust-toolchain.toml changed, what every test depends on: the visual part runs\n  \
             rust-toolchain.toml changed, what every test depends on: the WGSL part runs\n  \
             rust-toolchain.toml changed, what every test depends on: the GPU part runs\n",
            "the toolchain",
        ),
    ] {
        let (selected, said) = native_said(&mut crate::tests::native_fake(&paths));
        assert_eq!(selected, Ok(parts), "{what}");
        assert_eq!(said, format!("{head}{lines}"), "{what}: each part said");
    }
}

#[test]
fn stops_at_the_first_native_line_it_cannot_write() {
    // The base and the audio part's line said, then the next fails: a part that runs, then
    // one that does not.
    for (lines, what) in [(1, "the audio part's line"), (2, "the visual part's line")] {
        let mut fake = crate::tests::native_fake(&["crates/fpenv/src/lib.rs"]);
        assert_eq!(
            crate::changes::native_parts(
                &mut fake,
                &mut crate::tests::Limited(lines),
                NATIVE_COMMIT,
                "aarch64-apple-darwin"
            )
            .map_err(|failure| failure.summary),
            Err("cannot write to stdout: closed".to_owned()),
            "{what}"
        );
    }
}

#[test]
fn says_a_changed_path_with_control_characters_escaped() {
    let base = INTEGRATION_BASE.1.trim();
    let mut fake = crate::tests::native_fake(&[]);
    let _scripted = fake.files.insert(
        format!("capture git diff --no-color --name-only -z --no-renames {base}"),
        "crates/fpenv/src/a\u{1b}b\nc\u{9b}d.rs\0".to_owned(),
    );
    let (selected, said) = native_said(&mut fake);
    assert_eq!(
        selected,
        Ok(vec![crate::NativePart::Tests, crate::NativePart::Audio]),
        "selected"
    );
    assert_eq!(
        said.lines().nth(1),
        Some(r"  crates/fpenv/src/a\u{1b}b\u{a}c\u{9b}d.rs changed: the Rust tests part runs"),
        "the path's escape, line break and C1 control neutralized: {said}"
    );
}

#[test]
fn says_why_it_cannot_select_the_native_parts() {
    let base = INTEGRATION_BASE.1.trim();
    let metadata = format!(
        "capture {}",
        crate::metadata_command(crate::CargoWorkspace::Root).line()
    );
    for (missing, reason) in [
        (
            vec![format!("capture {}", INTEGRATION_REFS.0)],
            format!(
                "cannot list the branches to read the changes of the native check from: `{}` \
                 exited with code 1: failed",
                INTEGRATION_REFS.0
            ),
        ),
        (
            vec![metadata.clone()],
            format!(
                "cannot list the crates: `{}` exited with code 1: failed",
                metadata.trim_start_matches("capture ")
            ),
        ),
    ] {
        let mut fake = crate::tests::native_fake(&["crates/fpenv/src/lib.rs"]);
        for key in &missing {
            let _removed = fake.files.remove(key);
        }
        assert_eq!(
            crate::changes::native_parts(
                &mut fake,
                &mut Vec::new(),
                NATIVE_COMMIT,
                "aarch64-apple-darwin"
            )
            .map_err(|failure| failure.summary),
            Err(reason),
            "{missing:?} ({base})"
        );
    }
    // The changes, the GPU workspace's crates: a command that cannot start.
    let changes = format!("git diff --no-color --name-only -z --no-renames {base}");
    let gpu =
        crate::metadata_command(crate::CargoWorkspace::Apart(crate::ApartWorkspace::Gpu)).line();
    for (broken, what) in [(changes, "list the changes"), (gpu, "list the crates")] {
        let mut fake = crate::tests::native_fake(&["crates/fpenv/src/lib.rs"]);
        fake.broken = Some(broken.clone());
        let failed = crate::changes::native_parts(
            &mut fake,
            &mut Vec::new(),
            NATIVE_COMMIT,
            "aarch64-apple-darwin",
        )
        .map_err(|failure| failure.summary);
        assert_eq!(
            failed,
            Err(format!("cannot {what}: cannot run `{broken}`: not found")),
            "{broken}"
        );
    }
    assert_eq!(
        crate::changes::native_parts(
            &mut crate::tests::native_fake(&[]),
            &mut crate::tests::Broken,
            NATIVE_COMMIT,
            "aarch64-apple-darwin"
        )
        .map_err(|failure| failure.summary),
        Err("cannot write to stdout: closed".to_owned()),
        "stdout broken"
    );
}

#[test]
fn selects_every_native_part_when_what_decides_the_checks_changes() {
    use crate::NativePart::{Audio, Gpu, Tests, Visual, Wgsl};
    let none = crate::changes::Reach::Crates(alloc::collections::BTreeMap::new());
    // Every file of xtask's own code, the reviews of unviable mutants the GPU part's gate
    // reads, and the Cargo configuration: the rule of the mutation proof record.
    for source in [
        "crates/xtask/src/steps.rs",
        "crates/xtask/src/changes.rs",
        "crates/xtask/src/cli.rs",
        "crates/xtask/src/actions.rs",
        "crates/xtask/src/workspace.rs",
        "mutants-unviable.txt",
        ".cargo/config.toml",
    ] {
        assert_eq!(
            native_selection(&["README.md", source], &none),
            [Tests, Audio, Visual, Wgsl, Gpu].map(|part| (part, source.to_owned())),
            "{source}"
        );
    }
    assert_eq!(
        native_selection(&["crates/xtask/src/steps_tests.rs", "README.md"], &none),
        [(Tests, "crates/xtask/src/steps_tests.rs".to_owned())],
        "a test file of xtask, a crate of the root workspace: its tests alone; and a file \
         no part reads"
    );
}

#[test]
fn reads_a_section_path_and_a_lock_value_only_where_written_so() {
    use crate::changes::{lock_value, section_path};
    assert_eq!(
        section_path("a/x/y b/x/y"),
        Some("x/y"),
        "a path, the same twice"
    );
    // Its half falls inside the `€`: no path is cut there.
    assert_eq!(
        section_path("a/\u{20ac} b/xx"),
        None,
        "split inside a character"
    );
    assert_eq!(section_path("a/x b/y"), None, "two paths");
    assert_eq!(
        lock_value("name = \"x\"", "name"),
        Some("x"),
        "the key's value"
    );
    assert_eq!(lock_value("version = \"1\"", "name"), None, "another key");
}

/// A scenario of the harness: its name, the steps it runs and the passing fake it runs them on.
type Scenario<'a> = (&'a str, &'a [Step], &'a dyn Fn() -> Fake);

#[test]
fn stops_each_mutation_of_the_changes_at_whichever_call_fails() {
    // The harness of the whole checks, over the paths of the mutation of the changes that
    // only these scenarios reach: a valid proof record, one a dependency's change undoes,
    // the GPU workspace reached, the lines changed alone, and the GPU's lines among them.
    let plan = one_line_change("crates/audio-core/src/plan.rs");
    let proven = || proven_fake(&proof_record(PROVEN[2]), &plan);
    let linked = || {
        let mut fake = proven();
        drop(fake.files.insert(
            format!(
                "capture {}",
                crate::metadata_command(crate::CargoWorkspace::Root).line()
            ),
            closure_metadata(true),
        ));
        fake
    };
    let gpu_change = |mut fake: Fake| {
        let _gpu_change = fake.files.insert(
            format!("capture {}", CHANGES.0),
            one_line_change("crates/visual-gpu/src/lib.rs"),
        );
        fake
    };
    let gpu_reached = || {
        let mut fake = gpu_change(passing());
        let _gpu_report = fake.files.insert(
            format!("{}/mutants.out/unviable.txt", crate::GPU_MUTANTS_OUT),
            "src/lib.rs:1:1: replace f -> T with Default::default()\n".to_owned(),
        );
        let _none = fake.files.remove(UNVIABLE_REPORT);
        fake
    };
    let gpu_lines = || gpu_change(changed_lines_fake());
    let mutation = rust_mutation_of_changes();
    let first: Vec<Step> = mutation.iter().take(1).cloned().collect();
    let lines = changed_lines_steps();
    let new_source = || {
        let mut fake = passing();
        let _changes = fake
            .files
            .insert(format!("capture {}", CHANGES.0), String::new());
        let _listed = fake.files.insert(
            format!("capture {}", NEW_RUST_FILES.0),
            "crates/audio-core/src/plan.rs\0crates/audio-core/src/plan_tests.rs\0".to_owned(),
        );
        for (path, text) in [
            ("crates/audio-core/src/plan.rs", declares("plan_tests.rs")),
            (
                "crates/audio-core/src/plan_tests.rs",
                "fn t() {}\n".to_owned(),
            ),
        ] {
            let _source = fake.files.insert(path.to_owned(), text);
        }
        fake
    };
    let other_base = || {
        let mut record = proof_record(PROVEN[2]);
        record.base = "4".repeat(40);
        proven_fake(&record, "")
    };
    let rules_changed = || {
        proven_fake(
            &proof_record(PROVEN[2]),
            &one_line_change("crates/xtask/src/lib.rs"),
        )
    };
    // Git's common directory not found: no record is read, and the check says so.
    let no_record = || Fake {
        fail: Some("git rev-parse --git-common-dir".to_owned()),
        ..passing()
    };
    let scenarios: [Scenario<'_>; 10] = [
        ("a new source tested whole", &mutation, &new_source),
        ("a record of another base", &mutation, &other_base),
        ("a record whose rules changed", &mutation, &rules_changed),
        ("no record to read", &mutation, &no_record),
        ("a valid proof record", &mutation, &proven),
        ("a record a dependency's change undoes", &mutation, &linked),
        ("the GPU workspace reached", &first, &gpu_reached),
        ("the lines changed", &lines, &changed_lines_fake),
        ("the GPU's lines changed", &lines, &gpu_lines),
        ("the changes", &mutation, &passing),
    ];
    let unnamed: Vec<String> = scenarios
        .iter()
        .flat_map(|(label, steps, fake)| crate::tests::unrefused(label, steps, *fake))
        .collect();
    assert_eq!(
        unnamed,
        Vec::<String>::new(),
        "each broken call refused or said"
    );
}

#[test]
fn stops_selecting_the_native_parts_at_whichever_call_fails() {
    // The harness of the whole checks over the selection of the native parts: changes
    // reaching parts, and changes reaching none.
    let select = |runner: &mut Fake, out: &mut dyn std::io::Write| {
        crate::changes::native_parts(runner, out, NATIVE_COMMIT, "aarch64-apple-darwin").map(drop)
    };
    let unnamed: Vec<String> = [
        &[
            "crates/audio-core/src/lib.rs",
            "crates/visual-gpu/src/lib.rs",
        ][..],
        &["README.md"],
    ]
    .iter()
    .flat_map(|paths| {
        crate::tests::unrefused_by(&format!("{paths:?}"), &select, &|| {
            crate::tests::native_fake(paths)
        })
    })
    .collect();
    assert_eq!(
        unnamed,
        Vec::<String>::new(),
        "each broken call refused or said"
    );
    // Metadata whose crate lists a dependency without a name: the selection refuses it.
    let mut unnamed_dependency = crate::tests::native_fake(&["README.md"]);
    let _metadata = unnamed_dependency.files.insert(
        format!(
            "capture {}",
            crate::metadata_command(crate::CargoWorkspace::Root).line()
        ),
        r#"{"workspace_root":"/r","packages":[{"name":"audio-core","dependencies":[{}]}]}"#
            .to_owned(),
    );
    assert_eq!(
        native_said(&mut unnamed_dependency).0,
        Err("cargo metadata lists a dependency without a name".to_owned()),
        "a dependency without a name"
    );
}

#[test]
fn stops_each_widened_mutation_at_whichever_call_fails() {
    // The harness of the whole checks over the changes that widen the mutation: a unit test
    // no source declares, and a shared input.
    let changed = |paths: &[&str]| {
        let mut fake = passing();
        let _changes = fake.files.insert(
            format!("capture {}", CHANGES.0),
            paths.iter().map(|path| one_line_change(path)).collect(),
        );
        for path in [
            "crates/audio-core/src/lib.rs",
            "crates/audio-core/src/orphan_tests.rs",
        ] {
            let _source = fake.files.insert(path.to_owned(), "fn a() {}\n".to_owned());
        }
        fake
    };
    // A unit test no source declares: its crate is mutated whole, and said so.
    let orphan = || changed(&["crates/audio-core/src/orphan_tests.rs"]);
    // A shared input changed: every Rust mutant, and said so.
    let shared = || changed(&["rust-toolchain.toml"]);
    let mutation = rust_mutation_of_changes();
    let mut unnamed = crate::tests::unrefused("a unit test no source declares", &mutation, &orphan);
    unnamed.extend(crate::tests::unrefused(
        "a shared input changed",
        &mutation,
        &shared,
    ));
    assert_eq!(
        unnamed,
        Vec::<String>::new(),
        "each broken call refused or said"
    );
}

/// The lock of the lock tests ([`lock_text`]) with every crate of the workspace at `version`
/// (none of [`LOCKED_REGISTRY`] is at 0.1.0) and `registry` as its registry packages.
fn lock_at(version: &str, registry: &[Registered<'_>]) -> String {
    lock_text(&LOCKED_WORKSPACE, registry)
        .replace("version = \"0.1.0\"", &format!("version = \"{version}\""))
}

/// A manifest at `version`, in its workspace's shared package fields and its own package,
/// with `rest` after them.
fn manifest_at(version: &str, rest: &str) -> String {
    format!(
        "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.package]\nversion = \"{version}\"\n\
         edition = \"2024\"\n\n[package]\nname = \"x\"\nversion = \"{version}\"\n{rest}"
    )
}

/// A dependency table of [`manifest_at`] with a version of its own.
const SERDE_TABLE: &str = "\n[dependencies.serde]\nversion = \"1.0.0\"\n";

#[test]
fn tells_a_manifest_changed_in_the_workspaces_own_versions_alone() {
    use crate::changes::versions_alone;
    let base = manifest_at("0.15.0", SERDE_TABLE);
    let bumped = manifest_at("0.16.0", SERDE_TABLE);
    assert!(
        versions_alone("Cargo.toml", &base, &bumped),
        "both tables' versions, as a version commit writes them"
    );
    assert!(
        versions_alone(
            "Cargo.toml",
            &base,
            &base.replacen("version = \"0.15.0\"", "version = \"0.16.0\"", 1)
        ),
        "the workspace's alone"
    );
    assert!(
        versions_alone(
            "Cargo.toml",
            &base,
            &base.replace(
                "name = \"x\"\nversion = \"0.15.0\"",
                "name = \"x\"\nversion = \"0.16.0\""
            )
        ),
        "the package's alone"
    );
    for (other, why) in [
        (base.clone(), "nothing changed"),
        (
            manifest_at("0.16.0", &SERDE_TABLE.replace("1.0.0", "1.0.1")),
            "a dependency's version too",
        ),
        (
            base.replace("1.0.0", "1.0.1"),
            "a dependency table's version alone",
        ),
        (
            bumped.replace("edition = \"2024\"", "edition = \"2021\""),
            "another field of the table too",
        ),
        (
            base.replacen("version = \"0.15.0\"", " version = \"0.16.0\"", 1),
            "a version line not as written",
        ),
        (
            base.replacen("version = \"0.15.0\"", "version = 16", 1),
            "a version that is no string",
        ),
        (format!("{bumped}\n"), "a line added"),
        (
            bumped.replace("[workspace.package]", "[workspace.packages]"),
            "a table header",
        ),
    ] {
        assert!(!versions_alone("Cargo.toml", &base, &other), "{why}");
        assert!(
            !versions_alone("Cargo.toml", &other, &base),
            "{why}, the other way"
        );
    }
    assert!(
        !versions_alone("Cargo.toml", "version = \"1\"\n", "version = \"2\"\n"),
        "a version line in no table"
    );
    assert!(
        !versions_alone("build.rs", &base, &bumped),
        "a file that is neither a manifest nor a lock file"
    );
}

#[test]
fn tells_a_lock_file_changed_in_the_workspaces_own_versions_alone() {
    use crate::changes::versions_alone;
    let base = lock_at("0.15.0", &LOCKED_REGISTRY);
    assert!(
        versions_alone("Cargo.lock", &base, &lock_at("0.16.0", &LOCKED_REGISTRY)),
        "a version commit's lock"
    );
    let mut checksum = LOCKED_REGISTRY.to_vec();
    checksum[0] = ("libm", "0.2.16", "c9", &[]);
    let mut version = LOCKED_REGISTRY.to_vec();
    version[4] = ("itoa", "1.0.1", "c5", &[]);
    let mut source = LOCKED_REGISTRY.to_vec();
    source[3] = ("serde_json", "1.0.0", "c4", &[]);
    let duplicated =
        |lock: &str| format!("{lock}\n[[package]]\nname = \"audio-core\"\nversion = \"0.9.0\"\n");
    for (other, why) in [
        (base.clone(), "nothing changed"),
        (lock_at("0.16.0", &checksum), "a third-party checksum too"),
        (lock_at("0.16.0", &version), "a third-party version too"),
        (lock_at("0.16.0", &source), "a third-party package's dependencies too"),
        (
            lock_at("0.16.0", &LOCKED_REGISTRY).replacen(" \"libm\",", " \"rand\",", 1),
            "a workspace crate's dependencies too",
        ),
        (
            lock_at("0.16.0", &LOCKED_REGISTRY).replacen(
                "version = \"0.16.0\"",
                "version = \"0.16.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"c0\"",
                1,
            ),
            "a workspace crate now from the registry",
        ),
        (
            duplicated(&lock_at("0.16.0", &LOCKED_REGISTRY)),
            "two crates of no source by one name",
        ),
        ("nonsense\n".to_owned(), "a lock not as Cargo writes it"),
    ] {
        assert!(!versions_alone("Cargo.lock", &base, &other), "{why}");
        assert!(!versions_alone("Cargo.lock", &other, &base), "{why}, the other way");
    }
    assert!(
        !versions_alone(
            "Cargo.lock",
            &duplicated(&base),
            &duplicated(&lock_at("0.16.0", &LOCKED_REGISTRY))
        ),
        "two crates of no source by one name on both sides"
    );
    assert!(
        !versions_alone("Cargo.toml", &base, &lock_at("0.16.0", &LOCKED_REGISTRY)),
        "a lock file's text read as a manifest's"
    );
}

/// A passing fake whose base holds `before` at `path`, and whose tree holds `now`.
fn file_fake(path: &str, before: &str, now: &str) -> Fake {
    let mut fake = passing();
    let base = MERGE_BASE.1.trim();
    for (key, value) in [
        (
            format!("capture git ls-tree --name-only {base} -- {path}"),
            format!("{path}\n"),
        ),
        (format!("capture git show {base}:{path}"), before.to_owned()),
        (path.to_owned(), now.to_owned()),
    ] {
        drop(fake.files.insert(key, value));
    }
    fake
}

#[test]
fn leaves_out_a_version_commit_read_through_real_git_and_keeps_any_other_change() {
    let dir = scratch("version-commit-git");
    let write = |manifest: &str, lock: &str| {
        std::fs::write(dir.join("Cargo.toml"), manifest).expect("the manifest");
        std::fs::write(dir.join("Cargo.lock"), lock).expect("the lock file");
    };
    write(
        &manifest_at("0.15.0", SERDE_TABLE),
        &lock_at("0.15.0", &LOCKED_REGISTRY),
    );
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "."]);
    let _commit = hermetic_git(&dir, &["commit", "--quiet", "-m", "base"]);
    let mut version = LOCKED_REGISTRY.to_vec();
    version[4] = ("itoa", "1.0.1", "c5", &[]);
    for (manifest, lock, reaching, why) in [
        (
            manifest_at("0.16.0", SERDE_TABLE),
            lock_at("0.16.0", &LOCKED_REGISTRY),
            "",
            "a version commit",
        ),
        (
            manifest_at("0.16.0", &SERDE_TABLE.replace("1.0.0", "1.0.1")),
            lock_at("0.16.0", &LOCKED_REGISTRY),
            "Cargo.toml",
            "a dependency bumped in the manifest too",
        ),
        (
            manifest_at("0.16.0", SERDE_TABLE),
            lock_at("0.16.0", &version),
            "Cargo.lock",
            "a dependency bumped in the lock file too",
        ),
    ] {
        write(&manifest, &lock);
        let mut runner = SystemRunner {
            root: dir.to_path_buf(),
            env: &HERMETIC,
            jobs: Ok(None),
        };
        let changed = crate::changes::changed_since(&mut runner, "HEAD").expect("the changes");
        assert_eq!(
            changed,
            ["Cargo.lock", "Cargo.toml"],
            "{why}: git's changes"
        );
        let (widening, versions) =
            crate::changes::widening_paths(&mut runner, "HEAD", changed.iter().map(String::as_str));
        let left_out: Vec<&str> = changed
            .iter()
            .map(String::as_str)
            .filter(|path| *path != reaching)
            .collect();
        assert_eq!(
            (widening.join("|"), versions),
            (reaching.to_owned(), left_out),
            "{why}"
        );
    }
}

#[test]
fn reads_the_versions_alone_in_the_cargo_files_of_a_workspace_and_its_crates() {
    let base = MERGE_BASE.1.trim();
    let manifests = [
        manifest_at("0.15.0", SERDE_TABLE),
        manifest_at("0.16.0", SERDE_TABLE),
    ];
    let locks = [
        lock_at("0.15.0", &LOCKED_REGISTRY),
        lock_at("0.16.0", &LOCKED_REGISTRY),
    ];
    for (path, [before, now], expected) in [
        ("Cargo.toml", &manifests, true),
        ("Cargo.lock", &locks, true),
        ("crates/audio-core/Cargo.toml", &manifests, true),
        ("crates/visual-gpu/Cargo.toml", &manifests, true),
        ("crates/visual-gpu/Cargo.lock", &locks, true),
        ("crates/audio-core/Cargo.lock", &locks, false),
        (
            "crates/xtask/tests/fixtures/workspace/Cargo.toml",
            &manifests,
            false,
        ),
        (
            "crates/xtask/tests/fixtures/workspace/Cargo.lock",
            &locks,
            false,
        ),
        ("tooling/Cargo.toml", &manifests, false),
        (
            "Cargo.toml",
            &[manifests[0].clone(), manifests[0].replace("2024", "2021")],
            false,
        ),
        (
            "Cargo.lock",
            &[locks[0].clone(), lock_text(&LOCKED_WORKSPACE, &[])],
            false,
        ),
        ("Cargo.toml", &locks, false),
    ] {
        let mut fake = file_fake(path, before, now);
        assert_eq!(
            crate::changes::version_change(&mut fake, base, path),
            expected,
            "{path}"
        );
    }
    let mut unreadable = file_fake("Cargo.lock", &locks[0], &locks[1]);
    drop(unreadable.files.remove("Cargo.lock"));
    assert!(
        !crate::changes::version_change(&mut unreadable, base, "Cargo.lock"),
        "a file that cannot be read here"
    );
    let mut missing = file_fake("Cargo.lock", &locks[0], &locks[1]);
    drop(missing.files.insert(
        format!("capture git ls-tree --name-only {base} -- Cargo.lock"),
        String::new(),
    ));
    assert!(
        !crate::changes::version_change(&mut missing, base, "Cargo.lock"),
        "a file missing at the base"
    );
}

#[test]
fn widens_no_crate_for_a_version_commit_and_says_so() {
    let base = MERGE_BASE.1.trim();
    let change = [one_line_change("Cargo.lock"), one_line_change("Cargo.toml")].concat();
    let mut fake = locked_fake(&LOCKED_REGISTRY, &change);
    for (key, value) in [
        (
            format!("capture git show {base}:Cargo.lock"),
            lock_at("0.15.0", &LOCKED_REGISTRY),
        ),
        ("Cargo.lock".to_owned(), lock_at("0.16.0", &LOCKED_REGISTRY)),
        (
            format!("capture git ls-tree --name-only {base} -- Cargo.toml"),
            "Cargo.toml\n".to_owned(),
        ),
        (
            format!("capture git show {base}:Cargo.toml"),
            manifest_at("0.15.0", SERDE_TABLE),
        ),
        ("Cargo.toml".to_owned(), manifest_at("0.16.0", SERDE_TABLE)),
    ] {
        drop(fake.files.insert(key, value));
    }
    let said = mutate_changes(&mut fake);
    for path in ["Cargo.lock", "Cargo.toml"] {
        assert!(
            said.contains(&format!(
                "  {path} changed in the versions of the workspaces' own crates and packages \
                 alone: it widens to no crate or package\n"
            )),
            "{path}: {said}"
        );
    }
    assert!(
        !said.contains("every Rust mutant") && !said.contains("every mutant of"),
        "no crate widened: {said}"
    );
    assert_eq!(
        fake.files.get(CHANGES_DIFF).cloned(),
        None,
        "no Rust line changed, no crate widened: nothing to mutate"
    );
    let mut bumped = LOCKED_REGISTRY.to_vec();
    bumped[4] = ("itoa", "1.0.1", "c5", &[]);
    drop(
        fake.files
            .insert("Cargo.lock".to_owned(), lock_at("0.16.0", &bumped)),
    );
    let widened = mutate_changes(&mut fake);
    assert!(
        widened.contains("  Cargo.lock changed: every mutant of xtask\n")
            && widened.contains(
                "  Cargo.toml changed in the versions of the workspaces' own crates and \
                 packages alone"
            ),
        "a version commit with a dependency changed widens as that change does: {widened}"
    );
}

#[test]
fn keeps_every_crate_a_record_proves_across_a_version_commit() {
    let mut fake = proven_fake(&proof_record(PROVEN[2]), &one_line_change("Cargo.lock"));
    for (key, value) in [
        (
            format!(
                "capture git ls-tree --name-only {} -- Cargo.lock",
                PROVEN[0]
            ),
            "Cargo.lock\n".to_owned(),
        ),
        (
            format!("capture git show {}:Cargo.lock", PROVEN[0]),
            lock_at("0.15.0", &LOCKED_REGISTRY),
        ),
        ("Cargo.lock".to_owned(), lock_at("0.16.0", &LOCKED_REGISTRY)),
    ] {
        drop(fake.files.insert(key, value));
    }
    let said = mutate_changes(&mut fake);
    assert!(
        said.contains(&proven_line("audio-core"))
            && said.contains(&proven_line("audio-hash"))
            && !said.contains("ignored the mutation proof record"),
        "the record still proves every crate a version alone reaches: {said}"
    );
}

/// A `package.json` at `version`, as every one of the pnpm workspace writes it: one key a
/// line, the version the second, `test` its script.
fn package_at(version: &str, test: &str) -> String {
    format!(
        "{{\n  \"name\": \"x\",\n  \"version\": \"{version}\",\n  \"scripts\": {{\n    \"test\": \"{test}\"\n  }}\n}}\n"
    )
}

#[test]
fn reads_a_package_version_in_the_one_spelling_every_package_json_uses() {
    use crate::changes::package_version;
    assert_eq!(
        package_version("  \"version\": \"0.32.1\","),
        Some("0.32.1")
    );
    assert_eq!(
        package_version("  \"version\": \"10.0.255\","),
        Some("10.0.255")
    );
    for line in [
        "  \"version\":\"0.32.1\",",
        "  \"version\" : \"0.32.1\",",
        "    \"version\": \"0.32.1\",",
        "\t\"version\": \"0.32.1\",",
        "  \"version\": \"0.32.1\"",
        "  \"version\": \"0.32.1\", ",
        "  \"version\": \"0.32\",",
        "  \"version\": \"0.32.1.0\",",
        "  \"version\": \"0.32.1-rc.1\",",
        "  \"version\": \"v0.32.1\",",
        "  \"version\": \"0..1\",",
        "  \"version\": \"0.32.x\",",
        "  \"version\": \"\",",
        "  \"Version\": \"0.32.1\",",
        "  \"name\": \"0.32.1\",",
        "  'version': '0.32.1',",
    ] {
        assert_eq!(package_version(line), None, "{line}");
    }
}

#[test]
fn tells_a_package_json_changed_in_its_version_alone() {
    use crate::changes::versions_alone;
    let base = package_at("0.15.0", "vitest run");
    assert!(
        versions_alone("package.json", &base, &package_at("0.16.0", "vitest run")),
        "its version, as a version commit writes it"
    );
    for (now, why) in [
        (base.clone(), "no change"),
        (
            package_at("0.15.0", "vitest run --coverage"),
            "a script alone",
        ),
        (
            package_at("0.16.0", "vitest run --coverage"),
            "a script with the version",
        ),
        (base.replace("\"x\"", "\"y\""), "its name"),
        (package_at("0.16", "vitest run"), "a version not as written"),
        (
            package_at("0.16.0", "vitest run").replace("  \"version\": ", "  \"version\":"),
            "a version line written otherwise",
        ),
        (
            package_at("0.16.0", "vitest run").replace("\n}\n", ",\n  \"private\": true\n}\n"),
            "a field added",
        ),
        (
            package_at("0.16.0", "vitest run").replace("{\n  \"name\"", "{\n\n  \"name\""),
            "a line added",
        ),
        (
            package_at("0.16.0", "vitest run").replace("\"test\": ", "\"test\":  "),
            "spacing changed elsewhere",
        ),
    ] {
        assert!(!versions_alone("package.json", &base, &now), "{why}");
    }
    assert!(
        !versions_alone("Cargo.toml", &base, &package_at("0.16.0", "vitest run")),
        "read as a manifest of Cargo, it is none"
    );
}

#[test]
fn reads_the_version_alone_in_every_package_json_of_the_workspace_and_no_other_file() {
    let base = MERGE_BASE.1.trim();
    let manifests = [
        package_at("0.15.0", "vitest run"),
        package_at("0.16.0", "vitest run"),
    ];
    for (path, expected) in [
        ("package.json", true),
        ("apps/roadmap/package.json", true),
        ("bindings/audio-wasm/package.json", true),
        ("tooling/config/package.json", true),
        ("tooling/config/test/policy/package.json", false),
        ("apps/roadmap/tsconfig.json", false),
        ("apps/package.json", false),
    ] {
        let mut fake = file_fake(path, &manifests[0], &manifests[1]);
        assert_eq!(
            crate::changes::version_change(&mut fake, base, path),
            expected,
            "{path}"
        );
    }
}

#[test]
fn leaves_out_a_package_version_commit_read_through_real_git_and_keeps_any_other_change() {
    let dir = scratch("package-version-commit-git");
    let roadmap = dir.join("apps/roadmap");
    std::fs::create_dir_all(&roadmap).expect("the package's directory");
    let write = |root: &str, package: &str| {
        std::fs::write(dir.join("package.json"), root).expect("the root's manifest");
        std::fs::write(roadmap.join("package.json"), package).expect("the package's manifest");
    };
    write(
        &package_at("0.15.0", "pnpm -r test"),
        &package_at("0.15.0", "vitest run"),
    );
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "."]);
    let _commit = hermetic_git(&dir, &["commit", "--quiet", "-m", "base"]);
    for (root, package, reaching, why) in [
        (
            package_at("0.16.0", "pnpm -r test"),
            package_at("0.16.0", "vitest run"),
            "",
            "a version commit",
        ),
        (
            package_at("0.16.0", "pnpm -r test --bail"),
            package_at("0.16.0", "vitest run"),
            "package.json",
            "a script of the root changed too",
        ),
        (
            package_at("0.16.0", "pnpm -r test"),
            package_at("0.16.0", "vitest run --coverage"),
            "apps/roadmap/package.json",
            "a script of the package changed too",
        ),
    ] {
        write(&root, &package);
        let mut runner = SystemRunner {
            root: dir.to_path_buf(),
            env: &HERMETIC,
            jobs: Ok(None),
        };
        let changed = crate::changes::changed_since(&mut runner, "HEAD").expect("the changes");
        assert_eq!(
            changed,
            ["apps/roadmap/package.json", "package.json"],
            "{why}: git's changes"
        );
        let (widening, versions) =
            crate::changes::widening_paths(&mut runner, "HEAD", changed.iter().map(String::as_str));
        let left_out: Vec<&str> = changed
            .iter()
            .map(String::as_str)
            .filter(|path| *path != reaching)
            .collect();
        assert_eq!(
            (widening.join("|"), versions),
            (reaching.to_owned(), left_out),
            "{why}"
        );
    }
}

#[test]
fn lists_the_untracked_files_in_batches_under_half_a_message() {
    use crate::changes::{LISTING_BYTES, listing_batches};
    // `git ls-files -z --others --exclude-per-directory=.gitignore --`, 62 bytes, then a
    // space before each path.
    let opening = 62_usize;
    assert_eq!(
        LISTING_BYTES, 500,
        "half of a message's 1,000 characters, in bytes"
    );
    let room = LISTING_BYTES - opening - 1;
    let filling = "f".repeat(room);
    let tail = "x".repeat(room - 2);
    assert_eq!(
        listing_batches(&[], LISTING_BYTES),
        Vec::<Vec<&str>>::new(),
        "nothing, no command"
    );
    assert_eq!(
        listing_batches(&[filling.as_str()], LISTING_BYTES),
        vec![vec![filling.as_str()]],
        "a batch exactly at the limit"
    );
    assert_eq!(
        listing_batches(&["a", tail.as_str()], LISTING_BYTES),
        vec![vec!["a", tail.as_str()]],
        "two paths filling it exactly: `a`, a space, and the rest"
    );
    assert_eq!(
        listing_batches(&["ab", tail.as_str()], LISTING_BYTES),
        vec![vec!["ab"], vec![tail.as_str()]],
        "one byte over: the next batch"
    );
    let long = "l".repeat(LISTING_BYTES);
    assert_eq!(
        listing_batches(&["a", long.as_str(), "b"], LISTING_BYTES),
        vec![vec!["a"], vec![long.as_str()], vec!["b"]],
        "a path too long for any batch, alone, the order kept"
    );
    // Counted in bytes, as the name says (finding C4b-50 of the fourth deep review of the WGSL
    // proof suite): two paths of `é`, two bytes each, whose 314 characters with the opening fit a
    // batch and whose 564 bytes do not.
    let (first, second) = ("é".repeat(150), "é".repeat(100));
    assert_eq!(
        (
            first.chars().count(),
            first.len(),
            second.chars().count(),
            second.len()
        ),
        (150, 300, 100, 200),
        "the paths' characters and bytes"
    );
    assert_eq!(
        listing_batches(&[first.as_str(), second.as_str()], LISTING_BYTES),
        vec![vec![first.as_str()], vec![second.as_str()]],
        "split by bytes, not characters"
    );
}

#[test]
fn lists_once_a_path_two_batches_match() {
    // A file under two directories the checks read, `conformance/visual/` and `conformance/`,
    // is listed once however the batches fall: with a bound of 0 bytes every path is a batch
    // of its own, so two listings match it, whatever paths the checks read and however many.
    let (deeper, wider) = ("conformance/visual/", "conformance/");
    let read: Vec<&str> = crate::RUST_CRATES
        .iter()
        .flat_map(|krate| krate.test_data)
        .copied()
        .collect();
    assert_eq!(
        (read.contains(&deeper), read.contains(&wider)),
        (true, true),
        "both directories are test data the checks read"
    );
    assert_eq!(
        crate::changes::listing_batches(&[deeper, wider], 0),
        vec![vec![deeper], vec![wider]],
        "the two directories in two batches"
    );
    let dir = scratch("listed-once");
    std::fs::write(dir.join("Cargo.toml"), "[package]\n").expect("a file");
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "Cargo.toml"]);
    let _commit = hermetic_git(&dir, &["commit", "--quiet", "-m", "first"]);
    let file = "conformance/visual/cases/wip.json";
    std::fs::create_dir_all(dir.join("conformance/visual/cases")).expect("a directory");
    std::fs::write(dir.join(file), "x\n").expect("untracked test data");
    let mut runner = system(dir.path());
    assert_eq!(
        crate::changes::untracked_read_within(&mut runner, 0).map_err(|failure| failure.summary),
        Ok(vec![file.to_owned()]),
        "listed once, though two listings match it"
    );
}

#[test]
fn runs_every_untracked_listing_within_half_a_message() {
    // The listings as `untracked_read` runs them, read from what the fake ran, not from the
    // batching: each fits the bound the batching keeps, as the message quotes it.
    let mut fake = passing();
    assert_eq!(
        crate::changes::untracked_read(&mut fake),
        Ok(Vec::new()),
        "nothing untracked"
    );
    let listings: Vec<&str> = fake
        .ran
        .iter()
        .filter_map(|line| line.strip_prefix("capture "))
        .filter(|line| line.starts_with("git ls-files -z --others --exclude-per-directory="))
        .collect();
    // The code, then the test data and settings in their batches: a control that the search
    // sees every listing.
    assert_eq!(
        listings,
        [
            crate::tests::UNTRACKED_CODE.0,
            crate::tests::UNTRACKED_DATA[0].0,
            crate::tests::UNTRACKED_DATA[1].0,
            crate::tests::UNTRACKED_DATA[2].0,
        ],
        "the listings run"
    );
    let over: Vec<&&str> = listings
        .iter()
        .filter(|line| line.len() > crate::changes::LISTING_BYTES)
        .collect();
    assert_eq!(over, Vec::<&&str>::new(), "every listing within the bound");
}

#[test]
fn voids_a_proof_record_of_the_wgsl_tools_when_their_copy_changed_since() {
    // The light review of the fixes that vendored the WGSL tools' copy of `wgpu-hal`: a change to
    // that copy reaches their crates (`Widening::Vendored`), so that a proof record made before it
    // no longer proves them, and their mutants run; one made after it still does.
    let change = one_line_change("tooling/wgsl/vendor/wgpu-hal/src/metal/mod.rs");
    let wgsl = crate::apart_mutants_command(crate::ApartWorkspace::Wgsl).line();
    let run = |since_commit: &str| {
        let mut fake = proven_fake(&proof_record(PROVEN[2]), since_commit);
        drop(
            fake.files
                .insert(diff_since(PROVEN[2]), format!("{}{change}", since_base())),
        );
        drop(fake.files.insert(
            format!("{}/mutants.out/unviable.txt", crate::WGSL_MUTANTS_OUT),
            String::new(),
        ));
        let said = mutate_changes(&mut fake);
        (
            said.contains(&proven_line("wgsl-test")),
            fake.ran.contains(&wgsl),
        )
    };
    assert_eq!(
        run(""),
        (true, false),
        "changed before the record: proven by it, not mutated again"
    );
    assert_eq!(
        run(&change),
        (false, true),
        "changed since the record: no longer proven, its workspace mutated whole"
    );
}

/// The step of `cargo xtask check --gates` and of the light check that builds the changed
/// lines' mutants, testing none.
fn unviable_of_changed_lines_step() -> Vec<Step> {
    vec![Step {
        name: "step".to_owned(),
        action: crate::steps::Action::UnviableOfChangedLines,
    }]
}

/// The fake with a change of the root's `crates/visual-core/src/image.rs` and of the GPU
/// workspace's `src/lib.rs`, whose builds found `root` and `gpu` unviable.
fn changed_in_both(root: &str, gpu: &str) -> Fake {
    let mut fake = passing();
    let _changes = fake.files.insert(
        format!("capture {}", CHANGES.0),
        format!(
            "{}{}",
            one_line_change("crates/visual-core/src/image.rs"),
            one_line_change("crates/visual-gpu/src/lib.rs")
        ),
    );
    for (path, text) in [
        (
            format!("{}/mutants.out/unviable.txt", crate::workspace::CHECKED_OUT),
            root,
        ),
        (
            format!(
                "{}/mutants.out/unviable.txt",
                crate::workspace::GPU_CHECKED_OUT
            ),
            gpu,
        ),
    ] {
        let _report = fake.files.insert(path, text.to_owned());
    }
    fake
}

#[test]
fn builds_the_changed_lines_mutants_of_both_workspaces_and_refuses_an_unreviewed_one() {
    let reviewed_root =
        "crates/visual-core/src/image.rs:3:5: replace f -> T with Default::default()\n";
    let unreviewed_gpu = "src/lib.rs:1:1: replace f -> T with Default::default()\n";
    let mut fake = changed_in_both(reviewed_root, unreviewed_gpu);
    let mut out = Vec::new();
    assert_eq!(
        run_steps(&unviable_of_changed_lines_step(), &mut fake, &mut out),
        Err(crate::Failure::from(
            "step: unviable mutants must be reviewed in mutants-unviable.txt: not reviewed: \
             crates/visual-gpu/src/lib.rs: replace f -> T with Default::default()"
                .to_owned()
        )),
        "the GPU workspace's mutant, named from the root, refused"
    );
    let root = crate::steps::changes_check_command(FAKE_JOBS).line();
    let gpu = crate::steps::gpu_changes_check_command().line();
    let fresh = format!("fresh {}", crate::workspace::CHECKED_OUT);
    let at = |line: &str| fake.ran.iter().position(|ran| ran == line);
    assert!(
        at(&fresh) < at(&root) && at(&root) < at(&gpu) && at(&fresh).is_some(),
        "the reports emptied, then the root's lines built in half the threads, then the GPU's: \
         {:?}",
        fake.ran
    );
    assert_eq!(
        (
            fake.files.get(CHANGES_DIFF).map(String::as_str),
            fake.files
                .get(crate::workspace::GPU_CHANGES_DIFF)
                .map(String::as_str)
        ),
        (
            Some(one_line_change("crates/visual-core/src/image.rs").as_str()),
            Some(one_line_change("src/lib.rs").as_str())
        ),
        "each workspace's lines, each path from its root"
    );
    let said = String::from_utf8(out).expect("UTF-8");
    assert!(
        said.contains(
            "  the Rust lines changed since abc1230000000000000000000000000000000000 (merge \
             base with @{upstream}): each mutant built, none tested\n"
        ),
        "what it builds said: {said}"
    );
    // Reviewed, it passes.
    let mut reviewed = changed_in_both(reviewed_root, unreviewed_gpu);
    let register = reviewed
        .files
        .get_mut(crate::UNVIABLE_REVIEWED)
        .expect("the register");
    register.push_str(
        "crates/visual-gpu/src/lib.rs: replace f -> T with Default::default() -- T has no \
         Default; killed by traces_a_point_of_its_image\n",
    );
    assert_eq!(
        run_steps(
            &unviable_of_changed_lines_step(),
            &mut reviewed,
            &mut Vec::new()
        ),
        Ok(()),
        "every unviable mutant reviewed"
    );
}

#[test]
fn builds_only_the_workspace_whose_lines_changed() {
    for (path, built, unbuilt) in [
        (
            "crates/visual-core/src/image.rs",
            crate::steps::changes_check_command(FAKE_JOBS).line(),
            crate::steps::gpu_changes_check_command().line(),
        ),
        (
            "crates/visual-gpu/src/lib.rs",
            crate::steps::gpu_changes_check_command().line(),
            crate::steps::changes_check_command(FAKE_JOBS).line(),
        ),
    ] {
        let mut fake = changed_in_both("", "");
        let _changes = fake
            .files
            .insert(format!("capture {}", CHANGES.0), one_line_change(path));
        assert_eq!(
            run_steps(
                &unviable_of_changed_lines_step(),
                &mut fake,
                &mut Vec::new()
            ),
            Ok(()),
            "{path}"
        );
        assert!(
            fake.ran.contains(&built) && !fake.ran.contains(&unbuilt),
            "{path}: only its workspace built: {:?}",
            fake.ran
        );
    }
}

#[test]
fn builds_no_mutant_when_no_rust_line_changed() {
    let mut fake = changed_in_both("", "");
    let _changes = fake
        .files
        .insert(format!("capture {}", CHANGES.0), String::new());
    let mut out = Vec::new();
    assert_eq!(
        run_steps(&unviable_of_changed_lines_step(), &mut fake, &mut out),
        Ok(())
    );
    assert!(
        !fake
            .ran
            .iter()
            .any(|line| line.starts_with("cargo mutants")),
        "no build: {:?}",
        fake.ran
    );
    let said = String::from_utf8(out).expect("UTF-8");
    assert!(
        said.contains(
            "\n  no Rust line changed since abc1230000000000000000000000000000000000 (merge base \
             with @{upstream}): no mutant to build\n"
        ),
        "said: {said}"
    );
}

#[test]
fn reports_why_the_changed_lines_mutants_cannot_be_built() {
    // The diff of either workspace it cannot write: refused, naming its file. A header whose
    // path git quoted is refused by `within`, against real git, in
    // `takes_a_diff_git_wrote_from_its_directory_and_refuses_a_quoted_path`.
    for written in ["target/xtask/changes.diff", "target/xtask/changes-gpu.diff"] {
        let mut fake = changed_in_both("", "");
        fake.broken = Some(format!("write {written}"));
        assert_eq!(
            run_steps(
                &unviable_of_changed_lines_step(),
                &mut fake,
                &mut Vec::new()
            ),
            failed(format!("step: cannot write {written}: read-only")),
            "{written}"
        );
    }
}

#[test]
fn fails_with_a_build_pass_that_fails() {
    for pass in [
        crate::steps::changes_check_command(FAKE_JOBS).line(),
        crate::steps::gpu_changes_check_command().line(),
    ] {
        let mut fake = changed_in_both("", "");
        fake.refuse = Some(pass.clone());
        let failed = run_steps(
            &unviable_of_changed_lines_step(),
            &mut fake,
            &mut Vec::new(),
        );
        assert_eq!(
            failed,
            Err(crate::Failure::from(format!(
                "step: `{pass}` exited with code 2"
            ))),
            "{pass}"
        );
    }
}

#[test]
fn takes_each_path_of_a_diff_from_its_directory_in_headers_only() {
    let dir = "crates/visual-gpu";
    let modified = one_line_change("crates/visual-gpu/src/lib.rs");
    let added = crate::changes::new_file_diff("crates/visual-gpu/src/new.rs", "fn a() {}\n");
    // A changed line that reads like a header is kept as it is.
    let tricky = "diff --git a/crates/visual-gpu/src/x.rs b/crates/visual-gpu/src/x.rs\n--- \
                  a/crates/visual-gpu/src/x.rs\n+++ b/crates/visual-gpu/src/x.rs\n@@ -1,2 +1,2 \
                  @@\n--- a/crates/visual-gpu/kept\n+++ b/crates/visual-gpu/kept\n";
    assert_eq!(
        crate::changes::within(dir, &format!("{modified}{added}{tricky}")),
        Ok(format!(
            "{}{}diff --git a/src/x.rs b/src/x.rs\n--- a/src/x.rs\n+++ b/src/x.rs\n@@ -1,2 +1,2 \
             @@\n--- a/crates/visual-gpu/kept\n+++ b/crates/visual-gpu/kept\n",
            one_line_change("src/lib.rs"),
            crate::changes::new_file_diff("src/new.rs", "fn a() {}\n")
        ))
    );
    assert_eq!(crate::changes::within(dir, ""), Ok(String::new()));
    // A file of no crate of the workspace (one of no crate at all, or of a folder whose name
    // only starts like it) is left out, before, between and after the files kept.
    let core = one_line_change("crates/visual-core/src/lib.rs");
    let extra = one_line_change("crates/visual-gpu-extra/src/lib.rs");
    let loose = one_line_change("crates/a/src/b.rs");
    assert_eq!(
        crate::changes::within(dir, &format!("{core}{modified}{extra}{added}{loose}")),
        Ok(format!(
            "{}{}",
            one_line_change("src/lib.rs"),
            crate::changes::new_file_diff("src/new.rs", "fn a() {}\n")
        )),
        "the files outside left out"
    );
    assert_eq!(
        crate::changes::within(dir, &format!("{core}{extra}{loose}")),
        Ok(String::new()),
        "none below it"
    );
    // A file moved across the folder, either way, is refused, its path outside named.
    for moved in [
        "diff --git a/crates/visual-gpu/src/x.rs b/crates/visual-core/src/x.rs\n",
        "diff --git a/crates/visual-core/src/x.rs b/crates/visual-gpu/src/x.rs\n",
    ] {
        assert_eq!(
            crate::changes::within(dir, moved),
            Err(crate::Failure::from(format!(
                "a diff of crates/visual-gpu names a file outside it: {}",
                moved.trim_end()
            ))),
            "{moved}"
        );
    }
}

/// The case two reviews found left unreviewed at the end of a block: a `const fn` whose
/// return type has no `Default`, whose replacement by `Default::default()` cannot compile,
/// reported unviable by the build of the changed lines as cargo-mutants writes it. Refused
/// by the step that builds them, so that the commit that creates it cannot leave the full
/// check red; reviewed, accepted.
#[test]
fn refuses_a_const_fn_s_default_replacement_until_it_is_reviewed() {
    let mutant = "crates/visual-core/src/image.rs: replace Budget::of -> Self with \
                  Default::default()";
    let report = "crates/visual-core/src/image.rs:78:9: replace Budget::of -> Self with \
                  Default::default()\n";
    let mut fake = changed_in_both(report, "");
    assert_eq!(
        run_steps(
            &unviable_of_changed_lines_step(),
            &mut fake,
            &mut Vec::new()
        ),
        Err(crate::Failure::from(format!(
            "step: unviable mutants must be reviewed in mutants-unviable.txt: not reviewed: \
             {mutant}"
        ))),
        "unreviewed"
    );
    let review = format!(
        "{mutant} -- Budget::of is a const fn, where Default::default() cannot be called, and \
         Budget has no Default; a wrong budget is killed by traces_a_point_of_its_image\n"
    );
    let mut reviewed = changed_in_both(report, "");
    reviewed
        .files
        .get_mut(crate::UNVIABLE_REVIEWED)
        .expect("the register")
        .push_str(&review);
    assert_eq!(
        run_steps(
            &unviable_of_changed_lines_step(),
            &mut reviewed,
            &mut Vec::new()
        ),
        Ok(()),
        "reviewed"
    );
}

/// The step of a CI part that mutates `of`, a piece of the changes, with the fake's jobs.
fn piece(of: crate::Changed) -> Vec<Step> {
    vec![Step {
        name: "Rust mutation testing of the changes (a piece)".to_owned(),
        action: crate::Action::RustMutantsOfChanges {
            jobs: FAKE_JOBS,
            of,
        },
    }]
}

/// The fourth shard of the root's mutants.
fn fourth_shard() -> crate::Shard {
    crate::Shard::all().nth(3).expect("a fourth shard")
}

#[test]
fn mutates_in_a_ci_part_as_if_no_proof_record_were_kept() {
    let plan = one_line_change("crates/audio-core/src/plan.rs");
    let read = format!("read {}", record_path(PROVEN[2]));
    // The control: by hand, the record leaves out the crate it still proves.
    let mut by_hand = proven_fake(&proof_record(PROVEN[2]), &plan);
    let said = mutate_changes(&mut by_hand);
    assert!(
        by_hand.ran.contains(&read) && said.contains(&proven_line("audio-hash")),
        "by hand, the record is read and used: {said}"
    );
    for of in [
        crate::Changed::RootShard(fourth_shard()),
        crate::Changed::Apart(crate::ApartWorkspace::Gpu, Vec::new()),
    ] {
        let mut part = proven_fake(&proof_record(PROVEN[2]), &plan);
        let mut out = Vec::new();
        assert_eq!(
            run_steps(&piece(of.clone()), &mut part, &mut out),
            Ok(()),
            "{of:?}: mutated"
        );
        let in_part = String::from_utf8(out).expect("UTF-8");
        assert!(
            !part.ran.contains(&read) && !in_part.contains("proven by an earlier check"),
            "{of:?}: in a CI part, the record is never read: {in_part} {:?}",
            part.ran
        );
    }
    let mut shard = proven_fake(&proof_record(PROVEN[2]), &plan);
    let _said = run_steps(
        &piece(crate::Changed::RootShard(fourth_shard())),
        &mut shard,
        &mut Vec::new(),
    );
    assert_eq!(
        shard.files.get(CHANGES_DIFF).cloned(),
        Some(since_base()),
        "every change since the base mutated, the crate the record proves included"
    );
}

#[test]
fn mutates_in_a_root_shard_its_share_of_the_root_s_changes() {
    let mut fake = passing();
    let mut out = Vec::new();
    assert_eq!(
        run_steps(
            &piece(crate::Changed::RootShard(fourth_shard())),
            &mut fake,
            &mut out
        ),
        Ok(()),
        "mutated"
    );
    let sharded = "cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --workspace --in-diff target/xtask/changes.diff --shard 3/12 --sharding=round-robin --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored";
    assert!(
        fake.ran.contains(&sharded.to_owned())
            && !fake
                .ran
                .contains(&changes_mutants_command(FAKE_JOBS).line()),
        "its shard of the changes' mutants, round-robin: {:?}",
        fake.ran
    );
    for (workspace, dir, source, ..) in APART {
        let mut reaching = passing();
        let _change = reaching
            .files
            .insert(format!("capture {}", CHANGES.0), one_line_change(source));
        assert_eq!(
            run_steps(
                &piece(crate::Changed::RootShard(fourth_shard())),
                &mut reaching,
                &mut Vec::new()
            ),
            Ok(()),
            "{dir}: mutated"
        );
        // Its manifest, wherever a command names it: what mutates that workspace alone.
        let manifest = format!("--manifest-path {dir}/Cargo.toml");
        assert!(
            !reaching.ran.iter().any(|line| line.contains(&manifest)),
            "{workspace:?}: a change that reaches it, left to its own part: {:?}",
            reaching.ran
        );
        let mut own = passing();
        let _own_change = own
            .files
            .insert(format!("capture {}", CHANGES.0), one_line_change(source));
        assert_eq!(
            run_steps(
                &piece(crate::Changed::Apart(workspace, Vec::new())),
                &mut own,
                &mut Vec::new()
            ),
            Ok(()),
            "{dir}: its own part mutated"
        );
        assert!(
            own.ran.iter().any(|line| line.contains(&manifest)),
            "{workspace:?}: the control, its own part naming {manifest}: {:?}",
            own.ran
        );
    }
    let mut everything = passing();
    let _changes = everything.files.insert(
        format!("capture {}", CHANGES.0),
        one_line_change(crate::RUST_TOOLCHAIN_FILE),
    );
    let _said = run_steps(
        &piece(crate::Changed::RootShard(fourth_shard())),
        &mut everything,
        &mut Vec::new(),
    );
    assert!(
        everything
            .ran
            .contains(&crate::workspace_mutants_command(FAKE_JOBS, Some(fourth_shard())).line()),
        "a change that reaches every crate: its shard of every mutant: {:?}",
        everything.ran
    );
}

/// The GPU workspace's mutants, every one, as a part of the default check runs them.
const GPU_MUTANTS: &str = "cargo mutants --no-config --output=mutants.out/gpu --cap-lints=true \
                           --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false \
                           --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] \
                           --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate \
                           --cargo-test-arg=--no-tests=warn --manifest-path \
                           crates/visual-gpu/Cargo.toml --in-place -- -- --include-ignored";

/// The second shard of the WGSL tools' mutants, as a part of the default check runs it.
const WGSL_SHARD_MUTANTS: &str = "cargo mutants --no-config --output=mutants.out/wgsl \
                                  --cap-lints=true --gitignore=true --cargo-arg=--locked \
                                  --cargo-arg=--config=profile.test.debug=false \
                                  --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=10737418240\"] \
                                  --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate \
                                  --cargo-test-arg=--no-tests=warn \
                                  --cargo-test-arg=--test-threads=1 --timeout-multiplier 2 \
                                  --manifest-path tooling/wgsl/Cargo.toml --shard 2/4 \
                                  --sharding=round-robin -- -- --include-ignored";

#[test]
fn mutates_in_a_part_of_a_workspace_apart_its_mutants_only_when_the_changes_reach_it() {
    for (workspace, dir, source, ..) in APART {
        let scope = if workspace == crate::ApartWorkspace::Wgsl {
            vec![
                "--shard".to_owned(),
                "2/4".to_owned(),
                "--sharding=round-robin".to_owned(),
            ]
        } else {
            Vec::new()
        };
        let steps = piece(crate::Changed::Apart(workspace, scope.clone()));
        let mut reached = passing();
        let _change = reached
            .files
            .insert(format!("capture {}", CHANGES.0), one_line_change(source));
        let mut out = Vec::new();
        assert_eq!(run_steps(&steps, &mut reached, &mut out), Ok(()), "{dir}");
        let said = String::from_utf8(out).expect("UTF-8");
        let (pinned, named) = if workspace == crate::ApartWorkspace::Wgsl {
            (
                WGSL_SHARD_MUTANTS,
                "every mutant of the shard 2/4 of the WGSL tools workspace",
            )
        } else {
            (GPU_MUTANTS, "every mutant of the GPU workspace")
        };
        assert_eq!(
            crate::scoped_apart_mutants_command(workspace, &scope).line(),
            pinned,
            "{dir}: the command, as written out"
        );
        assert!(
            reached.ran.contains(&pinned.to_owned())
                && !reached.ran.iter().any(|line| line.contains("--in-diff")),
            "{dir}: its mutants in its scope, none of the root's: {:?}",
            reached.ran
        );
        assert!(
            said.lines()
                .any(|line| line == format!("  {dir} reached: {named}")),
            "{dir}: said: {said}"
        );
        let mut elsewhere = passing();
        let mut not_reached = Vec::new();
        assert_eq!(
            run_steps(&steps, &mut elsewhere, &mut not_reached),
            Ok(()),
            "{dir}"
        );
        assert!(
            !elsewhere
                .ran
                .iter()
                .any(|line| line.starts_with("cargo mutants")),
            "{dir}: a change of the root's crates only mutates nothing here: {:?}",
            elsewhere.ran
        );
        assert!(
            String::from_utf8(not_reached)
                .expect("UTF-8")
                .contains(&format!("  no change reaches {dir}: no mutant to test\n")),
            "{dir}: said"
        );
        let mut unchanged = passing();
        let _none = unchanged
            .files
            .insert(format!("capture {}", CHANGES.0), String::new());
        let mut no_change = Vec::new();
        assert_eq!(
            run_steps(&steps, &mut unchanged, &mut no_change),
            Ok(()),
            "{dir}"
        );
        assert!(
            String::from_utf8(no_change).expect("UTF-8").contains(
                "  no change since abc1230000000000000000000000000000000000 (merge base with @{upstream}): no mutant to test\n"
            ),
            "{dir}: no change, said as the default check says it"
        );
    }
}
