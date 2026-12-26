//! Tests of running the steps: the inputs each action reads and how its verdict is said.

use alloc::collections::{BTreeMap, BTreeSet};
use core::num::NonZeroUsize;
use core::time::Duration;
use std::io;

use crate::actions::conflict_markers;
use crate::rust_source::TokenKind;
use crate::steps::Failure;
use crate::tests::{
    Broken, CHANGES, CHANGES_MODE, FAKE_JOBS, Fake, failed, found, hermetic_git,
    hermetic_git_ending, one_line_change, own_sources, passing, readmes, scratch, system,
    unrefused,
};
use crate::{
    Action, Cmd, CommandFailure, Dir, Extent, Mode, OnFailure, PACKAGES, Ran, Runner, Step,
    UNVIABLE_REPORT, check_steps, run_steps, run_steps_then,
};

#[test]
fn only_a_partial_run_may_leave_no_unviable_report() {
    let gate = |extent: Extent| {
        vec![Step {
            name: "gate".to_owned(),
            action: Action::UnviableGate(extent),
        }]
    };
    let mut partial = passing();
    let _report = partial.files.remove(UNVIABLE_REPORT);
    assert_eq!(
        run_steps(&gate(Extent::Partial), &mut partial, &mut Vec::new()),
        Ok(()),
        "cargo-mutants writes no report when the changes hold no mutant"
    );
    for (report, whose) in [
        ("mutants.out/unviable-gpu.txt", "the GPU workspace's"),
        (
            "mutants.out/unviable-wgsl.txt",
            "the WGSL tools workspace's",
        ),
    ] {
        let mut partial_apart = passing();
        let _apart_report = partial_apart.files.remove(report);
        assert_eq!(
            run_steps(&gate(Extent::Partial), &mut partial_apart, &mut Vec::new()),
            Ok(()),
            "{whose} run writes none when the changes do not reach it"
        );
    }
    let mut complete = passing();
    let _complete = complete.files.remove(UNVIABLE_REPORT);
    assert_eq!(
        run_steps(&gate(Extent::Complete), &mut complete, &mut Vec::new()),
        failed(format!("gate: cannot read {UNVIABLE_REPORT}: missing")),
        "a complete run always writes it"
    );
    for (report, whose) in [
        ("mutants.out/unviable-gpu.txt", "the GPU workspace's"),
        (
            "mutants.out/unviable-wgsl.txt",
            "the WGSL tools workspace's",
        ),
    ] {
        let mut complete_apart = passing();
        let _apart_missing = complete_apart.files.remove(report);
        assert_eq!(
            run_steps(
                &gate(Extent::Complete),
                &mut complete_apart,
                &mut Vec::new()
            ),
            failed(format!("gate: cannot read {report}: missing")),
            "nor {whose}, which a complete run always writes"
        );
    }
    for (report, source, whose) in [
        (
            "mutants.out/unviable-gpu.txt",
            "crates/visual-gpu/src/lib.rs",
            "the GPU workspace's",
        ),
        (
            "mutants.out/unviable-wgsl.txt",
            "tooling/wgsl/wgsl-test/src/lib.rs",
            "the WGSL tools workspace's",
        ),
    ] {
        let mut both = passing();
        let _apart_unviable = both.files.insert(
            report.to_owned(),
            format!("{source}:1:1: replace f -> T with Default::default()\n"),
        );
        assert_eq!(
            run_steps(&gate(Extent::Complete), &mut both, &mut Vec::new())
                .map_err(|failure| failure.summary),
            Err(format!(
                "gate: unviable mutants must be reviewed in mutants-unviable.txt: not reviewed: \
                 {source}: replace f -> T with Default::default()"
            )),
            "the gate reads {whose} report beside the root's"
        );
    }
    let mut unreadable = Unreadable(passing());
    assert_eq!(
        run_steps(&gate(Extent::Partial), &mut unreadable, &mut Vec::new()),
        failed(format!("gate: cannot read {UNVIABLE_REPORT}: denied")),
        "a report that exists but cannot be read is never taken for none"
    );
}

/// Five command steps, `One` to `Five`, each running `x <its number>`.
fn five_steps() -> Vec<Step> {
    ["one", "two", "three", "four", "five"]
        .into_iter()
        .map(|number| Step {
            name: number.to_uppercase(),
            action: Action::Run(Cmd::new("x", &[number], Dir::Root)),
        })
        .collect()
}

/// A fake where the second of [`five_steps`] fails and the fourth cannot start.
fn failing_twice() -> Fake {
    Fake {
        fail: Some("x two".to_owned()),
        broken: Some("x four".to_owned()),
        ..Fake::default()
    }
}

#[test]
fn runs_every_step_then_reports_every_failure_when_asked() {
    let mut fake = failing_twice();
    let mut out = Vec::new();
    assert_eq!(
        run_steps_then(&five_steps(), &mut fake, &mut out, OnFailure::RunTheRest),
        failed(
            "2 of 5 checks failed, listed above\n\
             TWO: `x two` exited with code 3\n\
             FOUR: cannot run `x four`: not found"
        ),
        "both failures, each with its step and its own error"
    );
    assert_eq!(
        fake.ran,
        ["x one", "x two", "x three", "x four", "x five"],
        "every step ran"
    );
    assert_eq!(
        String::from_utf8(out).expect("UTF-8"),
        "▶ [1/5] ONE\n  done in 1.5 s\n▶ [2/5] TWO\n  failed after 1.5 s\n▶ [3/5] THREE\n  done in \
         1.5 s\n▶ [4/5] FOUR\n  failed after 1.5 s\n▶ [5/5] FIVE\n  done in 1.5 s\n\
         ✘ 2 of 5 checks failed in 7.5 s\n",
        "no claim that the checks passed"
    );
    let mut passing = Fake::default();
    let mut progress = Vec::new();
    assert_eq!(
        run_steps_then(
            &five_steps(),
            &mut passing,
            &mut progress,
            OnFailure::RunTheRest
        ),
        Ok(()),
        "no failure"
    );
    assert!(
        String::from_utf8(progress)
            .expect("UTF-8")
            .ends_with("▶ [5/5] FIVE\n  done in 1.5 s\n✔ all 5 checks passed in 7.5 s\n"),
        "passed"
    );
}

#[test]
fn shows_tenths_below_a_minute_then_whole_seconds() {
    let cases = [
        (0_u64, "0.0 s"),
        (99, "0.0 s"),
        (100, "0.1 s"),
        (1_250, "1.2 s"),
        (59_999, "59.9 s"),
        (60_000, "1 min 00 s"),
        (61_999, "1 min 01 s"),
        (754_000, "12 min 34 s"),
        (3_599_999, "59 min 59 s"),
        (3_600_000, "1 h 00 min 00 s"),
        (3_725_000, "1 h 02 min 05 s"),
        (45_296_000, "12 h 34 min 56 s"),
    ];
    for (millis, text) in cases {
        assert_eq!(
            crate::duration_text(Duration::from_millis(millis)),
            text,
            "{millis} ms"
        );
    }
}

#[test]
fn stops_at_the_first_failure_unless_asked_to_run_the_rest() {
    let mut fake = failing_twice();
    let mut out = Vec::new();
    assert_eq!(
        run_steps_then(&five_steps(), &mut fake, &mut out, OnFailure::Stop),
        failed("TWO: `x two` exited with code 3"),
        "the first failure alone"
    );
    assert_eq!(fake.ran, ["x one", "x two"], "nothing after it");
    assert_eq!(
        String::from_utf8(out).expect("UTF-8"),
        "▶ [1/5] ONE\n  done in 1.5 s\n▶ [2/5] TWO\n  failed after 1.5 s\n\
         ✘ stopped after 3.0 s, 2 of 5 checks run\n",
        "the time of the failed step said too, then the total"
    );
    let mut stopped = failing_twice();
    assert_eq!(
        run_steps(&five_steps(), &mut stopped, &mut Vec::new()),
        failed("TWO: `x two` exited with code 3"),
        "run_steps stops"
    );
    assert_eq!(
        CHANGES_MODE.on_failure(),
        OnFailure::Stop,
        "the default check stops, for fast feedback"
    );
    assert_eq!(
        Mode::Full { jobs: FAKE_JOBS }.on_failure(),
        OnFailure::RunTheRest,
        "the full check runs every step"
    );
}

#[test]
fn stops_at_each_line_refused_after_a_failure_too() {
    // Every line of a run whose steps fail, refused in turn: the failure is never what is
    // reported, but that stdout cannot be written, whether it stops or runs the rest.
    for on_failure in [OnFailure::Stop, OnFailure::RunTheRest] {
        let mut out = Vec::new();
        let _failed = run_steps_then(&five_steps(), &mut failing_twice(), &mut out, on_failure);
        let lines = String::from_utf8_lossy(&out).matches('\n').count();
        for accepted in 0..lines {
            assert_eq!(
                run_steps_then(
                    &five_steps(),
                    &mut failing_twice(),
                    &mut crate::tests::Limited(accepted),
                    on_failure
                ),
                failed("cannot write to stdout: closed"),
                "{on_failure:?}: line {accepted} refused"
            );
        }
    }
}

#[test]
fn reports_a_broken_output() {
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut passing(), &mut Broken),
        failed("cannot write to stdout: closed"),
        "cannot even announce a step"
    );
    let one = vec![check_steps(CHANGES_MODE).remove(0)];
    let mut limited = crate::tests::Limited(1);
    assert_eq!(
        run_steps(&one, &mut passing(), &mut limited),
        failed("cannot write to stdout: closed"),
        "cannot write the summary"
    );
}

#[test]
fn reports_rust_files_it_cannot_list() {
    for (name, action) in [
        (
            "Unsafe code confined to the audited files",
            Action::UnsafeGate,
        ),
        (
            "Every root of both libraries denies its lints; every `no_std` crate built for every portability target or listed",
            Action::LibraryLintsGate,
        ),
        ("Test code only in tests/", Action::TestCodeGate),
        ("Test data declared", Action::TestDataGate),
        (
            "Rust mutation testing of the changes",
            Action::RustMutantsOfChanges {
                jobs: NonZeroUsize::MIN,
                of: crate::Changed::Every,
            },
        ),
    ] {
        let mut fake = passing();
        fake.broken = Some("list *.rs".to_owned());
        // A change to test code, which widens the mutation testing to the crate, whose
        // sources are then listed.
        let _changes = fake.files.insert(
            format!("capture {}", CHANGES.0),
            one_line_change("crates/audio-core/src/lib_tests.rs"),
        );
        let step = Step {
            name: name.to_owned(),
            action,
        };
        assert_eq!(
            run_steps(&[step], &mut fake, &mut Vec::new()),
            failed(format!(
                "{name}: cannot list the Rust files: `git ls-files -- *.rs` exited with code 128: fatal: not a git repository"
            )),
            "named"
        );
    }
}

#[test]
fn requires_every_part_to_be_described() {
    let readmes = readmes();
    let mut parts: Vec<String> = PACKAGES
        .iter()
        .map(|package| package.dir.to_owned())
        .collect();
    assert_eq!(crate::readme_gate(&parts, &readmes), Ok(()), "described");
    parts.push("crates/audio-core".to_owned());
    parts.push("lonely".to_owned());
    let without: Vec<(String, String)> = readmes
        .iter()
        .filter(|(path, _)| {
            !["tooling/oracle/README.md", "crates/README.md", "README.md"].contains(&path.as_str())
        })
        .cloned()
        .chain([
            ("crates/README.md".to_owned(), "| `audio-hash` |".to_owned()),
            (
                "README.md".to_owned(),
                "| `apps/` | | `bindings/` | | `tooling/` |".to_owned(),
            ),
        ])
        .collect();
    assert_eq!(
        crate::readme_gate(&parts, &without),
        failed(
            "parts not described: 4 problems, listed above\n\
             tooling/oracle has no README.md\n\
             crates/README.md does not name audio-core\n\
             lonely is not inside a folder of parts (apps/, crates/ …)\n\
             README.md does not name crates/"
        ),
        "a package without a README, a crate the table forgets, a part outside any folder"
    );
    let unnamed: Vec<(String, String)> = readmes
        .iter()
        .filter(|(path, _)| path != "apps/README.md")
        .cloned()
        .collect();
    assert_eq!(
        crate::readme_gate(&PACKAGES.map(|package| package.dir.to_owned()), &unnamed),
        found("parts not described", &["apps has no README.md".to_owned()]),
        "a folder without its README, said once for its two parts"
    );
}

/// A fake whose work tree is clean at `head`, and where each of `objects` peels to its
/// commit.
fn pushing(head: &str, objects: &[(&str, &str)]) -> Fake {
    let mut fake = passing();
    for (command, answer) in
        core::iter::once(("git rev-parse HEAD".to_owned(), format!("{head}\n"))).chain(
            objects.iter().map(|(object, commit)| {
                (
                    format!("git rev-parse --verify {object}^{{commit}}"),
                    format!("{commit}\n"),
                )
            }),
        )
    {
        let fresh = fake.files.insert(format!("capture {command}"), answer);
        assert!(fresh.is_none(), "fresh fake");
    }
    fake
}

#[test]
fn compares_the_commits_pushed_not_their_tags() {
    let head = "1111111111111111111111111111111111111111";
    let tag = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let other = "2222222222222222222222222222222222222222";
    let deleted = "0000000000000000000000000000000000000000";
    let push = |fake: &mut Fake, objects: &[&str]| {
        let pushed: Vec<String> = objects.iter().map(|&object| object.to_owned()).collect();
        crate::actions::pre_push(fake, &pushed)
    };
    let mut on_head = pushing(head, &[(tag, head)]);
    assert_eq!(
        push(&mut on_head, &[tag, deleted]),
        Ok(()),
        "an annotated tag of the commit checked out, a deleted branch"
    );
    assert!(
        !on_head.ran.iter().any(|line| line.contains(deleted)),
        "a deleted branch is not resolved"
    );
    let mut unlisted = pushing(head, &[]);
    unlisted.broken = Some("git ls-files -v -z".to_owned());
    assert_eq!(
        push(&mut unlisted, &[head]),
        failed("cannot read the work tree: cannot run `git ls-files -v -z`: not found"),
        "the tracked files unread (a tree's state reads them first in a check)"
    );
    assert_eq!(
        push(&mut pushing(head, &[(tag, other)]), &[tag]),
        failed(format!(
            "the push cannot be checked: pushing {other}, but {head} is checked out: check out the pushed commit, then push again"
        )),
        "a tag of another commit, named by its commit"
    );
    assert_eq!(
        push(&mut pushing(head, &[]), &[tag]),
        failed(format!(
            "cannot resolve the pushed {tag}: `git rev-parse --verify {tag}^{{commit}}` exited with code 1: failed"
        )),
        "an object that is not a commit"
    );
}

#[test]
fn pushes_an_annotated_tag_of_the_commit_checked_out() {
    let repo = scratch("tag");
    let _init = hermetic_git(&repo, &["init", "--quiet"]);
    for message in ["first", "second"] {
        let _commit = hermetic_git(
            &repo,
            &["commit", "--quiet", "--allow-empty", "-m", message],
        );
    }
    let _here = hermetic_git(&repo, &["tag", "-a", "here", "-m", "on HEAD"]);
    let _before = hermetic_git(&repo, &["tag", "-a", "before", "-m", "on HEAD~1", "HEAD~1"]);
    let object = |name: &str| hermetic_git(&repo, &["rev-parse", name]).trim().to_owned();
    let (here, before, parent) = (object("here"), object("before"), object("HEAD~1"));
    assert_ne!(here, object("HEAD"), "a tag object, not the commit");
    let mut runner = system(repo.path());
    let on_head = crate::actions::pre_push(&mut runner, core::slice::from_ref(&here));
    let elsewhere = crate::actions::pre_push(&mut runner, &[before]);
    let _hidden = hermetic_git(&repo, &["config", "status.showUntrackedFiles", "no"]);
    std::fs::create_dir_all(repo.join("src")).expect("folder");
    std::fs::write(repo.join("src/gain.rs"), "").expect("untracked file");
    let untracked = crate::actions::pre_push(&mut runner, &[here]);
    assert_eq!(
        untracked,
        failed(
            "the push cannot be checked: the working tree has changes not committed, which the \
             check would include: ?? src/gain.rs"
        ),
        "a file never added, which the user's configuration hides from `git status`"
    );
    assert_eq!(on_head, Ok(()), "the tag of the commit checked out");
    assert_eq!(
        elsewhere.map_err(|failure| failure.summary),
        Err(format!(
            "the push cannot be checked: pushing {parent}, but {} is checked out: check out the pushed commit, then push again",
            object("HEAD")
        )),
        "the tag of another commit, named by the commit"
    );
}

#[test]
fn fails_when_the_scope_gate_cannot_read_its_inputs() {
    let step = [Step {
        name: "Scope".to_owned(),
        action: Action::TypeScriptScopeGate(PACKAGES[7]),
    }];
    assert_eq!(
        run_steps(&step, &mut passing(), &mut Vec::new()),
        Ok(()),
        "the fake passes"
    );
    let mut fake = passing();
    fake.broken = Some("list *.ts *.tsx *.mts *.cts *.js *.jsx *.mjs *.cjs *.astro".to_owned());
    assert_eq!(
        run_steps(&step, &mut fake, &mut Vec::new()),
        failed(
            "Scope: cannot list the TypeScript sources: `git ls-files -- *.ts *.tsx *.mts *.cts \
             *.js *.jsx *.mjs *.cjs *.astro` exited with code 128: fatal: not a git repository"
        ),
        "the sources cannot be listed"
    );
    for missing in [
        "apps/roadmap/stryker.config.json",
        "apps/roadmap/coverage/coverage-summary.json",
        "apps/roadmap/reports/mutation/mutation.json",
        crate::BYPASSES_REVIEWED,
    ] {
        let mut lacking = passing();
        let removed = lacking.files.remove(missing);
        assert!(removed.is_some(), "{missing} removed");
        assert_eq!(
            run_steps(&step, &mut lacking, &mut Vec::new()),
            failed(format!("Scope: cannot read {missing}: missing")),
            "{missing} cannot be read"
        );
    }
}

#[test]
fn checks_a_package_s_coverage_without_its_mutation_report() {
    // The light check runs no mutation testing: its gate of a package's coverage passes with no
    // mutation report on disk, where the full check's gates of the same package fail.
    let mut unmutated = passing();
    let removed = unmutated
        .files
        .remove("apps/roadmap/reports/mutation/mutation.json");
    assert!(removed.is_some(), "the fake holds the report");
    let coverage = [Step {
        name: "Coverage".to_owned(),
        action: Action::TypeScriptCoverageGate(PACKAGES[7]),
    }];
    assert_eq!(
        run_steps(&coverage, &mut unmutated, &mut Vec::new()),
        Ok(()),
        "no report read"
    );
    for (name, action) in [
        ("Scope", Action::TypeScriptScopeGate(PACKAGES[7])),
        ("Reports", Action::TypeScriptReportsGate(PACKAGES[7])),
    ] {
        let step = [Step {
            name: name.to_owned(),
            action,
        }];
        assert_eq!(
            run_steps(&step, &mut unmutated, &mut Vec::new()),
            failed(format!(
                "{name}: cannot read apps/roadmap/reports/mutation/mutation.json: missing"
            )),
            "{name} reads it"
        );
    }
}

#[test]
fn knows_a_deletion_by_its_all_zero_object_name() {
    for (object, deletion) in [
        ("0".repeat(40), true),
        ("0".repeat(64), true),
        (String::new(), false),
        ("0".repeat(39), false),
        ("0".repeat(41), false),
        ("0".repeat(63), false),
        (format!("{}1", "0".repeat(39)), false),
    ] {
        assert_eq!(crate::actions::is_deletion(&object), deletion, "{object:?}");
    }
}

#[test]
fn checks_the_parts_of_the_full_check_as_a_step() {
    assert_eq!(
        crate::actions::parts_of_the_full_check(&crate::full_parts(), &crate::PLATFORM_PARTS),
        Ok(()),
        "every part"
    );
    let without_miri: Vec<crate::Part> = crate::full_parts()
        .into_iter()
        .filter(|part| *part != crate::Part::Miri)
        .collect();
    assert_eq!(
        crate::actions::parts_of_the_full_check(&without_miri, &[]),
        crate::tests::both_parts_refused(&["`Unsafe code under Miri` runs in no part"]),
        "a part left out, in both checks"
    );
    let without_fuzz: Vec<crate::Part> = crate::full_parts()
        .into_iter()
        .filter(|part| *part != crate::Part::Fuzz)
        .collect();
    assert_eq!(
        crate::actions::parts_of_the_full_check(&without_fuzz, &[crate::Part::Fuzz]),
        crate::tests::both_parts_refused(&[
            "fuzz: `Fresh WGSL fuzzing corpora` runs in no part of the matrix, which a \
             platform part only repeats",
            "fuzz: `WGSL fuzzing of validate: 100000 inputs from every tracked shader` runs in \
             no part of the matrix, which a platform part only repeats",
            "fuzz: `WGSL fuzzing of kernel: 100000 inputs from every tracked shader` runs in no \
             part of the matrix, which a platform part only repeats",
            "`Fresh WGSL fuzzing corpora` runs in no part",
            "`WGSL fuzzing of validate: 100000 inputs from every tracked shader` runs in no part",
            "`WGSL fuzzing of kernel: 100000 inputs from every tracked shader` runs in no part",
        ]),
        "a part left out of the matrix, run as a platform part instead, in both checks"
    );
    // The pieces of the default check's mutation of the changes, through the same step.
    let without_root: Vec<crate::Part> = crate::full_parts()
        .into_iter()
        .filter(|part| !matches!(part, crate::Part::Mutation(_)))
        .collect();
    assert_eq!(
        crate::actions::parts_of_the_full_check(&without_root, &[]),
        crate::tests::modes_refused(
            &[
                "`Rust mutation testing` runs in no part".to_owned(),
                crate::tests::unviable_reads(&crate::tests::final_reports_kept(&|report| {
                    !crate::tests::of_a_root_shard(report)
                })),
            ],
            &[
                "the root's shards of `Rust mutation testing of the changes` run in no part"
                    .to_owned(),
                crate::tests::unviable_reads(&crate::tests::final_reports_kept(&|report| {
                    !crate::tests::of_a_root_shard(report)
                })),
            ]
        ),
        "the root's shards in no part, in both checks"
    );
    let mut doubled = crate::full_parts();
    let first = *doubled
        .iter()
        .find(|part| matches!(part, crate::Part::Mutation(_)))
        .expect("a root shard");
    doubled.extend([first, crate::Part::VisualMutation]);
    assert_eq!(
        crate::actions::parts_of_the_full_check(&doubled, &[]),
        crate::tests::modes_refused(
            &doubled_problems(
                "`Rust mutation testing`",
                "`Rust mutation testing (GPU workspace)` runs in 2 parts"
            ),
            &doubled_problems(
                "`Rust mutation testing of the changes`",
                "the GPU workspace's piece of `Rust mutation testing of the changes` runs in 2 \
                 parts: mutation-visual, mutation-visual"
            ),
        ),
        "the first root shard and the visual part each twice, in both checks"
    );
}

/// What the parts gate says of a check whose mutation step is `mutation`, when the first
/// root shard's part and the visual part are each given twice, the GPU piece said as
/// `gpu`.
fn doubled_problems(mutation: &str, gpu: &str) -> Vec<String> {
    let every = crate::parts::final_reports();
    let roots = every
        .iter()
        .filter(|report| crate::tests::of_a_root_shard(report))
        .count();
    let read: Vec<String> = every
        .iter()
        .take(roots)
        .chain(every.first())
        .chain(every.get(roots))
        .chain(every.iter().skip(roots))
        .cloned()
        .collect();
    vec![
        "two parts are named mutation-0".to_owned(),
        "mutation-0: runs a second shard, whose report would replace the first".to_owned(),
        "two parts are named mutation-visual".to_owned(),
        format!("shard 0/12 of {mutation} runs in 2 parts: mutation-0, mutation-0"),
        gpu.to_owned(),
        "`Fresh visual corpus mutation report` runs in 2 parts".to_owned(),
        "`Visual corpus kills every mutant of the CPU reference's code that writes image \
         bytes` runs in 2 parts"
            .to_owned(),
        crate::tests::unviable_reads(&read),
    ]
}

/// A runner whose files all exist but cannot be read.
struct Unreadable(Fake);

impl Runner for Unreadable {
    fn run(&mut self, cmd: &Cmd) -> Result<(), CommandFailure> {
        self.0.run(cmd)
    }
    fn read(&mut self, _path: &str) -> io::Result<String> {
        Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"))
    }
    fn read_bytes(&mut self, _path: &str) -> io::Result<Vec<u8>> {
        Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"))
    }
    fn fresh_dir(&mut self, path: &str) -> io::Result<()> {
        self.0.fresh_dir(path)
    }
    fn sha256(&mut self, _path: &str) -> io::Result<String> {
        Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"))
    }
    fn files_below(&mut self, _dir: &str) -> io::Result<Vec<String>> {
        Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"))
    }
    fn tracked(&mut self, patterns: &[&str]) -> Result<Vec<String>, CommandFailure> {
        self.0.tracked(patterns)
    }
    fn capture(&mut self, cmd: &Cmd) -> Result<String, CommandFailure> {
        self.0.capture(cmd)
    }
    fn run_for_stdout(&mut self, cmd: &Cmd) -> Ran {
        self.0.run_for_stdout(cmd)
    }
    fn write(&mut self, path: &str, text: &str) -> io::Result<()> {
        self.0.write(path, text)
    }
    fn parallelism(&mut self) -> NonZeroUsize {
        self.0.parallelism()
    }
    fn jobs_cap(&mut self) -> Result<Option<NonZeroUsize>, String> {
        self.0.jobs_cap()
    }
    fn environment(&mut self) -> crate::Environment {
        self.0.environment()
    }
    fn clock(&mut self) -> Duration {
        self.0.clock()
    }
}

#[test]
fn an_unreadable_runner_hashes_and_walks_nothing() {
    let mut unreadable = Unreadable(passing());
    assert_eq!(
        unreadable
            .sha256("Cargo.toml")
            .map_err(|error| (error.kind(), error.to_string())),
        Err((io::ErrorKind::PermissionDenied, "denied".to_owned())),
        "no digest"
    );
    assert_eq!(
        unreadable
            .files_below("crates")
            .map_err(|error| (error.kind(), error.to_string())),
        Err((io::ErrorKind::PermissionDenied, "denied".to_owned())),
        "no walk"
    );
}

#[test]
fn refuses_the_conflict_markers_a_real_merge_left_in_each_style() {
    for (style, lines) in [
        ("merge", [1_u8, 3, 5].as_slice()),
        ("zdiff3", &[1, 3, 5, 7]),
    ] {
        let repo = scratch(&format!("conflict-{style}"));
        let _init = hermetic_git(&repo, &["init", "--quiet", "--initial-branch=main"]);
        let write =
            |path: &str, bytes: &[u8]| std::fs::write(repo.join(path), bytes).expect("a file");
        write(".gitattributes", b"* text=auto eol=lf\n*.wasm binary\n");
        // A binary file that holds a marker line: declared binary, never read.
        write("engine.wasm", b"\xff\x00\n<<<<<<< not text\n");
        write("gain.rs", b"base\n");
        let commit = |message: &str| {
            let _added = hermetic_git(&repo, &["add", "--all"]);
            let _committed = hermetic_git(&repo, &["commit", "--quiet", "-m", message]);
        };
        commit("base");
        let _branch = hermetic_git(&repo, &["checkout", "--quiet", "-b", "side"]);
        write("gain.rs", b"side\n");
        commit("side");
        let _back = hermetic_git(&repo, &["checkout", "--quiet", "main"]);
        write("gain.rs", b"main\n");
        commit("main");
        let mut runner = system(repo.path());
        assert_eq!(
            conflict_markers(&mut runner),
            Ok(()),
            "{style}: no conflict yet"
        );
        let (merged, _) = hermetic_git_ending(
            &repo,
            &[
                "-c",
                &format!("merge.conflictStyle={style}"),
                "merge",
                "--quiet",
                "side",
            ],
        );
        assert!(!merged, "{style}: the merge conflicts");
        // The honest mistake: the conflict committed unresolved.
        commit("merged");
        assert_eq!(
            conflict_markers(&mut runner),
            Err(Failure {
                summary: format!("{} problems, listed above", lines.len()),
                details: lines
                    .iter()
                    .map(|line| format!("gain.rs:{line}: a conflict marker git left, unresolved"))
                    .collect(),
                usage: false,
            }),
            "{style}: every marker git wrote, none in the binary file"
        );
        // A binary file the attributes do not declare cannot be read as text.
        write("logo.png", b"\xff\xfe");
        commit("logo");
        assert_eq!(
            conflict_markers(&mut runner),
            failed(
                "cannot read logo.png: stream did not contain valid UTF-8 (a binary file is declared `*.<extension> binary` in \
                 .gitattributes)"
            ),
            "{style}: says how to declare it"
        );
        let declared = b"* text=auto eol=lf\n*.wasm binary\n*.png binary\n";
        write(".gitattributes", declared);
        write("gain.rs", b"main\n");
        assert_eq!(
            conflict_markers(&mut runner),
            Ok(()),
            "{style}: the remedy followed"
        );
    }
}

#[test]
fn says_why_it_cannot_read_the_attributes_or_list_the_files() {
    let mut missing = passing();
    let _removed = missing.files.remove(crate::GIT_ATTRIBUTES);
    assert_eq!(
        conflict_markers(&mut missing).map_err(|failure| failure.summary),
        Err("cannot read .gitattributes: missing".to_owned()),
        "no attributes: nothing tells the binary files apart"
    );
    let mut unreadable = passing();
    let _replaced = unreadable.files.insert(
        crate::GIT_ATTRIBUTES.to_owned(),
        "*.{png,jpg} binary\n".to_owned(),
    );
    assert_eq!(
        conflict_markers(&mut unreadable),
        failed(
            ".gitattributes:1: declares files binary in another form than `*.<extension> \
             binary`, which the conflict marker gate reads"
        ),
        "a form the gate cannot read, refused rather than skipped"
    );
    let mut unlisted = passing();
    unlisted.broken = Some("list *".to_owned());
    assert_eq!(
        conflict_markers(&mut unlisted),
        failed(
            "cannot list the tracked files: `git ls-files -- *` exited with code 128: fatal: \
             not a git repository"
        ),
        "git cannot list the files"
    );
    assert_eq!(
        conflict_markers(&mut passing()),
        Ok(()),
        "the fake's files hold none"
    );
}

/// A cargo-mutants run whose report is [`crate::MUTANTS_OUT`], as a step, and its
/// doc-test pass on `missed`.
fn mutants_run(missed: &[&str]) -> (Vec<Step>, Cmd, Cmd) {
    let first = Cmd::new(
        "cargo",
        &[
            "mutants",
            "--output=.",
            crate::MUTANT_TEST_TOOL,
            crate::MUTANT_FAIL_FAST,
            "--",
            "--",
            crate::INCLUDE_IGNORED,
        ],
        Dir::Root,
    );
    let pass = crate::steps::doc_test_pass_command(&first, crate::MUTANTS_OUT, missed);
    let step = Step {
        name: "m".to_owned(),
        action: Action::RustMutants(first.clone()),
    };
    (vec![step], first, pass)
}

#[test]
fn tests_again_with_the_doc_tests_what_nextest_missed_and_nothing_else() {
    let names = [
        "crates/audio-core/src/block.rs:61:5: replace engine_block with ()",
        "crates/audio-core/src/math.rs:9:5: replace f -> u32 with 0",
    ];
    let missed_file = format!("{}/missed.txt", crate::MUTANTS_OUT);
    let (steps, first, pass) = mutants_run(&names);
    let missing = |fake: &mut Fake| {
        fake.refuse = Some(first.line());
        let _missed = fake
            .files
            .insert(missed_file.clone(), format!("{}\n{}\n", names[0], names[1]));
    };
    let mut clean = passing();
    assert_eq!(run_steps(&steps, &mut clean, &mut Vec::new()), Ok(()));
    let baseline = format!("read {}/log/baseline.log", crate::MUTANTS_OUT);
    assert_eq!(
        clean.ran,
        [first.line(), baseline.clone()],
        "nothing missed: one run, then its baseline's times read for the test order"
    );
    let caught_file = format!("{}/doc-tests/mutants.out/caught.txt", crate::MUTANTS_OUT);
    let mut caught = passing();
    missing(&mut caught);
    let _caught = caught
        .files
        .insert(caught_file.clone(), format!("{}\n{}\n", names[1], names[0]));
    let mut out = Vec::new();
    assert_eq!(run_steps(&steps, &mut caught, &mut out), Ok(()), "caught");
    assert_eq!(
        caught.ran,
        [
            first.line(),
            baseline,
            format!("read {missed_file}"),
            pass.line(),
            format!("read {caught_file}")
        ],
        "the missed mutants, read from the first run's report, tested again, then the \
         mutants the pass caught read from its own"
    );
    let mut unreported = passing();
    missing(&mut unreported);
    assert_eq!(
        run_steps(&steps, &mut unreported, &mut Vec::new()),
        failed(format!("m: cannot read {caught_file}: missing")),
        "a pass that succeeds without its report proves nothing"
    );
    for (listed, not_caught) in [
        (String::new(), format!("{}, {}", names[0], names[1])),
        (format!("{}\n", names[0]), names[1].to_owned()),
    ] {
        let mut partly = passing();
        missing(&mut partly);
        let _listed = partly.files.insert(caught_file.clone(), listed);
        assert_eq!(
            run_steps(&steps, &mut partly, &mut Vec::new()),
            failed(format!(
                "m: the doc-test pass did not catch every mutant it tested again: \
                 {not_caught}"
            )),
            "a pass that tested fewer mutants than it was given (a name its filters no \
             longer select) proves nothing of the others: {not_caught}"
        );
    }
    let said = String::from_utf8(out).expect("UTF-8");
    assert!(
        said.contains(&format!(
            "  2 mutants no test caught under nextest, tested again by cargo test, doc tests \
             included:\n    {}\n    {}\n  caught with the doc tests: 2 mutants\n",
            names[0], names[1]
        )),
        "said: {said}"
    );
    // Each call of the run that catches them broken, and each of its lines refused, in turn.
    let catching = || {
        let mut fake = passing();
        missing(&mut fake);
        let _reported = fake
            .files
            .insert(caught_file.clone(), format!("{}\n{}\n", names[1], names[0]));
        fake
    };
    assert_eq!(
        unrefused("the doc-test pass", &steps, &catching),
        Vec::<String>::new(),
        "each broken call and refused line stops it"
    );
    let mut still = passing();
    missing(&mut still);
    still.fail = Some(pass.line());
    assert_eq!(
        run_steps(&steps, &mut still, &mut Vec::new()),
        failed(format!("m: `{}` exited with code 3", pass.line())),
        "any other failure of the pass fails the step"
    );
}

#[test]
fn judges_only_the_mutants_it_was_given_whatever_the_pass_exits_with() {
    let names = [
        "crates/audio-core/src/block.rs:61:5: replace engine_block with ()",
        "crates/audio-core/src/math.rs:9:5: replace f -> u32 with 0",
    ];
    let missed_file = format!("{}/missed.txt", crate::MUTANTS_OUT);
    let caught_file = format!("{}/doc-tests/mutants.out/caught.txt", crate::MUTANTS_OUT);
    let (steps, first, pass) = mutants_run(&names);
    let missing = |fake: &mut Fake| {
        fake.refuse = Some(first.line());
        let _missed = fake
            .files
            .insert(missed_file.clone(), format!("{}\n{}\n", names[0], names[1]));
    };
    // cargo-mutants 27.1.0 adds every deletion of a struct literal's field whatever its
    // filters: the pass then exits as missing mutants it was not given.
    let mut added = passing();
    missing(&mut added);
    let _added_refused = added
        .files
        .insert(format!("refuses {}", pass.line()), String::new());
    let _added_caught = added
        .files
        .insert(caught_file.clone(), format!("{}\n{}\n", names[0], names[1]));
    assert_eq!(
        run_steps(&steps, &mut added, &mut Vec::new()),
        Ok(()),
        "mutants it was not given, missed by the doc tests alone: judged by the first run"
    );
    let mut refused = passing();
    missing(&mut refused);
    let _refused_pass = refused
        .files
        .insert(format!("refuses {}", pass.line()), String::new());
    let _refused_caught = refused.files.insert(caught_file, format!("{}\n", names[0]));
    assert_eq!(
        run_steps(&steps, &mut refused, &mut Vec::new()),
        failed(format!(
            "m: the doc-test pass did not catch every mutant it tested again: {}",
            names[1]
        )),
        "a mutant given and missed by the doc tests too fails the step"
    );
}

#[test]
fn says_a_single_mutant_tested_again_as_one() {
    let name = "src/lib.rs:7:5: replace check with ()";
    let (steps, first, pass) = mutants_run(&[name]);
    let mut fake = passing();
    fake.refuse = Some(first.line());
    let _missed = fake.files.insert(
        format!("{}/missed.txt", crate::MUTANTS_OUT),
        format!("\n{name}\n\n"),
    );
    let _caught = fake.files.insert(
        format!("{}/doc-tests/mutants.out/caught.txt", crate::MUTANTS_OUT),
        format!("{name}\n"),
    );
    let mut out = Vec::new();
    assert_eq!(run_steps(&steps, &mut fake, &mut out), Ok(()));
    assert!(
        fake.ran.contains(&pass.line()),
        "blank lines name no mutant"
    );
    let said = String::from_utf8(out).expect("UTF-8");
    assert!(
        said.contains(&format!(
            "  1 mutant no test caught under nextest, tested again by cargo test, doc tests \
             included:\n    {name}\n  caught with the doc tests: 1 mutant\n"
        )),
        "said: {said}"
    );
}

#[test]
fn tests_nothing_again_after_a_failure_worse_than_a_missed_mutant() {
    let (steps, first, _) = mutants_run(&[]);
    let line = first.line();
    let missed_file = format!("{}/missed.txt", crate::MUTANTS_OUT);
    let mut timeout = passing();
    timeout.fail = Some(line.clone());
    let _missed = timeout
        .files
        .insert(missed_file.clone(), "src/lib.rs:1:1: x\n".to_owned());
    assert_eq!(
        run_steps(&steps, &mut timeout, &mut Vec::new()),
        failed(format!("m: `{line}` exited with code 3")),
        "a timeout (or a failing baseline) fails the step, missed mutants or not"
    );
    assert_eq!(
        timeout.ran,
        [
            line.clone(),
            format!("read {}/log/baseline.log", crate::MUTANTS_OUT)
        ],
        "no report read, no pass: only the baseline's times, for the test order"
    );
    let mut killed = passing();
    killed.killed = Some(line.clone());
    assert_eq!(
        run_steps(&steps, &mut killed, &mut Vec::new()),
        failed(format!("m: `{line}` was stopped by signal 9 (SIGKILL)")),
        "stopped"
    );
    let mut unlisted = passing();
    unlisted.refuse = Some(line.clone());
    let _blank = unlisted.files.insert(missed_file.clone(), "\n".to_owned());
    assert_eq!(
        run_steps(&steps, &mut unlisted, &mut Vec::new()),
        failed(format!("m: `{line}` exited with code 2")),
        "a run that says it missed mutants but names none fails as it ended"
    );
    let mut unreported = passing();
    unreported.refuse = Some(line);
    assert_eq!(
        run_steps(&steps, &mut unreported, &mut Vec::new()),
        failed(format!("m: cannot read {missed_file}: missing")),
        "its report is read"
    );
}

/// What the steps say when they run on `fake`, which they must pass.
fn said_after(steps: &[Step], fake: &mut Fake) -> String {
    let mut out = Vec::new();
    assert_eq!(run_steps(steps, fake, &mut out), Ok(()), "never fails");
    String::from_utf8(out).expect("UTF-8")
}

#[test]
fn ends_each_mutation_run_with_what_its_baseline_suggests_of_the_test_order() {
    let (steps, _, _) = mutants_run(&[]);
    let log = format!("{}/log/baseline.log", crate::MUTANTS_OUT);
    let config = crate::CargoWorkspace::Root.nextest_config();
    let mut slow = passing();
    let _slow_log = slow.files.insert(
        log.clone(),
        "        PASS [   2.500s] (1/2) audio-core limiter::tests::new\n        PASS [   \
         0.010s] (2/2) audio-core limiter::tests::holds\n"
            .to_owned(),
    );
    let suggested = said_after(&steps, &mut slow);
    assert!(
        suggested.contains(&format!(
            "  test order: 2 tests to move in the slow group of {config} (moving them in saves \
             up to 2.500 s a mutant a faster test catches waits; a test slower than measured \
             under load may rather need speeding up):\n    run last: audio-core \
             limiter::tests::new (2.500 s)\n    run with the others: audio-core \
             limiter::tests::holds (0.010 s)\n"
        )),
        "said: {suggested}"
    );
    let mut unreadable = passing();
    let _colored = unreadable.files.insert(
        log.clone(),
        "        \u{1b}[32mPASS\u{1b}[0m [   2.500s] (1/1) audio-core limiter::tests::new\n"
            .to_owned(),
    );
    let unmeasured = said_after(&steps, &mut unreadable);
    assert!(
        unmeasured.contains(&format!(
            "  test order: no suggestion, no test time read from {log}, in a form of nextest's \
             output this reader does not know\n"
        )),
        "a log the reader cannot read says so, never as a group as measured: {unmeasured}"
    );
    let mut unconfigured = passing();
    let _empty_log = unconfigured.files.insert(log.clone(), String::new());
    let _config = unconfigured.files.remove(config);
    let unread = said_after(&steps, &mut unconfigured);
    assert!(
        unread.contains(&format!(
            "  test order: no suggestion, cannot read {config}: missing\n"
        )),
        "said: {unread}"
    );
    let mut misconfigured = passing();
    let _blank_log = misconfigured.files.insert(log, String::new());
    let _retries = misconfigured
        .files
        .insert(config.to_owned(), "retries = 2\n".to_owned());
    let refused = said_after(&steps, &mut misconfigured);
    assert!(
        refused.contains(&format!(
            "  test order: no suggestion, {config} holds more than its slow group (the nextest \
             configuration gate says where)\n"
        )),
        "said: {refused}"
    );
}

#[test]
fn reads_the_gpu_workspace_s_baseline_and_slow_group_for_its_test_order() {
    let mut fake = passing();
    let _log = fake.files.insert(
        format!("{}/log/baseline.log", crate::GPU_MUTANTS_REPORT),
        "        PASS [   8.266s] (1/1) visual-gpu tests::gives\n".to_owned(),
    );
    let _unviable = fake.files.insert(
        format!("{}/unviable.txt", crate::GPU_MUTANTS_REPORT),
        String::new(),
    );
    let mut out = Vec::new();
    let step = Step {
        name: "g".to_owned(),
        action: Action::ApartMutants(crate::ApartWorkspace::Gpu, Vec::new()),
    };
    assert_eq!(run_steps(&[step], &mut fake, &mut out), Ok(()));
    let said = String::from_utf8(out).expect("UTF-8");
    assert!(
        said.contains(&format!(
            "slow group of {}",
            crate::CargoWorkspace::Apart(crate::ApartWorkspace::Gpu).nextest_config()
        )) && said.contains("    run last: visual-gpu tests::gives (8.266 s)\n"),
        "said: {said}"
    );
}

#[test]
fn refuses_nextest_configurations_it_cannot_list_or_read() {
    let step = [Step {
        name: "c".to_owned(),
        action: Action::CargoConfigGate,
    }];
    let mut unlisted = passing();
    unlisted.broken = Some("list *nextest.toml".to_owned());
    assert_eq!(
        run_steps(&step, &mut unlisted, &mut Vec::new()).map_err(|failure| failure.summary),
        Err(
            "c: cannot list the nextest configurations: `git ls-files -- *nextest.toml` \
             exited with code 128: fatal: not a git repository"
                .to_owned()
        )
    );
    let root = crate::CargoWorkspace::Root.nextest_config();
    let mut unread = passing();
    unread.broken = Some(format!("read {root}"));
    assert_eq!(
        run_steps(&step, &mut unread, &mut Vec::new()).map_err(|failure| failure.summary),
        Err(format!("c: cannot read {root}: not UTF-8"))
    );
    let mut both = passing();
    both.broken = Some(format!("read {}", crate::GPU_MANIFEST));
    let _extra = both
        .files
        .insert("tooling/nextest.toml".to_owned(), String::new());
    assert_eq!(
        run_steps(&step, &mut both, &mut Vec::new()).map_err(|failure| failure.summary),
        Err("c: 2 gates failed, listed above".to_owned()),
        "the manifests' gate and the nextest configurations' gate, each run"
    );
    let alias = "[alias]\n# The single entry point for project automation: cargo xtask \
                         check runs every check.\nxtask = \"run --package xtask --locked --quiet \
                         --\"\n";
    // Finding NB-1 of the seventh deep review of visual block 2 (#34): the Cargo
    // configuration's gate stopped the step before the other two ran.
    let mut config = passing();
    add(&mut config, crate::CARGO_CONFIG_FILE, "x = 1\n");
    put(&mut config, "tooling/nextest.toml", "");
    assert_eq!(
        run_steps(&step, &mut config, &mut Vec::new()),
        Err(Failure {
            summary: "c: 2 gates failed, listed above".to_owned(),
            details: [
                "expected:",
                alias,
                "found:",
                &format!("{alias}x = 1\n"),
                ".cargo/config.toml differs from the configuration xtask expects (no build \
                 flag, a locked alias)",
                "tooling/nextest.toml: a nextest configuration outside a workspace's own \
                 (`.config/nextest.toml` at its root), which no gate reads",
            ]
            .map(str::to_owned)
            .to_vec(),
            usage: false,
        })
    );
}

#[test]
fn names_each_gpu_mutant_from_the_root_and_drops_blank_lines() {
    assert_eq!(
        crate::actions::from_the_root(
            crate::ApartWorkspace::Gpu,
            "src/a.rs:1:1: x\n\n  \nsrc/b.rs:2:2: y"
        ),
        "crates/visual-gpu/src/a.rs:1:1: x\ncrates/visual-gpu/src/b.rs:2:2: y\n"
    );
    assert_eq!(
        crate::actions::from_the_root(crate::ApartWorkspace::Gpu, ""),
        "",
        "none"
    );
}

#[test]
fn names_what_it_cannot_read_of_the_cpu_reference_and_the_build_time_code() {
    // The CPU reference is the GPU renderer's: the root's tree and the GPU workspace's.
    for workspace in [
        crate::CargoWorkspace::Root,
        crate::CargoWorkspace::Apart(crate::ApartWorkspace::Gpu),
    ] {
        let mut fake = passing();
        fake.broken = Some(crate::cpu_reference_command(workspace).line());
        assert_eq!(
            super::cpu_reference(&mut fake),
            failed(format!(
                "cannot read the CPU reference's tree: cannot run `{}`: not found",
                crate::cpu_reference_command(workspace).line()
            )),
            "{workspace:?}"
        );
        let mut listing = passing();
        listing.broken = Some(crate::resolved_metadata_command(workspace).line());
        assert_eq!(
            super::build_time(&mut listing),
            failed(format!(
                "cannot list the crates the builds use: cannot run `{}`: not found",
                crate::resolved_metadata_command(workspace).line()
            )),
            "{workspace:?}"
        );
    }
}

#[test]
fn refuses_a_gpu_source_left_mutated() {
    let gate = [Step {
        name: "No mutant left in place in the GPU workspace".to_owned(),
        action: Action::MutantLeftGate,
    }];
    let search = crate::preflight::mutant_search_command().line();
    // The fake answers a capture it holds no answer for with exit code 1: grep's "none".
    assert_eq!(
        run_steps(&gate, &mut passing(), &mut Vec::new()),
        Ok(()),
        "grep found none"
    );
    let mut found = passing();
    let _found = found.files.insert(
        format!("capture {search}"),
        "crates/visual-gpu/src/lib.rs:2:    0 /* ~ changed by cargo-mutants ~ */\n".to_owned(),
    );
    assert_eq!(
        run_steps(&gate, &mut found, &mut Vec::new()),
        failed(
            "No mutant left in place in the GPU workspace: a mutant left in place by a stopped \
             mutation run (each file named restores from the index, which keeps what you \
             staged, by the hint after it): crates/visual-gpu/src/lib.rs:2 holds \
             cargo-mutants' marker: restore it when it holds no change of yours (see: git \
             restore --worktree -- ':/crates/visual-gpu/src/lib.rs')"
        ),
        "a source holding the marker"
    );
    // Any other ending, here grep not started, fails the search.
    let mut fake = passing();
    fake.broken = Some(search.clone());
    assert_eq!(
        run_steps(&gate, &mut fake, &mut Vec::new()),
        failed(format!(
            "No mutant left in place in the GPU workspace: cannot search the GPU workspace for \
             a mutant left in place: cannot run `{search}`: not found"
        )),
        "grep not started"
    );
}

#[test]
fn requires_the_spec_index_to_link_every_specification() {
    use crate::actions::spec_index_gate;
    let files = [
        "spec/README.md",
        "spec/render-hash.md",
        "spec/render-hash-vectors.json",
    ]
    .map(str::to_owned);
    let index = "# spec\n\n| [`render-hash.md`](render-hash.md) | The hash, its [vectors](render-hash-vectors.json#format) |\nSee [the project](../README.md) and [the site](https://example.org/a.md).\n";
    assert_eq!(
        spec_index_gate(&files, index),
        Ok(()),
        "every specification linked, an anchor apart; links outside spec/ are not its"
    );
    assert_eq!(
        spec_index_gate(&files, "# spec\n\n[`render-hash.md`](render-hash.md)\n"),
        failed(
            "specifications not indexed: spec/README.md does not link render-hash-vectors.json \
             (`[…](render-hash-vectors.json)`)"
        ),
        "a specification no reader finds from the index (named, not linked, does not count)"
    );
    assert_eq!(
        spec_index_gate(
            &files,
            &format!("{index}[the old one](render-hash-v1.md) and [nothing]()\n")
        ),
        failed(
            "specifications not indexed: spec/README.md links render-hash-v1.md, which is not a \
             tracked file of spec/"
        ),
        "a link to a specification that is gone; an empty link is none"
    );
    assert_eq!(
        spec_index_gate(
            &files,
            "[`render-hash.md`](render-hash.md) [a](render-hash-vectors.json"
        ),
        failed(
            "specifications not indexed: spec/README.md does not link render-hash-vectors.json \
             (`[…](render-hash-vectors.json)`)"
        ),
        "a link never closed is none"
    );
}

#[test]
fn holds_the_tracked_specifications_to_their_index() {
    let step = [Step {
        name: "Every part described in a README".to_owned(),
        action: Action::ReadmeGate,
    }];
    let with_index = |index: &str| {
        let mut fake = passing();
        for (path, text) in [
            ("spec/render-hash.md", "# The hash\n"),
            ("spec/README.md", index),
        ] {
            let _spec = fake.files.insert(path.to_owned(), text.to_owned());
        }
        fake
    };
    assert_eq!(
        run_steps(
            &step,
            &mut with_index(
                "[`render-hash.md`](render-hash.md)\n[v](safe-message-vectors.json)\n[l](limitations.md)\n[m](measurements.md)\n[r](limiter-rest-vectors.json)\n"
            ),
            &mut Vec::new()
        ),
        Ok(()),
        "the index, read among the READMEs, links the specification"
    );
    assert_eq!(
        run_steps(
            &step,
            &mut with_index(
                "# spec\n[v](safe-message-vectors.json)\n[l](limitations.md)\n[m](measurements.md)\n[r](limiter-rest-vectors.json)\n"
            ),
            &mut Vec::new()
        ),
        failed(
            "Every part described in a README: specifications not indexed: spec/README.md does \
             not link render-hash.md (`[…](render-hash.md)`)"
        ),
        "a specification the index does not link"
    );
}

#[test]
fn reads_the_reviews_and_the_specifications() {
    let step = [Step {
        name: "names".to_owned(),
        action: Action::UnviableNamesGate,
    }];
    let mut cited = passing();
    let _spec = cited.files.insert(
        "spec/benchmarks.md".to_owned(),
        "Held by `rebuilds_a_new_path_by_sixteen_turns`.\n".to_owned(),
    );
    assert_eq!(
        run_steps(&step, &mut cited, &mut Vec::new()),
        failed(
            "names: spec/benchmarks.md:1: names `rebuilds_a_new_path_by_sixteen_turns`, which \
             no Rust source defines as a function: a specification names a test as it is now, \
             or says what it measured without the name"
        ),
        "a specification read among the tracked files"
    );
    let _added = cited.files.insert(
        crate::UNVIABLE_REVIEWED.to_owned(),
        "crates/a/src/b.rs: replace g with () -- a reason naming no test\n".to_owned(),
    );
    assert_eq!(
        run_steps(&step, &mut cited, &mut Vec::new()).map_err(|failure| format!(
            "{}\n{}",
            failure.summary,
            failure.details.join("\n")
        )),
        Err("names: 2 gates failed, listed above\nmutants-unviable.txt:1: its reason names no test: a review names the test that kills its mutant's viable variant\nspec/benchmarks.md:1: names `rebuilds_a_new_path_by_sixteen_turns`, which no Rust source defines as a function: a specification names a test as it is now, or says what it measured without the name".to_owned()),
        "both refusals, the review, however old, and the specification"
    );
    // The TypeScript tests, and the index among the specifications: the test of a reader no
    // row names, then named by one; test code alone is read.
    let mut reader = passing();
    for path in ["bindings/a/ts/a.ts", "bindings/a/test/a.test.ts"] {
        let _script = reader.files.insert(
            path.to_owned(),
            "\"reads it only as bless writes it\"\n".to_owned(),
        );
    }
    assert_eq!(
        run_steps(&step, &mut reader, &mut Vec::new()),
        failed(
            "names: bindings/a/test/a.test.ts:1: `## Files only a tool writes` of spec/README.md \
             does not name \"reads it only as bless writes it\", the test of a reader of a file \
             only a tool writes: name it in that file's row"
        ),
        "a reader's test the index does not name"
    );
    let _index = reader.files.insert(
        "spec/README.md".to_owned(),
        "## Files only a tool writes\n\n| \"reads it only as bless writes it\" |\n".to_owned(),
    );
    assert_eq!(
        run_steps(&step, &mut reader, &mut Vec::new()),
        Ok(()),
        "named by the index"
    );
    // Finding F5-3 of the fourth deep review of visual block 2 (#34): the corpus's
    // exemptions name the test that proves each instead, and no gate read those names, so
    // a test renamed left its exemption's reason stale.
    for (reason, problem) in [
        (
            "killed by renamed_since_it_was_reviewed",
            "names: 2 gates failed, listed above\n\
             mutants-corpus-exempt.txt:2: names `renamed_since_it_was_reviewed`, which no Rust \
             source defines as a function: a review names the test that kills its viable variant \
             as it is now\n\
             mutants-corpus-exempt.txt:2: its reason names no test: a review names the test that kills its \
             mutant's viable variant",
        ),
        (
            "no test named",
            "names: mutants-corpus-exempt.txt:2: its reason names no test: a review names the \
             test that kills its mutant's viable variant\n",
        ),
    ] {
        let mut stale = passing();
        let _exempt = stale.files.insert(
            crate::CORPUS_EXEMPT.to_owned(),
            format!(
                "# Reviewed.\ncrates/visual-core/src/image.rs: replace f with () -- {reason}\n"
            ),
        );
        let found = run_steps(&step, &mut stale, &mut Vec::new());
        assert_eq!(
            found.map_err(|failure| format!("{}\n{}", failure.summary, failure.details.join("\n"))),
            Err(problem.to_owned()),
            "{reason}"
        );
    }
}

#[test]
fn ties_the_versions_both_lock_files_share_in_the_build_time_step() {
    let mut fake = passing();
    let _drifted = fake.files.insert(
        format!(
            "capture {}",
            crate::resolved_metadata_command(crate::CargoWorkspace::Apart(crate::ApartWorkspace::Gpu)).line()
        ),
        r#"{"packages":[{"name":"libm","version":"0.2.15","source":"registry+x","targets":[{"kind":["lib"]}]}]}"#.to_owned(),
    );
    // The WGSL tools resolve no libm here, so that the root's pair alone differs.
    let _none = fake
        .files
        .insert(wgsl_resolved(), r#"{"packages":[]}"#.to_owned());
    let refused = super::build_time(&mut fake).expect_err("two versions of libm");
    assert_eq!(
        refused.summary,
        "the crates the root workspace and the GPU workspace resolve must be at one version in \
         both lock files: \
         libm: Cargo.lock resolves 0.2.16, crates/visual-gpu/Cargo.lock 0.2.15: bring them to \
         one version (see: cargo update --manifest-path \"$(git rev-parse --show-toplevel)/crates/visual-gpu/Cargo.toml\" \
         -p libm@0.2.15 --precise 0.2.16)",
        "the root's metadata against the GPU workspace's, beside the build-time code gate"
    );
}

#[test]
fn refuses_a_package_source_its_readme_does_not_name() {
    // Lesson 5 of the third deep review of visual block 2 (#34), from finding C10-11: the
    // playground's README listed some of its modules and not the seven added after its table.
    let readme = |text: &str| vec![("apps/app/README.md".to_owned(), text.to_owned())];
    let sources: Vec<String> = [
        "apps/app/src/a.ts",
        "apps/app/src/cli/bin.ts",
        "apps/app/src/env.d.ts",
        "apps/app/ts/b.tsx",
        "apps/app/test/a.test.ts",
        "apps/app/e2e/a.spec.ts",
        "apps/app/vite.config.ts",
        "apps/other/src/c.ts",
    ]
    .map(str::to_owned)
    .to_vec();
    assert_eq!(
        crate::actions::module_table_gate(
            &sources,
            &readme("| `src/a.ts` | a |\n| `src/cli/` | the tool |\n| `ts/b.tsx`, `x` | b |"),
            &["apps/app"]
        ),
        Ok(()),
        "every source named, by its path or its directory's; declarations, tests and \
         configurations apart"
    );
    assert_eq!(
        crate::actions::module_table_gate(
            &sources,
            &readme("`src/a.ts` src/cli/bin.ts `lib/` `src/cli`"),
            &["apps/app"]
        ),
        failed(
            "modules not described: 2 problems, listed above\n\
             apps/app/README.md does not name src/cli/bin.ts (`src/cli/bin.ts`, or its directory)\n\
             apps/app/README.md does not name ts/b.tsx (`ts/b.tsx`, or its directory)"
        )
    );
    assert_eq!(
        crate::actions::module_table_gate(&sources, &[], &["apps/app"]),
        failed(
            "modules not described: 3 problems, listed above\n\
             apps/app/README.md does not name src/a.ts (`src/a.ts`, or its directory)\n\
             apps/app/README.md does not name src/cli/bin.ts (`src/cli/bin.ts`, or its directory)\n\
             apps/app/README.md does not name ts/b.tsx (`ts/b.tsx`, or its directory)"
        ),
        "no README: the readme gate says it once"
    );
}

/// A step of the checks run on a runner.
type TextStep = fn(&mut dyn Runner) -> Result<(), Failure>;

#[test]
fn names_how_to_declare_a_binary_file_where_declaring_it_helps() {
    // Findings H13-5 of the fifth deep review of visual block 2 (#34) and K13-8 of the sixth:
    // one step of the two over the tracked text files failed bare, then both gave the remedy
    // whatever the error, and the hints step, which the declaration does not reach, gave it too.
    const REMEDY: &str = " (a binary file is declared `*.<extension> binary` in .gitattributes)";
    let steps: [(&str, TextStep, &str); 3] = [
        ("conflict markers", conflict_markers, REMEDY),
        ("retired patterns", super::retired_patterns, REMEDY),
        ("runnable hints", super::runnable_hints, ""),
    ];
    for (step, run, remedy) in steps {
        let mut binary = passing();
        binary.broken = Some("read README.md".to_owned());
        assert_eq!(
            run(&mut binary),
            failed(format!("cannot read README.md: not UTF-8{remedy}")),
            "{step}"
        );
        let mut denied = passing();
        put(&mut denied, "denies README.md", "");
        assert_eq!(
            run(&mut denied),
            failed("cannot read README.md: denied"),
            "{step}: no declaration helps"
        );
    }
}

/// A rule of a gate: the gate, the action of the step that runs it, what the step then says
/// (a hint's opening written `%see%`, its word `%word%`, a word the vocabulary refuses `%banned%`, so that no gate reads one
/// here), and the edit of the fake repository it refuses.
type Rule = (&'static str, Action, &'static str, fn(&mut Fake));

/// Puts `text` in the file `path` of `fake`.
fn put(fake: &mut Fake, path: &str, text: &str) {
    let _before = fake.files.insert(path.to_owned(), text.to_owned());
}

/// Puts `to` in place of `from` in the file `path` of `fake`, which holds it.
fn swap(fake: &mut Fake, path: &str, from: &str, to: &str) {
    let text = fake.files.get_mut(path).expect("a file of the fake");
    let edited = text.replacen(from, to, 1);
    assert_ne!(*text, edited, "{path} holds {from}");
    *text = edited;
}

/// The file of the fake holding what it answers to `cmd`.
fn captured(cmd: &Cmd) -> String {
    format!("capture {}", cmd.line())
}

/// The file of the fake holding the root workspace's metadata.
fn metadata() -> String {
    captured(&crate::metadata_command(crate::CargoWorkspace::Root))
}

/// The file of the fake holding the GPU workspace's resolved metadata.
fn gpu_resolved() -> String {
    captured(&crate::resolved_metadata_command(
        crate::CargoWorkspace::Apart(crate::ApartWorkspace::Gpu),
    ))
}

/// Gives a crate both GPU workspaces resolve, and the root does not, a version apart in
/// each: 0.4.1 in the renderer's lock, 0.4.0 in the WGSL tools'.
fn gpu_and_wgsl_apart(fake: &mut Fake) {
    let libm = r#""name":"libm","version":"0.2.16","source":"registry+x","targets":[{"kind":["custom-build"]}]"#;
    for (path, version) in [(gpu_resolved(), "0.4.1"), (wgsl_resolved(), "0.4.0")] {
        swap(
            fake,
            &path,
            libm,
            &format!(
                r#""name":"pollster","version":"{version}","source":"registry+x","targets":[]"#
            ),
        );
    }
}

/// The file of the fake holding the WGSL tools workspace's resolved metadata.
fn wgsl_resolved() -> String {
    captured(&crate::resolved_metadata_command(
        crate::CargoWorkspace::Apart(crate::ApartWorkspace::Wgsl),
    ))
}

/// Adds `text` at the end of the file `path` of `fake`.
fn add(fake: &mut Fake, path: &str, text: &str) {
    fake.files
        .entry(path.to_owned())
        .or_default()
        .push_str(text);
}

/// The rules of the gates over test code.
fn test_code_rules() -> Vec<Rule> {
    vec![
        (
            "fuzz_targets_gate",
            Action::UntestedTargetsGate,
            "step: FUZZ_TARGETS: kernel is no program of tooling/wgsl/fuzz/Cargo.toml",
            |fake| {
                let kernel = r#",{"kind":["bin"],"name":"kernel","src_path":"/r/tooling/wgsl/fuzz/fuzz_targets/kernel.rs","test":true,"doctest":false}"#;
                swap(
                    fake,
                    &captured(&super::metadata_command(crate::Checked::Fuzz)),
                    kernel,
                    "",
                );
            },
        ),
        (
            "exact_errors_gate",
            Action::TestCodeGate,
            "step: crates/audio-core/tests/vague.rs:2: `f` judges an error by `is_err`: compare it whole, or review the function in INEXACT_ERRORS with why its text cannot be known (crates/xtask/src/exact_errors.rs)",
            |fake| {
                put(
                    fake,
                    "crates/audio-core/tests/vague.rs",
                    "#![forbid(unsafe_code)]\nfn f() { x.is_err(); }\n",
                );
            },
        ),
        (
            "test_data_gate",
            Action::TestDataGate,
            "step: crates/audio-core/src/a_tests.rs:1: the tests of audio-core read `crates/x.json`, which is not in its test_data",
            |fake| {
                put(
                    fake,
                    "crates/audio-core/src/a_tests.rs",
                    "const A: &str = include_str!(\"../../x.json\");\n",
                );
            },
        ),
        (
            "safe_vectors_gate",
            Action::TestDataGate,
            "visual-cli: declares `conformance/visual/` as test data, which no test of it reads\nvisual-cli: declares `spec/safe-message-vectors.json` as test data, which no test of it reads\n2 problems, listed above\nvisual-cli: a tool whose tests read no spec/safe-message-vectors.json: escape and bound the untrusted text it prints by the shared rule and test it against the vectors, or list it in ESCAPED_ELSEWHERE with why (crates/xtask/src/test_code.rs)\nstep: 2 gates failed, listed above",
            |fake| {
                put(fake, "crates/visual-cli/tests/data.rs", "");
            },
        ),
        (
            "decimals_gate",
            Action::TestDataGate,
            "step: every decimal of the tracked JSON files is read exactly, with the digits its value needs: spec/x.json: `1.0000000000000001` has more significant digits than its value needs: write `1e0`",
            |fake| {
                put(fake, "spec/x.json", "{\"a\": 1.0000000000000001}\n");
            },
        ),
        (
            "unviable_names_gate",
            Action::UnviableNamesGate,
            "mutants-unviable.txt:1: names `a_test_now_gone`, which no Rust source defines as a function: a review names the test that kills its viable variant as it is now\nmutants-unviable.txt:1: its reason names no test: a review names the test that kills its mutant's viable variant\nstep: 2 gates failed, listed above",
            |fake| {
                swap(
                    fake,
                    crate::UNVIABLE_REVIEWED,
                    "killed by traces_a_point_of_its_image",
                    "killed by a_test_now_gone",
                );
            },
        ),
        (
            "reader_tests_gate",
            Action::UnviableNamesGate,
            "step: spec/README.md: `## Files only a tool writes` does not name `reads_it_only_as_bless_writes_it`, the test of a reader of a file only a tool writes: name it in that file's row",
            |fake| {
                put(
                    fake,
                    "crates/audio-core/tests/reader.rs",
                    "#[test]\nfn reads_it_only_as_bless_writes_it() {}\n",
                );
            },
        ),
        (
            "reader_tests_gate",
            Action::UnviableNamesGate,
            "step: bindings/a/test/a.test.ts:1: `## Files only a tool writes` of spec/README.md does not name \"reads it only as bless writes it\", the test of a reader of a file only a tool writes: name it in that file's row",
            |fake| {
                put(
                    fake,
                    "bindings/a/test/a.test.ts",
                    "test(\"reads it only as bless writes it\", () => {});\n",
                );
            },
        ),
    ]
}

/// The rules of the gates over Rust code.
fn rust_rules() -> Vec<Rule> {
    vec![
        (
            "unsafe_gate",
            Action::UnsafeGate,
            "step: the lint against unsafe code: crates/audio-core/src/u.rs:1: names `unsafe` outside UNSAFE_FILES and the unit tests they declare: rustc does not lint code expanded from another crate's macro, so unsafe code is written only where Miri and the audit see it",
            |fake| put(fake, "crates/audio-core/src/u.rs", "unsafe fn f() {}\n"),
        ),
        (
            "library_lints_gate",
            Action::LibraryLintsGate,
            "step: the lints of the libraries: crates/audio-core/src/lib.rs holds no leading attribute exactly `#![deny(clippy::exhaustive_enums)]` (one lint per attribute)",
            |fake| {
                swap(
                    fake,
                    "crates/audio-core/src/lib.rs",
                    "#![deny(clippy::exhaustive_enums)]\n",
                    "",
                );
            },
        ),
        (
            "no_std_portability_gate",
            Action::LibraryLintsGate,
            "step: the portability of the `no_std` crates: crates/audio-core/src/x.rs declares `no_std` but is not the root `src/lib.rs` of a crate of RUST_CRATES, the one root this gate reads",
            |fake| put(fake, "crates/audio-core/src/x.rs", "#![no_std]\n"),
        ),
        (
            "untested_targets_gate",
            Action::UntestedTargetsGate,
            "step: crates/x/src/lib.rs: its doc tests are turned off (`doctest = false`): they would never run",
            |fake| swap(fake, &metadata(), "\"doctest\":true", "\"doctest\":false"),
        ),
        (
            "compile_fail_codes_gate",
            Action::UntestedTargetsGate,
            "step: crates/audio-core/src/x.rs:1: a compile_fail doc test that names no error code (`compile_fail,E…`), so rustdoc accepts it whatever it fails with: name the code it fails with",
            |fake| put(fake, "crates/audio-core/src/x.rs", "//! ```compile_fail\n"),
        ),
        (
            "cpu_reference_gate",
            Action::CpuReferenceGate,
            "the root's tree:\nvisual-core v0.2.0 (/r/crates/visual-core)\n\nthe GPU workspace's tree:\nvisual-core v0.3.0 (/r/crates/visual-core)\n\nstep: the GPU workspace builds the CPU reference (visual-core, visual-boxes) otherwise than the root, so that its tests would compare the GPU's images with another reference than the shipped one",
            |fake| {
                let tree = crate::cpu_reference_command(crate::CargoWorkspace::Apart(
                    crate::ApartWorkspace::Gpu,
                ));
                put(
                    fake,
                    &captured(&tree),
                    "visual-core v0.3.0 (/r/crates/visual-core)\n",
                );
            },
        ),
        (
            "float_gate",
            Action::FloatMethodGate,
            "`f64::sin` is neither banned in clippy.toml nor reviewed as deterministic (DETERMINISTIC_FLOAT_METHODS in xtask)\nclippy.toml bans `f64::tan`, which the pinned toolchain does not have\nstep: the float methods of the pinned toolchain: 2 problems, listed above",
            |fake| swap(fake, crate::CLIPPY_TOML, "f64::sin", "f64::tan"),
        ),
        (
            "loaded_files_gate",
            Action::LoadedFilesGate,
            "step: a.txt: read by the build of `fpenv` (fpenv), outside its crate",
            |fake| {
                let stem = "/t/debug/deps/fpenv-1";
                put(
                    fake,
                    &format!("{stem}.d"),
                    &crate::tests::dep_info(stem, &[crate::ASSEMBLY_FILES[0], "a.txt"]),
                );
            },
        ),
        (
            "validated_shaders_gate",
            Action::LoadedFilesGate,
            "step: crates/visual-gpu/tests/shaders.rs validates crates/visual-boxes/src/square.wgsl as `visual_core::SQUARE_WGSL`, a constant of another crate than the one holding the shader",
            |fake| {
                swap(
                    fake,
                    crate::loaded_files::SHADER_TEST_SOURCE,
                    "visual_boxes::SQUARE_WGSL",
                    "visual_core::SQUARE_WGSL",
                );
            },
        ),
    ]
}

/// The rules of the gates over dependencies.
fn dependency_rules() -> Vec<Rule> {
    vec![
        (
            "dependency_gate",
            Action::DependencyGate,
            "step: direct dependencies must be reviewed in dependencies.txt and keep their names: x depends on serde_json renamed `core`: a dependency keeps its package's name, so that no name (`core`, `std` …) can stand for another crate",
            |fake| {
                swap(
                    fake,
                    &metadata(),
                    "{\"name\":\"serde_json\",",
                    "{\"name\":\"serde_json\",\"rename\":\"core\",",
                );
            },
        ),
        (
            "pin_gate",
            Action::PinGate,
            "step: x: serde_json (normal) is required as ``: pin it to one version, `=X.Y.Z`, in its Cargo.toml, so that an update, which can move bits, is decided alone (spec/engine-design.md, decision 29)",
            |fake| {
                swap(
                    fake,
                    crate::DEPENDENCIES_REVIEWED,
                    "reads JSON",
                    "bit-defining: reads JSON",
                );
            },
        ),
        (
            "features_gate",
            Action::PinGate,
            "step: each crate requests the features it relies on in its own manifest: audio-cli: \
             its dependency on serde_json does not request `float_roundtrip`, which it relies \
             on: add `features = [\"float_roundtrip\"]` to it in its Cargo.toml",
            |fake| {
                swap(
                    fake,
                    &metadata(),
                    r#""name":"audio-cli","manifest_path":"/r/crates/audio-cli/Cargo.toml","dependencies":[{"name":"serde_json","kind":null,"req":"=1.0.0","features":["float_roundtrip"]}]"#,
                    r#""name":"audio-cli","manifest_path":"/r/crates/audio-cli/Cargo.toml","dependencies":[{"name":"serde_json","kind":null,"req":"=1.0.0","features":[]}]"#,
                );
            },
        ),
        (
            "library_gate",
            Action::LibraryGate,
            "step: audio-patch: not in the cargo metadata, so its dependencies cannot be checked",
            |fake| swap(fake, &metadata(), "\"audio-patch\"", "\"other\""),
        ),
        (
            "wgsl_standalone_gate",
            Action::LibraryGate,
            "step: wgsl-test depends on visual-core (normal, /r/crates/visual-core): the WGSL tools depend on no other part of the project, so that each can be published alone and its mutants tested in copies of its workspace; move what it needs into tooling/wgsl, or the dependency out of it",
            |fake| {
                swap(
                    fake,
                    &captured(&super::metadata_command(crate::Checked::Tested(
                        crate::CargoWorkspace::Apart(crate::ApartWorkspace::Wgsl),
                    ))),
                    r#""name":"wgsl-test","manifest_path":"/r/tooling/wgsl/wgsl-test/Cargo.toml","dependencies":[]"#,
                    r#""name":"wgsl-test","manifest_path":"/r/tooling/wgsl/wgsl-test/Cargo.toml","dependencies":[{"name":"visual-core","path":"/r/crates/visual-core"}]"#,
                );
            },
        ),
        (
            "shared_tests_gate",
            Action::LibraryGate,
            "step: visual-hash: only tests reach it, so a change to it can weaken the tests of every crate using it: give it CrateRole::SharedTests",
            |fake| {
                swap(
                    fake,
                    &metadata(),
                    "{\"name\":\"visual-hash\",\"kind\":null",
                    "{\"name\":\"visual-hash\",\"kind\":\"dev\"",
                );
            },
        ),
    ]
}

/// The rules of the gates over licenses.
fn license_rules() -> Vec<Rule> {
    vec![
        (
            "part_license_gate",
            Action::PartLicenseGate,
            "step: crates/x: the crate x is under MIT, not MIT OR Apache-2.0",
            |fake| {
                swap(
                    fake,
                    &metadata(),
                    "{\"license\":\"MIT OR Apache-2.0\",\"name\":\"x\"",
                    "{\"license\":\"MIT\",\"name\":\"x\"",
                );
            },
        ),
        (
            "license_gate",
            Action::LicenseGate,
            "step: licenses not allowed: g is under GPL-3.0",
            |fake| {
                swap(
                    fake,
                    &format!("capture {}", crate::tests::LICENSE_LINES[1]),
                    "\"Apache-2.0\"",
                    "\"GPL-3.0\":[{\"name\":\"g\"}],\"Apache-2.0\"",
                );
            },
        ),
        (
            "shipped_exceptions_gate",
            Action::LicenseGate,
            "step: pnpm audit's exceptions: `GHSA-fc5q-39xc-vjpf` (react) is ignored by pnpm audit in a package an app ships (pnpm-workspace.yaml:13): an exception covers development tools only",
            |fake| {
                add(
                    fake,
                    crate::PNPM_WORKSPACE,
                    "# GHSA-fc5q-39xc-vjpf (react): r\n",
                );
            },
        ),
    ]
}

/// The rules of the gates over what the builds read beside the code.
fn build_rules() -> Vec<Rule> {
    vec![
        (
            "build_time_gate",
            Action::BuildTimeGate,
            "step: code third-party crates run at build time must be reviewed in build-time-code.txt: not reviewed: m@1.0.0 (proc macro)",
            |fake| {
                swap(
                    fake,
                    &gpu_resolved(),
                    "{\"packages\":[",
                    "{\"packages\":[{\"name\":\"m\",\"version\":\"1.0.0\",\"source\":\"registry+x\",\"targets\":[{\"kind\":[\"proc-macro\"]}]},",
                );
            },
        ),
        (
            "shared_versions_gate",
            Action::BuildTimeGate,
            "step: the crates the root workspace and the GPU workspace resolve must be at one version in both lock files: libm: Cargo.lock resolves 0.2.16, crates/visual-gpu/Cargo.lock 0.2.15: bring them to one version %see%cargo update --manifest-path \"$(git rev-parse --show-toplevel)/crates/visual-gpu/Cargo.toml\" -p libm@0.2.15 --precise 0.2.16)",
            |fake| {
                swap(fake, &gpu_resolved(), "0.2.16", "0.2.15");
                // The WGSL tools resolve no libm here, so that the root's pair alone differs.
                put(fake, &wgsl_resolved(), r#"{"packages":[]}"#);
                add(
                    fake,
                    crate::BUILD_TIME_REVIEWED,
                    "libm@0.2.15 (build script) -- emits cfgs\n",
                );
            },
        ),
        (
            "shared_versions_gate",
            Action::BuildTimeGate,
            "step: the crates the GPU workspace and the WGSL tools workspace resolve must be at one version in both lock files: pollster: crates/visual-gpu/Cargo.lock resolves 0.4.1, tooling/wgsl/Cargo.lock 0.4.0: bring them to one version %see%cargo update --manifest-path \"$(git rev-parse --show-toplevel)/tooling/wgsl/Cargo.toml\" -p pollster@0.4.0 --precise 0.4.1)",
            gpu_and_wgsl_apart,
        ),
        (
            "cargo_config_gate",
            Action::CargoConfigGate,
            "expected:\n[alias]\n# The single entry point for project automation: cargo xtask check runs every check.\nxtask = \"run --package xtask --locked --quiet --\"\n\nfound:\n[alias]\n# The single entry point for project automation: cargo xtask check runs every check.\nxtask = \"run --package xtask --locked --quiet --\"\nx = 1\n\nstep: .cargo/config.toml differs from the configuration xtask expects (no build flag, a locked alias)",
            |fake| add(fake, crate::CARGO_CONFIG_FILE, "x = 1\n"),
        ),
        (
            "nextest_configs_gate",
            Action::CargoConfigGate,
            "step: tooling/nextest.toml: a nextest configuration outside a workspace's own (`.config/nextest.toml` at its root), which no gate reads",
            |fake| put(fake, "tooling/nextest.toml", ""),
        ),
        (
            "shared_gpu_versions_gate",
            Action::CargoConfigGate,
            "step: the WGSL tools build the GPU renderer's naga and wgpu, and the packages beneath them: tooling/wgsl/Cargo.lock resolves naga 30.0.1 (registry), which crates/visual-gpu/Cargo.lock does not: 30.0.2 (registry); bring it to 30.0.2 (see: cargo update --manifest-path \"$(git rev-parse --show-toplevel)/tooling/wgsl/Cargo.toml\" -p naga@30.0.1 --precise 30.0.2)",
            |fake| {
                let lock = crate::tests::WGSL_LOCKED.replacen("30.0.2", "30.0.1", 1);
                put(fake, crate::WGSL_LOCK, &lock);
            },
        ),
        (
            "fuzz_versions_gate",
            Action::CargoConfigGate,
            "step: the WGSL fuzzing workspace builds the WGSL tools' wgsl-test, and the packages beneath it: tooling/wgsl/fuzz/Cargo.lock resolves libm 0.2.15 (registry), which Cargo.lock does not; bring it to 0.2.16 (see: cargo update --manifest-path \"$(git rev-parse --show-toplevel)/tooling/wgsl/fuzz/Cargo.toml\" -p libm@0.2.15 --precise 0.2.16)",
            |fake| {
                let lock = crate::tests::FUZZ_LOCKED.replace("0.2.16", "0.2.15");
                put(fake, crate::FUZZ_LOCK, &lock);
            },
        ),
        (
            "nested_tool_configs_gate",
            Action::CargoConfigGate,
            "step: the tools read their configuration from the root only: tooling/wgsl/clippy.toml would replace the root's configuration below it: move its settings into the root's file, then remove it",
            |fake| put(fake, "tooling/wgsl/clippy.toml", ""),
        ),
        (
            "wgsl_gate",
            Action::WgslGate,
            "step: every WGSL shader valid, the invalid fixtures refused: tooling/wgsl/wgsl-test/tests/fixtures/invalid.wgsl belongs to INVALID_SHADERS but is valid: make it invalid at 5:12 again, or remove it from INVALID_SHADERS",
            |fake| {
                let [_, (invalid, _)] = crate::INVALID_SHADERS;
                drop(fake.files.remove(&format!(
                    "rejects {}",
                    crate::wgsl_command(&[invalid]).line()
                )));
            },
        ),
        (
            "copies_gate",
            Action::WgslCopiesGate,
            "step: every copy the WGSL tools hold identical to the project's file: tooling/wgsl/wgsl-test/tests/data/safe-message-vectors.json differs from spec/safe-message-vectors.json, which it copies: copy spec/safe-message-vectors.json over it",
            |fake| {
                let [(copy, _), _] = crate::COPIES;
                put(fake, copy, "{\"changed\": true}\n");
            },
        ),
        (
            "apart_manifest_gate",
            Action::CargoConfigGate,
            "crates/visual-gpu/Cargo.toml holds other sections than [workspace], [workspace.package], [workspace.lints.rust], [workspace.lints.rustdoc], [workspace.lints.clippy], [profile.dev], [package], [dependencies], [dev-dependencies], [lints], [patch.crates-io], in that order\ncrates/visual-gpu/Cargo.toml: its [patch.crates-io] table is not exactly one line for each vendored copy: wgpu-hal = { path = \"vendor/wgpu-hal\" }\nstep: the GPU workspace shares the root's package fields and lints: 2 problems, listed above",
            |fake| add(fake, crate::GPU_MANIFEST, "[features]\n"),
        ),
    ]
}

/// The rules of the gates holding a part's manifests to its folder's table.
fn description_rules() -> Vec<Rule> {
    vec![(
        "descriptions_gate",
        Action::ReadmeGate,
        "step: descriptions tied to the parts tables: crates/audio-core/Cargo.toml: its description is \"The old part\", its row in crates/README.md says \"The part\"",
        |fake| {
            swap(
                fake,
                "crates/audio-core/Cargo.toml",
                "The part",
                "The old part",
            );
        },
    )]
}

/// The rules of the gates over the packages' manifests.
fn manifest_rules() -> Vec<Rule> {
    vec![
        (
            "package_order_gate",
            Action::PackageCheckGate,
            "step: tooling/oracle/package.json: depends on @poyetik/web-page, whose checks do not run before its own (`PACKAGES` in xtask's workspace.rs)",
            |fake| {
                swap(
                    fake,
                    "tooling/oracle/package.json",
                    "\"@poyetik/config\"",
                    "\"@poyetik/web-page\"",
                );
            },
        ),
        (
            "test_exports_gate",
            Action::PackageCheckGate,
            "step: package exports into test code, which neither coverage nor mutation testing measures (the scope gate skips it): move each under the package's measured sources (src/testing/, ts/testing/): bindings/audio-wasm/package.json: ./b exports ./test/b.ts",
            |fake| {
                swap(
                    fake,
                    "bindings/audio-wasm/package.json",
                    "./dist/a.js\"",
                    "./dist/a.js\", \"./b\": \"./test/b.ts\"",
                );
            },
        ),
        (
            "testing_helpers_gate",
            Action::PackageCheckGate,
            "step: a package exports each testing helper under ./testing/<name>, <name> its path below a testing/ of src/ or ts/ without its extension, as its source, never built into dist/, and exports nothing else there nor any pattern that can reach one, nor a module of another testing/: bindings/audio-wasm/package.json: ./b exports the testing helper ./ts/testing/b.ts, which only ./testing/b may export: export it there instead",
            |fake| {
                swap(
                    fake,
                    "bindings/audio-wasm/package.json",
                    "./dist/a.js\"",
                    "./dist/a.js\", \"./b\": \"./ts/testing/b.ts\"",
                );
            },
        ),
    ]
}

/// The rules of the gates over the packages and the history.
fn package_rules() -> Vec<Rule> {
    vec![
        (
            "module_table_gate",
            Action::ReadmeGate,
            "step: modules not described: tooling/config/README.md does not name src/b.ts (`src/b.ts`, or its directory)",
            |fake| put(fake, "tooling/config/src/b.ts", ""),
        ),
        (
            "stryker_config_gate",
            Action::StrykerConfigGate,
            "step: tooling/config/stryker.config.json hides mutants: `!src/**/*.ts` in mutate excludes files from mutation",
            |fake| {
                swap(
                    fake,
                    "tooling/config/stryker.config.json",
                    "\"src/",
                    "\"!src/",
                );
            },
        ),
        (
            "bypass_gate",
            Action::BypassGate,
            "step: bypasses of coverage or mutation testing must be reviewed in proof-bypasses.txt: not reviewed: mutants.toml: a cargo-mutants configuration",
            |fake| put(fake, "mutants.toml", ""),
        ),
        (
            "scope_gate",
            Action::TypeScriptScopeGate(PACKAGES[0]),
            "step: TypeScript sources outside coverage or mutation testing must be reviewed in proof-bypasses.txt: tooling/config/src/b.ts is mutated but not measured: the coverage `include` misses it",
            |fake| put(fake, "tooling/config/src/b.ts", ""),
        ),
        (
            "ts_coverage_gate",
            Action::TypeScriptReportsGate(PACKAGES[0]),
            "step: tooling/config: coverage is not 100%: lines 3/4",
            |fake| {
                swap(
                    fake,
                    "tooling/config/coverage/coverage-summary.json",
                    "\"covered\":4",
                    "\"covered\":3",
                );
            },
        ),
        (
            "history_gate",
            Action::HistoryGate,
            "step: the history breaks the commit rules: commit aaaaaaa: invalid commit message: missing \"<type>: \" prefix",
            |fake| {
                swap(
                    fake,
                    &format!("capture {}", crate::tests::HISTORY_LINES[0]),
                    "docs: start",
                    "start",
                );
            },
        ),
        (
            "conflict_marker_gate",
            Action::ConflictMarkerGate,
            "step: a.rs:1: a conflict marker git left, unresolved",
            |fake| put(fake, "a.rs", "<<<<<<< HEAD\n"),
        ),
        (
            "doc_tests",
            Action::DocTests,
            "step: the doc tests of crates/xtask/tests/fixtures/doc-codes passed: rustdoc did not check the error code of a compile_fail doc test",
            |fake| {
                let fixture = crate::doc_codes_fixture_command().line();
                fake.files.retain(|path, _| !path.ends_with(&fixture));
            },
        ),
    ]
}

/// The rule of the delegating constructor gate: a `new` building its value.
fn constructor_rules() -> Vec<Rule> {
    vec![(
        "delegating_new_gate",
        Action::DelegatingNewGate,
        "step: crates/a/src/a.rs:2: a `new` that is not one call to a function of another name with its own parameters: cargo-mutants never mutates a method named `new`, so move its body into a function it mutates",
        |fake| {
            put(
                fake,
                "crates/a/src/a.rs",
                "impl A {\n    fn new(a: u8) -> Self {\n        Self(a)\n    }\n}\n",
            );
        },
    )]
}

/// The rules of the split boxes gate, whose dispatch impls and state macro the passing tree
/// holds: a box type implementing a box trait on itself, an impl whose trait is a macro's
/// fragment, a state's record written by hand, an atomic type, which a configuration shared
/// across threads would change, and the dispatch impls removed, each of their rows then stale.
fn split_boxes_rules() -> Vec<Rule> {
    vec![
        (
            "split_boxes_gate",
            Action::SplitBoxesGate,
            "step: crates/audio-boxes/src/osc.rs:2: `StateFields` implemented by hand: write the state with `audio_core::box_state!`, its one field list, so that no field is missing from its bytes (spec/engine-design.md, decision 14)",
            |fake| {
                put(
                    fake,
                    "crates/audio-boxes/src/osc.rs",
                    "\nimpl audio_core::state::StateFields for Phase {}\n",
                );
            },
        ),
        (
            "split_boxes_gate",
            Action::SplitBoxesGate,
            "step: crates/audio-boxes/src/osc.rs:2: `Object` implemented on `Osc`, no reviewed dispatch type: write a box type as its parts (`audio_core::Split`), so that only its state changes after it is built (spec/engine-design.md, decision 14), or review a dispatch impl in `split_boxes::DISPATCH`",
            |fake| {
                put(
                    fake,
                    "crates/audio-boxes/src/osc.rs",
                    "\nimpl<S, const N: usize> Object<S, N> for Osc {}\n",
                );
            },
        ),
        (
            "split_boxes_gate",
            Action::SplitBoxesGate,
            "step: crates/audio-boxes/src/osc.rs:2: an impl of the macro fragment `$t`, a trait the gate cannot read: name the trait in the macro, so that a box trait implemented on a box type is seen (spec/engine-design.md, decision 14)",
            |fake| {
                put(
                    fake,
                    "crates/audio-boxes/src/osc.rs",
                    "macro_rules! boxes { ($t:path) => {\nimpl $t<f32, 4> for Osc {}\n} }\n",
                );
            },
        ),
        (
            "split_boxes_gate",
            Action::SplitBoxesGate,
            "step: crates/audio-boxes/src/osc.rs:2: `AtomicU64`, a value changed through a shared reference, which the `Sync` bound of a box's configuration admits: keep every value a box changes in its state (`audio_core::Split::State`, spec/engine-design.md, decision 14)",
            |fake| {
                put(
                    fake,
                    "crates/audio-boxes/src/osc.rs",
                    "\nuse core::sync::atomic::AtomicU64;\n",
                );
            },
        ),
        (
            "split_boxes_gate",
            Action::SplitBoxesGate,
            concat!(
                "crates/audio-core/src/object.rs: no impl of `Object` on `Box`: its reviewed dispatch row is stale, or the source was not read\n",
                "crates/audio-core/src/object.rs: no impl of `Driven` on `T`: its reviewed dispatch row is stale, or the source was not read\n",
                "crates/audio-core/src/object.rs: no impl of `Object` on `Typed`: its reviewed dispatch row is stale, or the source was not read\n",
                "crates/audio-core/src/split.rs: no impl of `Object` on `Parts`: its reviewed dispatch row is stale, or the source was not read\n",
                "crates/audio-core/src/split.rs: no impl of `Driven` on `Parts`: its reviewed dispatch row is stale, or the source was not read\n",
                "crates/audio-boxes/src/lib.rs: no impl of `Object` on `BuiltIn`: its reviewed dispatch row is stale, or the source was not read\n",
                "crates/audio-core/src/state.rs: no impl of `StateFields` on a macro's state (`audio_core::box_state!`): the macro's impl was not read\n",
                "crates/audio-core/src/state.rs: no impl of `StateSeal` on a macro's state (`audio_core::box_state!`): the macro's impl was not read\n",
                "step: 8 problems, listed above"
            ),
            |fake| {
                for (path, _) in crate::tests::DISPATCH_SOURCES {
                    drop(fake.files.remove(path));
                }
            },
        ),
    ]
}

/// The rules of the gates the zero tests gate rests on: the names of its register's reasons,
/// the crate kinds of the modules' crates.
fn zero_tests_footing_rules() -> Vec<Rule> {
    vec![
        (
            // Finding A3 of the fifth catch-up review of xtask and CI.
            "module_crate_types_gate",
            Action::MembershipGate,
            "step: bindings/audio-wasm/Cargo.toml:7: `crate-type = [\"cdylib\"]` names a crate type in another form: declare `crate-type = [\"cdylib\", \"rlib\"]` under `[lib]`, the one form read, since the zero tests gate reads the IR of each crate of a module, which cargo builds without LTO for a crate of both kinds",
            |fake| {
                swap(
                    fake,
                    "bindings/audio-wasm/Cargo.toml",
                    "crate-type = [\"cdylib\", \"rlib\"]",
                    "crate-type = [\"cdylib\"]",
                );
            },
        ),
        (
            // Finding A8 of the fifth catch-up review of xtask and CI: the reasons of the
            // zero tests register were read by no names gate.
            "register_names_gate",
            Action::RegisterNamesGate,
            "step: float-zero-tests.txt:2: the reason names `gone_law`, which no tracked code holds (an identifier in Rust, any word in a script): name what the code holds now",
            |fake| {
                put(fake, "crates/a/src/law.rs", "fn held_law() {}\n");
                add(
                    fake,
                    crate::float_zero::ZERO_TESTS_REGISTER,
                    "<a::B<c::D>>::e::<128> | oeq | zero | 1 -- `held_law` and `gone_law`\n",
                );
            },
        ),
    ]
}

/// The rules of the gates over typed lists, registers, git, kinds of files and wordings.
fn register_and_list_rules() -> Vec<Rule> {
    vec![
        (
            "list_counts_gate",
            Action::ListCountsGate,
            "step: the counts of the typed lists: README.md:1: says 3, how many entries `KINDS` holds: name the list, never its count, which its next entry makes wrong",
            |fake| {
                put(
                    fake,
                    "crates/a/src/list.rs",
                    "const KINDS: [&str; 3] = [\"aaa\", \"bbb\", \"ccc\"];\n",
                );
                put(fake, "README.md", "The three `KINDS`.\n");
            },
        ),
        (
            "list_counts_gate",
            Action::ListCountsGate,
            "step: the counts of the typed lists: README.md:1: quotes 3 entries of `KINDS`: name the list, never a copy of its entries, which its next entry makes wrong",
            |fake| {
                put(
                    fake,
                    "crates/a/src/list.rs",
                    "const KINDS: [&str; 3] = [\"aaa\", \"bbb\", \"ccc\"];\n",
                );
                put(fake, "README.md", "Either `aaa`, `bbb` or `ccc`.\n");
            },
        ),
        (
            "register_names_gate",
            Action::RegisterNamesGate,
            "step: proof-bypasses.txt:%bypasses_next%: the reason cites gone/b.ts, which no tracked file is (from the root or a directory above a.ts): cite the file as it is now",
            |fake| {
                add(fake, crate::BYPASSES_REVIEWED, "a.ts: x -- see gone/b.ts\n");
            },
        ),
        (
            "register_names_gate",
            Action::RegisterNamesGate,
            "step: mutants-equivalent.txt:2: the reason names `gone_word`, which no tracked code holds (an identifier in Rust, any word in a script): name what the code holds now",
            |fake| {
                put(fake, "crates/a/src/word.rs", "fn held_word() {}\n");
                add(
                    fake,
                    crate::EQUIVALENT_REVIEWED,
                    "a.ts: x -- `held_word` and `gone_word`\n",
                );
            },
        ),
        (
            "hermetic_git_gate",
            Action::HermeticGitGate,
            "step: crates/a/src/git.rs:1: `HERMETIC_GIT` is not xtask's (crates/xtask/src/runner.rs): declare the same entries, in the same order, as literals",
            |fake| {
                put(
                    fake,
                    "crates/a/src/git.rs",
                    "const HERMETIC_GIT: [(&str, &str); 3] = [(\"GIT_CONFIG_NOSYSTEM\", \"1\"), (\"GIT_CONFIG_GLOBAL\", \"/dev/null\"), (\"XDG_CONFIG_HOME\", \"/dev/null\")];\n",
                );
            },
        ),
        (
            "source_kinds_gate",
            Action::SourceKindsGate,
            "step: Makefile: a tracked text file of no known kind: add its pattern to SOURCE_KINDS, with what of it is prose and whether it is code, or why no gate of code reads it (crates/xtask/src/workspace.rs)",
            |fake| {
                put(fake, "Makefile", "all:\n");
            },
        ),
        (
            "retired_patterns_gate",
            Action::RetiredPatternsGate,
            "step: a.md:1: holds `WEAK wording`, which a fix retired: r",
            |fake| {
                put(fake, "a.md", "The WEAK\nwording.\n");
                put(
                    fake,
                    crate::RETIRED_PATTERNS,
                    "retire `WEAK wording` -- r\n",
                );
            },
        ),
        (
            "vocabulary_gate",
            Action::VocabularyGate,
            "step: words the glossary replaces (reviewed in vocabulary.txt): a.md:1: \"%banned%\": say \"box\" (the glossary)",
            |fake| {
                put(fake, "a.md", concat!("A no", "de.\n"));
            },
        ),
    ]
}

/// The rules of the runnable hints gate.
fn hint_rules() -> Vec<Rule> {
    vec![
        (
            "runnable_hints_gate",
            Action::RunnableHintsGate,
            "step: a.rs:1: the hint `%see%x help)` names no command a user can run: write the exact command, starting with one of cargo xtask, cargo run, cargo update, pnpm, git, %banned%",
            |fake| {
                put(
                    fake,
                    "a.rs",
                    &format!("\"{}x help)\"\n", crate::HINT_OPENING),
                );
            },
        ),
        (
            "runnable_hints_gate",
            Action::RunnableHintsGate,
            "step: a.rs:1: a hint opened `( %word%: `: write it `%see%<command>)`, the one form the hints gate reads here",
            |fake| {
                put(fake, "a.rs", concat!("\"( see", ": cargo xtask help)\"\n"));
            },
        ),
        (
            "runnable_hints_gate",
            Action::RunnableHintsGate,
            "step: a.rs:1: the hint `%see%git log <b>)` holds the placeholder `<b>`: name the exact value, one hint per value",
            |fake| {
                put(
                    fake,
                    "a.rs",
                    &format!("\"{}git log <b>)\"\n", crate::HINT_OPENING),
                );
            },
        ),
        (
            "runnable_hints_gate",
            Action::RunnableHintsGate,
            "step: a.rs:1: the hint `%see%git checkout b)` is no git command a hint may name: write one of git checkout HEAD --, git restore --worktree --, git add --, git add --force --, git add --renormalize --, git rm --force --, then its paths, or one of git -C \"$(git rev-parse --show-toplevel)\" update-index, git -C \"$(git rev-parse --show-toplevel)\" check-attr, git diff, git log, git rev-parse, git show",
            |fake| {
                put(
                    fake,
                    "a.rs",
                    &format!("\"{}git checkout b)\"\n", crate::HINT_OPENING),
                );
            },
        ),
        (
            "runnable_hints_gate",
            Action::RunnableHintsGate,
            "step: a.rs:1: a message names the command `cargo xtask help` in code quotes: write it as a hint, `%see%cargo xtask help)`, which the hints gate reads",
            |fake| {
                put(fake, "a.rs", "\"run `cargo xtask help`\"\n");
            },
        ),
        (
            "runnable_hints_gate",
            Action::RunnableHintsGate,
            "step: a/README.md:1: the command `x help` of a README's hint is no command a user can run: write it as it is run, starting with one of cargo xtask, cargo run, cargo update, pnpm, git, %banned%",
            |fake| {
                put(
                    fake,
                    "a/README.md",
                    &format!("A {}`x help`)\n", crate::README_HINT_OPENING),
                );
            },
        ),
    ]
}

/// The rules of the citation gate, the changelog's gates and the preflight.
fn changelog_and_machine_rules() -> Vec<Rule> {
    vec![
        (
            "citation_gate",
            Action::CitationGate,
            "step: a.md:1: cites \u{23}999 step 1, but the board has no card \u{23}999",
            |fake| {
                put(fake, "a.md", "See \u{23}999\nstep 1.\n");
            },
        ),
        (
            "tied_versions_gate",
            Action::VersionGate,
            "step: the pins and their sources: pnpm-workspace.yaml must pin @types/node once, in its catalog, to the types of NODE_FLOOR: \"@types/node\": \"~22.18.0\"",
            |fake| swap(fake, crate::PNPM_WORKSPACE, "~22.18.0", "~24.3.0"),
        ),
        (
            "changed_names_gate",
            Action::VersionGate,
            "step: the changed and fixed entries of the changelog: CHANGELOG.md:13: a changed or fixed entry cites no name that fed4560000000000000000000000000000000000 (merge base with origin/dev) holds (newer): name what it changes as the last version has it %see%git diff --stat fed4560000000000000000000000000000000000), or say it in the entry under `### Added` of what the release adds",
            |fake| {
                let log = fake
                    .files
                    .get(crate::CHANGELOG)
                    .cloned()
                    .unwrap_or_default();
                put(
                    fake,
                    crate::CHANGELOG,
                    &log.replacen("- x\n", "- x\n\n### Fixed\n\n- `newer` alone.\n", 1),
                );
                put(
                    fake,
                    "capture git grep --color=never --no-line-number --no-column --only-matching -h \
                 --text --word-regexp --extended-regexp -e (Changelog|newer) \
                 fed4560000000000000000000000000000000000 -- :(exclude,literal)crates/visual-gpu/vendor/wgpu-hal/ :(exclude,literal)tooling/wgsl/vendor/wgpu-hal/",
                    "Changelog\n",
                );
            },
        ),
        (
            "preflight_gate",
            Action::Preflight(crate::Preflight::every(), crate::MutationRun::Absent),
            "step: the checks cannot run here: npm_config_registry is set, which changes how npm runs the TypeScript checks and the processes their tests start (a setting of every npm and pnpm command, read in any case): unset it",
            |fake| {
                fake.environment.variables = vec!["npm_config_registry".to_owned()];
            },
        ),
        (
            "preflight_gate",
            Action::Preflight(crate::Preflight::every(), crate::MutationRun::Absent),
            "step: the checks cannot run here: /home/a/.npmrc may configure every npm or pnpm command here (each file npm or pnpm could read is refused): move it away (the configuration of the repository is pnpm-workspace.yaml)",
            |fake| {
                fake.environment.node_configs = vec!["/home/a/.npmrc".to_owned()];
            },
        ),
    ]
}

/// The rules of the light check's own actions: its coverage gate of a package, which reads
/// no mutation report, and its proof that rustdoc checks the codes.
fn light_rules() -> Vec<Rule> {
    vec![
        (
            "ts_coverage_gate",
            Action::TypeScriptCoverageGate(PACKAGES[0]),
            "step: tooling/config: coverage is not 100%: lines 3/4",
            |fake| {
                swap(
                    fake,
                    "tooling/config/coverage/coverage-summary.json",
                    "\"covered\":4",
                    "\"covered\":3",
                );
            },
        ),
        (
            "scope_gate",
            Action::TypeScriptCoverageGate(PACKAGES[0]),
            "step: TypeScript sources outside coverage or mutation testing must be reviewed in proof-bypasses.txt: tooling/config/src/b.ts is mutated but not measured: the coverage `include` misses it",
            |fake| put(fake, "tooling/config/src/b.ts", ""),
        ),
        (
            "doc_tests",
            Action::DocCodesChecked,
            "step: the doc tests of crates/xtask/tests/fixtures/doc-codes passed: rustdoc did not check the error code of a compile_fail doc test",
            |fake| {
                let fixture = crate::doc_codes_fixture_command().line();
                fake.files.retain(|path, _| !path.ends_with(&fixture));
            },
        ),
    ]
}

/// The rule of the gate holding the rest's figures to the rest's record.
fn rest_figures_rules() -> Vec<Rule> {
    vec![(
        "rest_figures_gate",
        Action::ReadmeGate,
        "step: the rest's figures: spec/limitations.md does not state \"(2.88 s after that 0.1 dB over at 48 kHz, 2.90 s at 8 kHz)\", as the record gives it",
        |fake| {
            put(
                fake,
                "spec/limitations.md",
                &crate::tests::FAKE_LIMITATIONS.replacen("2.90 s at 8 kHz)", "2.89 s at 8 kHz)", 1),
            );
        },
    )]
}

/// Every rule of the gates of the check.
fn rules() -> Vec<Rule> {
    [
        rust_rules(),
        light_rules(),
        dependency_rules(),
        license_rules(),
        build_rules(),
        package_rules(),
        manifest_rules(),
        description_rules(),
        test_code_rules(),
        math_layer_rules(),
        equality_rules(),
        register_and_list_rules(),
        rest_figures_rules(),
        zero_tests_footing_rules(),
        constructor_rules(),
        split_boxes_rules(),
        hint_rules(),
        changelog_and_machine_rules(),
        history_rules(),
    ]
    .concat()
}

/// The rules of the gates of equality over raw floats and of names two crates export.
fn equality_rules() -> Vec<Rule> {
    vec![
        (
            "float_equality_gate",
            Action::TestCodeGate,
            "step: no type derives an equality over raw floats unless reviewed: crates/audio-core/src/f.rs:2: A derives PartialEq over raw floats, an IEEE equality (-0 equal to +0, a NaN unequal to itself) the float_cmp lint cannot see: compare its floats by their bits, or review it in float-equality-reviewed.txt with why",
            |fake| {
                put(
                    fake,
                    "crates/audio-core/src/f.rs",
                    "#[derive(PartialEq)]\nstruct A { x: f64 }\n",
                );
            },
        ),
        (
            "exported_names_gate",
            Action::TestCodeGate,
            "step: no two crates of the audio library export one name: `Twin` is exported by audio-core and audio-hash: one name, two meanings in a user's code; rename one, or review it in SHARED_NAMES_REVIEWED with why",
            |fake| {
                add(fake, "crates/audio-core/src/lib.rs", "pub struct Twin;\n");
                add(fake, "crates/audio-hash/src/lib.rs", "pub struct Twin;\n");
            },
        ),
    ]
}

/// The rules of the math layer step's gates.
fn math_layer_rules() -> Vec<Rule> {
    vec![
        (
            "named_sources_gate",
            Action::MathLayerGate,
            "step: crates/audio-core/src/math.rs: the math layer gate names it but does not read it: moved or removed, its rule would hold for nothing; name the file where it is",
            |fake| drop(fake.files.remove(crate::MATH_LAYER_FILE)),
        ),
        (
            "math_layer_gate",
            Action::MathLayerGate,
            "step: box arithmetic only through the math layer (audio-core, audio-testkit only may depend on libm; box code names no raw float, libm, host or delivery, and computes no float; no iterator reduction outside the math layer; code comes in by `mod` alone): x depends on libm: only the crates of CrateRole::Libm (audio-core, audio-testkit) may depend on it",
            |fake| swap(fake, &metadata(), "serde_json", "libm"),
        ),
        (
            "box_dependencies_gate",
            Action::MathLayerGate,
            "step: each box crate depends on its library's core alone: audio-boxes: a normal dependency on audio-testkit: a box crate depends on audio-core alone, through which all its arithmetic goes (BOX_CRATES)",
            |fake| {
                swap(
                    fake,
                    &metadata(),
                    r#"{"name":"audio-testkit","kind":"dev""#,
                    r#"{"name":"audio-testkit","kind":null"#,
                );
            },
        ),
        (
            "indirect_math_gate",
            Action::MathLayerGate,
            "step: no crate reaches libm but through the crates of CrateRole::Libm: audio-boxes reaches libm through audio-boxes -> num-traits -> libm: only the crates of CrateRole::Libm (audio-core, audio-testkit) may reach it",
            |fake| {
                swap(
                    fake,
                    &captured(&crate::resolved_metadata_command(
                        crate::CargoWorkspace::Root,
                    )),
                    r#"{"id":"b","deps":[{"pkg":"c""#,
                    r#"{"id":"b","deps":[{"pkg":"n""#,
                );
            },
        ),
    ]
}

/// The rules of the gates over what the history and the tree cite (#24 step 147).
fn history_rules() -> Vec<Rule> {
    vec![
        (
            "released_history_gate",
            Action::HistoryGate,
            "step: the history edits a released section of the changelog: commit 1b2b3b4: it edits the released section [0.1.0] its parent holds: a released section is never edited, an entry goes under [Unreleased] (a rebase may have moved one there)",
            |fake| {
                put(
                    fake,
                    &format!("capture {}", crate::tests::RELEASED_LISTED.0),
                    "1b2b3b4b5b\n",
                );
                for (revision, entry) in [("1b2b3b4b5b^", "- A."), ("1b2b3b4b5b", "- A.\n- B.")] {
                    put(
                        fake,
                        &format!("capture {}", crate::changelog_at_command(revision).line()),
                        &format!(
                            "# Changelog\n\n## [Unreleased]\n\n## [0.1.0] - 2026-11-01\n\n### Added\n\n{entry}\n"
                        ),
                    );
                }
            },
        ),
        (
            "breaking_marks_gate",
            Action::HistoryGate,
            "step: the history breaks the breaking rule: commit 1b2b3b4: its header carries `!`, but it adds or rewrites no breaking entry of CHANGELOG.md's [Unreleased] and has no `BREAKING CHANGE:` footer that says what breaks: add the entry that says it (`- **Breaking:** …`), or drop the `!`",
            |fake| {
                put(
                    fake,
                    &format!("capture {}", crate::tests::CITATIONS_LISTED.0),
                    "\u{1e}1b2b3b4b5b\u{1f}feat!: break\n",
                );
                for revision in ["1b2b3b4b5b^", "1b2b3b4b5b"] {
                    put(
                        fake,
                        &format!("capture {}", crate::changelog_at_command(revision).line()),
                        "# Changelog\n\n## [Unreleased]\n\n### Added\n\n- **Breaking:** `a`.\n",
                    );
                }
            },
        ),
        (
            "citations_gate",
            Action::HistoryGate,
            "step: the history breaks the citation rules: commit 1b2b3b4: it cites `D15` bare, which reads as a finding of a review it does not name: write a decision as `decision D15`",
            |fake| {
                put(
                    fake,
                    &format!("capture {}", crate::tests::CITATIONS_LISTED.0),
                    "\u{1e}1b2b3b4b5b\u{1f}docs: follow D15\n",
                );
            },
        ),
        (
            "commit_hashes_gate",
            Action::HistoryGate,
            "step: a tracked file names a commit by its hash: a.md:1: `1b2b3b4` names a commit by its hash, which a rebase rewrites: name it by its date and its content",
            |fake| {
                swap(
                    fake,
                    &format!("capture {}", crate::tests::HISTORY_LINES[0]),
                    "bbbbbbbbbb",
                    "1b2b3b4b5b",
                );
                put(fake, "a.md", "Since 1b2b3b4.\n");
            },
        ),
    ]
}

#[test]
fn each_gate_refuses_through_the_step_that_runs_it() {
    // Follow-up of the gates of the fifth deep review of visual block 2 (#34): each had its own
    // fixtures, and `safe_vectors_gate` could be emptied with no test failing. One edit of the
    // fake repository per rule, and the exact words of the step: where a gate reads two like
    // inputs, the edit is of the one a wrong call would not read.
    for (gate, action, said, edit) in rules() {
        let step = [Step {
            name: "step".to_owned(),
            action,
        }];
        let mut fake = passing();
        assert_eq!(
            run_steps(&step, &mut fake, &mut Vec::new()),
            Ok(()),
            "{gate}: the fake repository as it is"
        );
        edit(&mut fake);
        let refused = run_steps(&step, &mut fake, &mut Vec::new()).map_err(|failure| {
            let mut lines = failure.details;
            lines.push(failure.summary);
            lines.join("\n")
        });
        let said = said
            .replace("%see%", crate::HINT_OPENING)
            .replace("%word%", "see")
            .replace("%banned%", concat!("no", "de"))
            .replace(
                "%bypasses_next%",
                &passing()
                    .files
                    .get(crate::BYPASSES_REVIEWED)
                    .map_or(1, |reviewed| reviewed.lines().count() + 1)
                    .to_string(),
            );
        assert_eq!(refused, Err(said), "{gate}");
    }
}

/// The gates of a step on a package's coverage and mutation reports, whole or over its halves.
const REPORTS_GATES: [&str; 2] = ["ts_coverage_gate", "ts_mutation_gate"];

/// The gates of the step over the names the registers of reviews cite: the unviable mutants'
/// and the reviews', the spec's table of files only a tool writes, and its readers' tests.
const REGISTER_NAMES_GATES: [&str; 6] = [
    "unviable_names_gate",
    "unviable_reasons_gate",
    "review_names_gate",
    "review_reasons_gate",
    "spec_names_gate",
    "reader_tests_gate",
];

/// The gates of the math layer step, which reads the box and engine sources and the crates'
/// metadata once for the four.
const MATH_LAYER_GATES: [&str; 4] = [
    "named_sources_gate",
    "math_layer_gate",
    "box_dependencies_gate",
    "indirect_math_gate",
];

/// The gates of the step over the packages' manifests and sources.
const PACKAGE_GATES: [&str; 6] = [
    "package_check_gate",
    "package_order_gate",
    "test_exports_gate",
    "testing_helpers_gate",
    "shared_constants_gate",
    "linked_conformance_gate",
];

/// The gates of the test code step, which reads every Rust source once for all of them.
const TEST_CODE_GATES: [&str; 5] = [
    "test_code_gate",
    "exact_errors_gate",
    "host_mode_crates_gate",
    "float_equality_gate",
    "exported_names_gate",
];

/// The gates of the version step: a list of its own, so that [`gates_of`] keeps within
/// Clippy's length of a function.
const VERSION_GATES: &[&str] = &[
    "release_gate",
    "tied_versions_gate",
    "unreleased_shape_gate",
    "duplicate_entries_gate",
    "breaking_spellings_gate",
    "released_sections_gate",
    "breaking_names_gate",
    "removed_names_gate",
    "changed_names_gate",
];

/// The gates of the history step, which reads the history once for all of them; a list of
/// its own, so that [`gates_of`] keeps within Clippy's length of a function.
const HISTORY_GATES: &[&str] = &[
    "pins_gate",
    "history_gate",
    "breaking_bang_gate",
    "commit_hashes_gate",
    "citations_gate",
    "breaking_marks_gate",
    "released_history_gate",
];

/// The gates a step doing `action` runs: every action is classed here, with no wildcard, so
/// that a new one does not compile before it is, and
/// [`holds_every_gate_of_the_check_to_a_refusal`] then asks for the refusal of each.
///
/// A gate is a function named `<name>_gate`, a convention (a gate named otherwise is review
/// only), or one of the two functions that judge a step of no such gate.
const fn gates_of(action: &Action) -> &'static [&'static str] {
    match action {
        Action::WgslGate => &["wgsl_gate"],
        Action::WgslCopiesGate => &["copies_gate"],
        Action::TestCodeGate => &TEST_CODE_GATES,
        Action::TestDataGate => &["test_data_gate", "safe_vectors_gate", "decimals_gate"],
        Action::UntestedTargetsGate => &[
            "untested_targets_gate",
            "compile_fail_codes_gate",
            "fuzz_targets_gate",
        ],
        Action::UnviableNamesGate => &REGISTER_NAMES_GATES,
        Action::PinGate => &["pin_gate", "features_gate"],
        Action::VendoredGate => &["vendored_gate"],
        Action::LibraryGate => &["library_gate", "shared_tests_gate", "wgsl_standalone_gate"],
        Action::PartLicenseGate => &["part_license_gate"],
        Action::CitationGate => &["citation_gate"],
        Action::ListCountsGate => &["list_counts_gate"],
        Action::ConflictMarkerGate => &["conflict_marker_gate"],
        Action::SourceKindsGate => &["source_kinds_gate"],
        Action::RetiredPatternsGate => &["retired_patterns_gate"],
        Action::RunnableHintsGate => &["runnable_hints_gate"],
        Action::HermeticGitGate => &["hermetic_git_gate"],
        Action::DelegatingNewGate => &["delegating_new_gate"],
        Action::SplitBoxesGate => &["split_boxes_gate"],
        Action::RegisterNamesGate => &["register_names_gate"],
        Action::LoadedFilesGate => &["loaded_files_gate", "validated_shaders_gate"],
        Action::BypassGate => &["bypass_gate"],
        Action::CargoConfigGate => &[
            "cargo_config_gate",
            "apart_manifest_gate",
            "shared_gpu_versions_gate",
            "fuzz_versions_gate",
            "nested_tool_configs_gate",
            "nextest_configs_gate",
        ],
        Action::DependencyGate => &["dependency_gate"],
        Action::EquivalentGate => &["equivalent_gate"],
        Action::FloatMethodGate => &["float_gate"],
        Action::HistoryGate => HISTORY_GATES,
        Action::LicenseGate => &["license_gate", "shipped_exceptions_gate"],
        Action::MathLayerGate => &MATH_LAYER_GATES,
        Action::MembershipGate => &["membership_gate", "module_crate_types_gate"],
        Action::PartsGate => &["parts_gate"],
        Action::CorpusSourcesGate => &["corpus_sources_gate"],
        Action::ReadmeGate => &[
            "readme_gate",
            "descriptions_gate",
            "spec_index_gate",
            "module_table_gate",
            "rest_figures_gate",
        ],
        Action::StrykerConfigGate => &["stryker_config_gate", "stryker_scripts_gate"],
        Action::PackageCheckGate => &PACKAGE_GATES,
        Action::SupplyChainGate => &["supply_chain_gate", "release_age_exclusions_gate"],
        Action::CpuReferenceGate => &["cpu_reference_gate"],
        Action::BuildTimeGate => &["build_time_gate", "shared_versions_gate"],
        Action::TypeScriptMutationGate { .. } => &["ts_mutation_gate"],
        Action::TypeScriptReportsGate(_) | Action::SplitReportsGate(..) => &REPORTS_GATES,
        Action::TypeScriptScopeGate(_) | Action::SplitScopeGate(..) => &["scope_gate"],
        Action::TypeScriptCoverageGate(_) => &["ts_coverage_gate", "scope_gate"],
        Action::UnsafeGate => &["unsafe_gate"],
        Action::LibraryLintsGate => &["library_lints_gate", "no_std_portability_gate"],
        Action::UnviableGate(_)
        | Action::ShardsUnviableGate(..)
        | Action::UnviableOfChangedLines => &["unviable_gate"],
        Action::UnviableReviewsCurrent => &["unviable_reviews_gate"],
        Action::VersionGate => VERSION_GATES,
        Action::VocabularyGate => &["vocabulary_gate"],
        Action::WorkflowGate => &["workflow_gate"],
        Action::Coverage(_) => &["coverage_gate"],
        Action::CoverageLocality => &["coverage_locality"],
        Action::CorpusMutants(_) => &["corpus_gate", "corpus_sources_gate"],
        Action::FusedBuild => &["fused_gate"],
        Action::OptimizedBuild => &["optimized_gate"],
        Action::ZeroTests => &["zero_tests_gate"],
        Action::DocTests | Action::DocCodesChecked => &["doc_tests"],
        Action::TreeUnchanged => &["tree_gate"],
        Action::MutantLeftGate => &["mutant_left_gate"],
        Action::Preflight(..) => &["preflight_gate"],
        Action::Run(_)
        | Action::ToolGate(_)
        | Action::RustMutants(_)
        | Action::ApartMutants(..)
        | Action::RustMutantsOfChanges { .. }
        | Action::RustMutantsOfChangedLines { .. }
        | Action::Bless(_)
        | Action::Conformance
        | Action::WgslFuzz(_)
        | Action::MutationProofRecorded(_)
        | Action::FreshDirs(_)
        | Action::TreeRecorded => &[],
    }
}

/// The tests that see a gate of the check no rule of [`rules`] holds refuse through the step
/// that runs it, each with the gates it holds.
///
/// The law checks only that a test of each name exists; that it refuses through its step is
/// review only (finding MG-3 of the seventh deep review of visual block 2, #34). But the
/// parts gate's, which shows its function alone: its step reads constants, which no
/// test edits, so that the arm of `run_action` running it is review only.
const HELD_ELSEWHERE: [(&str, &[&str]); 33] = [
    (
        "refuses_a_vendored_crate_through_its_step",
        &["vendored_gate"],
    ),
    (
        "names_a_failed_step_once_as_the_user_reads_it",
        &["test_code_gate"],
    ),
    (
        "reads_the_reviews_and_the_specifications",
        &[
            "unviable_reasons_gate",
            "review_names_gate",
            "review_reasons_gate",
            "spec_names_gate",
        ],
    ),
    (
        "reads_a_disable_comment_in_every_kind_stryker_mutates",
        &["equivalent_gate"],
    ),
    (
        "checks_the_pins_in_the_history_of_the_integration_branch",
        &["pins_gate"],
    ),
    (
        "runs_the_breaking_rule_with_the_history",
        &["breaking_bang_gate"],
    ),
    (
        "reports_readme_problems_whatever_the_membership",
        &["membership_gate", "readme_gate"],
    ),
    (
        "checks_the_parts_of_the_full_check_as_a_step",
        &["parts_gate"],
    ),
    (
        "holds_the_tracked_specifications_to_their_index",
        &["spec_index_gate"],
    ),
    (
        "the_stryker_step_reads_every_manifest",
        &["stryker_scripts_gate"],
    ),
    (
        "reads_the_manifest_of_every_package_for_the_package_check_gate",
        &["package_check_gate"],
    ),
    (
        "reads_every_package_s_sources_for_the_shared_constants_gate",
        &["shared_constants_gate"],
    ),
    (
        "reads_the_crate_and_tests_of_each_package_for_the_linked_conformance_gate",
        &["linked_conformance_gate"],
    ),
    (
        "fails_when_a_supply_chain_file_cannot_be_read",
        &["supply_chain_gate", "release_age_exclusions_gate"],
    ),
    (
        "fails_on_a_missing_or_failing_typescript_report",
        &["ts_mutation_gate"],
    ),
    (
        "fails_when_unviable_files_are_missing_or_unreviewed",
        &["unviable_gate"],
    ),
    (
        "the_default_check_refuses_stale_reviews_of_unviable_mutants",
        &["unviable_reviews_gate"],
    ),
    ("release_gate_runs_on_the_real_files", &["release_gate"]),
    (
        "reports_every_gate_of_the_version_step_that_fails",
        &[
            "unreleased_shape_gate",
            "duplicate_entries_gate",
            "breaking_spellings_gate",
        ],
    ),
    (
        "reads_the_released_sections_against_the_integration_branch",
        &["released_sections_gate"],
    ),
    (
        "searches_the_breaking_names_against_the_integration_branch",
        &["breaking_names_gate"],
    ),
    (
        "searches_the_removed_names_against_the_integration_branch",
        &["removed_names_gate"],
    ),
    (
        "says_where_the_workflow_differs_from_xtask_s",
        &["workflow_gate"],
    ),
    (
        "fails_on_missing_or_incomplete_coverage",
        &["coverage_gate"],
    ),
    (
        "requires_the_gate_to_refuse_a_path_only_an_integration_test_reaches",
        &["coverage_locality"],
    ),
    (
        "accepts_missed_mutants_its_gate_then_judges",
        &["corpus_gate"],
    ),
    (
        "requires_every_source_of_the_cpu_reference_mutated_or_left_out_with_a_reason",
        &["corpus_sources_gate"],
    ),
    (
        "requires_the_fused_build_to_have_run_with_its_option",
        &["fused_gate"],
    ),
    (
        "requires_the_optimized_build_at_its_level_with_its_law",
        &["optimized_gate"],
    ),
    (
        "refuses_a_crate_forcing_a_host_mode_unlisted",
        &["host_mode_crates_gate"],
    ),
    (
        "refuses_checks_that_change_the_working_tree",
        &["tree_gate"],
    ),
    ("refuses_a_gpu_source_left_mutated", &["mutant_left_gate"]),
    (
        "refuses_an_unreviewed_float_test_through_its_step",
        &["zero_tests_gate"],
    ),
];

/// The functions of xtask's code named as gates that no step of the check runs: builders and
/// predicates of steps, gates of other commands, and the bodies of gates above.
///
/// Membership is review only: the law needs no refusal of a name listed here (finding MB-5
/// of the seventh deep review of visual block 2, #34).
const OTHER_GATES: [&str; 7] = [
    "cargo_gate",
    "commit_msg_gate",
    "crates_test_data_gate",
    "is_static_gate",
    "pre_push_gate",
    "reviewed_errors_gate",
    "tool_gate",
];

#[test]
fn holds_every_gate_of_the_check_to_a_refusal() {
    // Finding K5-2 of the sixth deep review of visual block 2 (#34): twenty-seven gates of the
    // check were seen refusing through no step, so each could be emptied, left out of its
    // step or given the wrong input with no test failing.
    let run: BTreeSet<&str> = [Mode::Full { jobs: FAKE_JOBS }, CHANGES_MODE]
        .into_iter()
        .flat_map(check_steps)
        .flat_map(|step| gates_of(&step.action))
        .copied()
        .collect();
    let mut held = BTreeSet::new();
    for (gate, action, _, _) in rules() {
        assert!(gates_of(&action).contains(&gate), "{gate}: {action:?}");
        let _again = held.insert(gate);
    }
    let tests = own_sources(true);
    for (test, gates) in HELD_ELSEWHERE {
        for gate in gates {
            assert!(held.insert(gate), "{gate}: held twice");
        }
        assert!(
            tests.iter().any(|(_, tokens)| tokens
                .windows(2)
                .any(|pair| pair[0].is_ident("fn") && pair[1].is_ident(test))),
            "{test}: a test of xtask"
        );
    }
    assert_eq!(held, run, "the gates held, the gates of the steps");
    // Every gate the code names is a step's, or one of the few that are not.
    let named: BTreeSet<String> = own_sources(false)
        .iter()
        .flat_map(|(_, tokens)| tokens)
        .filter(|token| token.kind == TokenKind::Ident && token.text.ends_with("_gate"))
        .map(|token| token.text.clone())
        .collect();
    let known: BTreeSet<String> = run
        .into_iter()
        .filter(|gate| gate.ends_with("_gate"))
        .chain(OTHER_GATES)
        .map(str::to_owned)
        .collect();
    assert_eq!(named, known, "the gates the code names, the gates known");
}

#[test]
fn stops_each_gate_at_whichever_read_fails() {
    // Every call each gate makes, failing in turn: the gate refuses, its failure naming the
    // call's subject (a file read, the patterns listed, the command run), whatever other
    // reads it finishes first. Each gate's own words stay asserted by its own tests.
    let mut seen = BTreeSet::new();
    let mut calls = 0_usize;
    let mut unnamed = Vec::new();
    for (gate, action, _, _) in rules() {
        if !seen.insert(format!("{action:?}")) {
            continue;
        }
        let step = [Step {
            name: "step".to_owned(),
            action,
        }];
        let mut whole = passing();
        assert_eq!(
            run_steps(&step, &mut whole, &mut Vec::new()),
            Ok(()),
            "{gate}"
        );
        // How many times each call was made before: each of its occurrences is broken in
        // turn, so that a file read twice fails at the second read too.
        let mut made: BTreeMap<String, usize> = BTreeMap::new();
        for call in &whole.ran {
            // Each way a call can fail: a read refused; a command not started; a command
            // started and ended in failure, saying nothing (a capture with no answer, a run
            // exiting with an error, its output gone).
            let name = call.strip_prefix("capture ").unwrap_or(call).to_owned();
            let before = made.entry(name.clone()).or_default();
            let occurrence = *before;
            *before = before.saturating_add(1);
            let mut broken = passing();
            broken.spared = occurrence;
            broken.broken = Some(name);
            let mut ways = vec![broken];
            if let Some(line) = call.strip_prefix("capture ") {
                let mut silent = passing();
                silent.fail = Some(line.to_owned());
                silent.spared = occurrence;
                ways.push(silent);
            } else if !call.starts_with("read ") && !call.starts_with("list ") {
                let mut silent = passing();
                silent.fail = Some(call.clone());
                silent.spared = occurrence;
                silent.files.retain(|key, _| {
                    key != &format!("stdout {call}") && key != &format!("stderr {call}")
                });
                ways.push(silent);
            }
            for mut fake in ways {
                let failed =
                    run_steps(&step, &mut fake, &mut Vec::new()).map_err(|failure| failure.summary);
                calls = calls.saturating_add(1);
                // The subject: what follows the kind of call, its words without the quoting a
                // message adds.
                let subject = ["read ", "capture ", "list "]
                    .iter()
                    .find_map(|kind| call.strip_prefix(kind))
                    .unwrap_or(call);
                // Named by its first words, or, for a merge base alone, by its last (what its
                // fallback names: the branch, after the commands it tried).
                let words: Vec<&str> = subject
                    .split_whitespace()
                    .map(|word| word.trim_matches(['"', '[', ']']))
                    .collect();
                // The merge base with the upstream gives way to the next base
                // (`gives_way`): the gate ends as it does with no upstream, and naming it is
                // not enough. Any other failure is named.
                let named = if crate::tests::gives_way(subject) {
                    let mut absent = passing();
                    let _absent = absent.files.remove(&format!("capture {subject}"));
                    failed
                        == run_steps(&step, &mut absent, &mut Vec::new())
                            .map_err(|failure| failure.summary)
                } else {
                    failed.as_ref().is_err_and(|said| {
                        words.iter().take(3).all(|word| said.contains(word))
                            || (subject.starts_with("git merge-base ")
                                && words.last().is_some_and(|word| said.contains(word)))
                    })
                };
                if !named {
                    unnamed.push(format!("{gate} | {call} | {failed:?}"));
                }
            }
        }
    }
    assert_eq!(unnamed, Vec::<String>::new(), "each failure named");
    // Exact, so that a gate whose calls are no longer all broken, or a new call, shows here
    // (the unviable gate's read of the GPU workspace's report added four, 2026-11-29; the
    // supply-chain step's read of the lock file and capture of the commit's date four more;
    // the loaded-files gate's optimized build three more; the zero tests step four more; the
    // light check's seven, 2026-11-30: its coverage gate's five reads, its summary, the
    // sources, the Stryker configuration, the summary again and the reviews, each failing one
    // way, and its doc codes control's one command, failing two ways; the names gate's reads
    // of the merge base and of the reviews there, gone with #24 step 166, took four,
    // 2026-11-30). Each source the fake gives a split package beyond its one adds twelve:
    // eleven, and the history gate's read of every tracked text file (counted on a run,
    // 2026-12-04). The vendored gate's reads of the root manifest and the GPU lock, and its
    // capture of cargo's metadata, failing two ways, add five more (2026-12-08). The decimals
    // gate's listing of the JSON files and its read of each fail one way each. The math layer
    // step's capture of the root's resolved metadata fails two ways. The register of float
    // equality, read by the test code step and by each gate reading every tracked text file,
    // adds six (counted on a run, 2026-12-09). The names gate of the registers' reasons
    // reading the zero tests register adds one, a read refused (2026-12-18). The membership
    // step, whose first row the crate kinds gate of the modules gives, adds its 26 calls, each
    // a read or a listing refused (counted on a run, 2026-12-18).
    // The WGSL tools' and their fuzzing workspace's gates, steps and reads added 187 (counted
    // gate by gate on a run, 2026-12-09, on main at 0.34.0 with them and without, unitemized,
    // the same on main at 0.36.0, whose calls of its own are counted beside; roadmap #24 step
    // 107 derives each count from the registries). The crate kinds gate of
    // the modules reads their three manifests, adding three (counted on a run, 2026-12-19).
    // The preflight's grep, the tool of the search for a mutant left in place, added two.
    // The Windows workflow, a text file of the fake, is read by five gates of every tracked
    // text file: history, conflict markers, list counts, retired patterns and citations
    // (counted on a run, 2026-12-23). The rest's figures gate, its reads of the two texts and
    // of the rest's record, and the three files the fake holds for it, read by the gates of
    // every tracked text file, add 23 (counted on a run, 2026-12-25). Each reading of the
    // integration base by a gate (the history gate and the released sections) lists its
    // branches and asks whether the integration branch holds main, each capture failing two
    // ways, adding eight (counted on a run, 2026-12-27).
    // The split boxes gate lists and reads the code files as the delegating constructor gate
    // does, each call failing one way: their count is derived from the fake's files
    // (`code_files_operations`).
    assert_eq!(
        calls,
        1615 + 187
            + 3
            + 2
            + 5
            + 23
            + 8
            + crate::tests::code_files_operations()
            // Each source of the library the fake holds for the split boxes gate alone, whose
            // reads fail sixteen ways beyond the code files' (counted on a run, 2026-12-24).
            + 16 * crate::tests::dispatch_sources_added()
            + 12 * crate::tests::extra_fake_sources()
            + crate::tests::decimals_gate_operations(),
        "every way each gate's calls fail"
    );
}

#[test]
fn refuses_a_doc_codes_fixture_that_did_not_start() {
    // Its output still says the code, as a fake that answers it would: a command that did not
    // start is no rustdoc failing for that code.
    let fixture = crate::doc_codes_fixture_command().line();
    let mut fake = passing();
    fake.broken = Some(fixture.clone());
    assert_eq!(
        crate::actions::doc_tests(&mut fake).map_err(|failure| failure.summary),
        Err(format!(
            "the doc tests of crates/xtask/tests/fixtures/doc-codes did not fail on its error \
             code: cannot run `{fixture}`: not found"
        ))
    );
}

#[test]
fn refuses_a_doc_codes_fixture_stopped_or_not_text_whatever_it_said() {
    // Its output still says the code in both: a fixture stopped by a signal, or one that
    // succeeded writing output that is not text, is no rustdoc failing for that code.
    let fixture = crate::doc_codes_fixture_command().line();
    let refused = |why: &str| {
        Err(format!(
            "the doc tests of crates/xtask/tests/fixtures/doc-codes did not fail on its error \
             code: `{fixture}` {why}"
        ))
    };
    let mut stopped = passing();
    stopped.killed = Some(fixture.clone());
    assert_eq!(
        crate::actions::doc_tests(&mut stopped).map_err(|failure| failure.summary),
        refused("was stopped by signal 9 (SIGKILL)"),
        "stopped"
    );
    let mut not_text = passing();
    let _failed = not_text.files.remove(&format!("fails {fixture}"));
    let _previous = not_text
        .files
        .insert(format!("not text {fixture}"), String::new());
    assert_eq!(
        crate::actions::doc_tests(&mut not_text).map_err(|failure| failure.summary),
        refused("wrote output that is not UTF-8 text"),
        "not text"
    );
}

#[test]
fn needs_prlimit_on_linux_only_whatever_machine_runs_the_tests() {
    // The host is the environment's: the same broken prlimit refused on Linux, accepted on a
    // Mac, on any machine.
    let step = [Step {
        name: "step".to_owned(),
        action: Action::Preflight(crate::Preflight::every(), crate::MutationRun::Absent),
    }];
    let without_prlimit = |os| {
        let mut fake = passing();
        fake.environment.os = os;
        fake.broken = Some("prlimit --version".to_owned());
        run_steps(&step, &mut fake, &mut Vec::new()).map_err(|failure| failure.summary)
    };
    assert_eq!(
        without_prlimit("linux"),
        Err(
            "step: the checks cannot run here: cannot run `prlimit --version`: not found; to \
             install: install util-linux (its prlimit bounds the memory of each test program of \
             the mutation tests)"
                .to_owned()
        ),
        "on Linux"
    );
    assert_eq!(without_prlimit("macos"), Ok(()), "on a Mac");
}

#[test]
fn stops_each_check_at_whichever_call_fails() {
    // The harness of `stops_each_gate_at_whichever_read_fails`, over each mode's whole check
    // and each part, in each mode: the actions no gate rule runs (the coverage, the
    // mutation steps, the tree's state, the reviews of unviable mutants) refuse a call broken
    // too. Each step is run after the one recording the tree, which the steps reading it
    // need, so that each call is broken where that step makes it, not only in the first step
    // that makes it, at the cost of each step's own calls rather than the whole check's.
    let mut unnamed = Vec::new();
    for (label, all) in [CHANGES_MODE, Mode::Full { jobs: FAKE_JOBS }]
        .into_iter()
        .map(|mode| (format!("{mode:?}"), check_steps(mode)))
        .chain(
            [Mode::Full { jobs: FAKE_JOBS }, CHANGES_MODE]
                .into_iter()
                .flat_map(|mode| {
                    crate::full_parts().into_iter().map(move |part| {
                        (
                            format!("part {} ({mode:?})", part.name()),
                            crate::part_steps(part, mode),
                        )
                    })
                }),
        )
    {
        let recorded = all
            .iter()
            .find(|first| first.action == Action::TreeRecorded);
        // The final part reads the reports the shards leave: the first holds the unviable
        // mutants of a passing run, the others none.
        let reports: Vec<String> = all
            .iter()
            .filter_map(|step| {
                if let Action::ShardsUnviableGate(_, reports) = &step.action {
                    Some(reports.clone())
                } else {
                    None
                }
            })
            .flatten()
            .collect();
        // It reads the reports the halves of a split package leave: each half's sources of
        // the package's passing report.
        let halves: Vec<(String, &[&str], crate::Package)> = all
            .iter()
            .filter_map(|step| {
                if let Action::SplitReportsGate(package, read) = &step.action {
                    Some((*package, read.clone()))
                } else {
                    None
                }
            })
            .flat_map(|(package, read)| {
                read.into_iter()
                    .zip(package.mutation_halves.iter().copied())
                    .map(move |(report, files)| (report, files, package))
            })
            .collect();
        let fake = || {
            let mut fake = passing();
            for (report, files, package) in &halves {
                let whole = fake
                    .files
                    .get(&format!("{}/reports/mutation/mutation.json", package.dir))
                    .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
                    .unwrap_or_default();
                let own: serde_json::Map<String, serde_json::Value> = whole
                    .get("files")
                    .and_then(serde_json::Value::as_object)
                    .into_iter()
                    .flatten()
                    .filter(|(file, _)| files.contains(&file.as_str()))
                    .map(|(file, entry)| (file.clone(), entry.clone()))
                    .collect();
                let _new = fake.files.insert(
                    report.clone(),
                    serde_json::json!({ "files": own }).to_string(),
                );
            }
            let unviable = fake.files.get(UNVIABLE_REPORT).cloned().unwrap_or_default();
            for (index, report) in reports.iter().enumerate() {
                let text = if index == 0 {
                    unviable.clone()
                } else {
                    String::new()
                };
                let _new = fake.files.insert(report.clone(), text);
            }
            fake
        };
        for step in &all {
            let steps: Vec<Step> = recorded
                .filter(|first| first.action != step.action)
                .into_iter()
                .chain([step])
                .cloned()
                .collect();
            unnamed.extend(unrefused(&label, &steps, &fake));
        }
    }
    assert_eq!(
        unnamed,
        Vec::<String>::new(),
        "each broken call refused or said"
    );
}

#[test]
fn stops_each_gate_at_whichever_file_it_lists_cannot_be_read() {
    // The passing fake lists no specification and no TypeScript test: with one of each, the
    // gate of the names reviews cite reads them, and refuses each read broken.
    let listing = || {
        let mut fake = passing();
        let _spec = fake
            .files
            .insert("spec/a.md".to_owned(), "# A\n".to_owned());
        let _test = fake
            .files
            .insert("apps/roadmap/test/a.test.ts".to_owned(), String::new());
        fake
    };
    let names = [Step {
        name: "Names".to_owned(),
        action: Action::UnviableNamesGate,
    }];
    assert_eq!(
        unrefused("the names", &names, &listing),
        Vec::<String>::new(),
        "each read refused"
    );
    // A source of the math layer that does not lex is refused, not read as no code.
    let mut unlexed = passing();
    let _source = unlexed.files.insert(
        "crates/audio-core/src/math.rs".to_owned(),
        "\"open\n".to_owned(),
    );
    let layer = [Step {
        name: "p".to_owned(),
        action: Action::MathLayerGate,
    }];
    assert_eq!(
        run_steps(&layer, &mut unlexed, &mut Vec::new()),
        failed(
            "p: crates/audio-core/src/math.rs:1: does not lex as Rust (cannot parse string into \
             token stream): the gates read the tokens of every Rust source"
        ),
        "an unlexed source"
    );
}

/// A passing fake holding the reports of the halves of the oracle's mutation testing, each
/// its half's sources of the oracle's passing report, then edited by `edit` (the reports, in
/// the order of the halves).
fn with_halves(edit: &dyn Fn(&mut [serde_json::Value])) -> Fake {
    let oracle = PACKAGES[1];
    let mut fake = passing();
    let whole: serde_json::Value = fake
        .files
        .get("tooling/oracle/reports/mutation/mutation.json")
        .and_then(|text| serde_json::from_str(text).ok())
        .expect("the oracle's report");
    let mut halves: Vec<serde_json::Value> = oracle
        .mutation_halves
        .iter()
        .map(|files| {
            let own: serde_json::Map<String, serde_json::Value> = whole
                .get("files")
                .and_then(serde_json::Value::as_object)
                .into_iter()
                .flatten()
                .filter(|(file, _)| files.contains(&file.as_str()))
                .map(|(file, entry)| (file.clone(), entry.clone()))
                .collect();
            serde_json::json!({ "files": own })
        })
        .collect();
    edit(&mut halves);
    for (path, report) in crate::half_reports(oracle).into_iter().zip(halves) {
        let _new = fake.files.insert(path, report.to_string());
    }
    fake
}

#[test]
fn runs_the_gates_of_a_split_package_over_its_halves_reports() {
    let oracle = PACKAGES[1];
    let gates = [
        Action::SplitReportsGate(oracle, crate::half_reports(oracle)),
        Action::SplitScopeGate(oracle, crate::half_reports(oracle)),
    ];
    let run = |fake: &mut Fake, action: &Action| {
        let step = Step {
            name: "step".to_owned(),
            action: action.clone(),
        };
        run_steps(&[step], fake, &mut Vec::new())
    };
    for gate in &gates {
        assert_eq!(
            run(&mut with_halves(&|_| {}), gate),
            Ok(()),
            "{gate:?}: passing"
        );
    }
    // A mutant of the second half survived: the reports gate reads it in the merged report.
    let survived = |halves: &mut [serde_json::Value]| {
        let mutant = halves
            .get_mut(1)
            .and_then(|report| report.pointer_mut("/files/src~1inputs.ts/mutants/0/status"))
            .expect("a mutant of the second half");
        *mutant = serde_json::json!("Survived");
    };
    let [reports, scope] = &gates;
    assert_eq!(
        run(&mut with_halves(&survived), reports),
        failed(
            "step: tooling/oracle: mutants not killed: tooling/oracle/src/inputs.ts:1 A Survived"
        ),
        "a surviving mutant of a half"
    );
    // A source of the first half in the second's report: the merge refuses it, for both.
    let misplaced = |halves: &mut [serde_json::Value]| {
        let entry = halves
            .first()
            .and_then(|report| report.pointer("/files/src~1limited.ts"))
            .cloned()
            .expect("a source of the first half");
        let files = halves
            .get_mut(1)
            .and_then(|report| report.pointer_mut("/files"))
            .and_then(serde_json::Value::as_object_mut)
            .expect("the second half's files");
        let _held = files.insert("src/limited.ts".to_owned(), entry);
    };
    for gate in [reports, scope] {
        assert_eq!(
            run(&mut with_halves(&misplaced), gate),
            found(
                "step: the mutation reports of the halves cannot be merged",
                &[
                    "tooling/oracle: the mutation report of half 1 holds src/limited.ts, a \
                     source of no half or of another"
                        .to_owned(),
                    "tooling/oracle: src/limited.ts is in the mutation reports of two halves"
                        .to_owned(),
                ]
            ),
            "{gate:?}: a source in the other half's report"
        );
    }
}
