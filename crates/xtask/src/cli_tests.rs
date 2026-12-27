//! Tests of the command line of xtask: its commands, usage and targets.

use core::num::NonZeroUsize;
use std::ffi::OsString;
use std::io;

use crate::tests::{
    Broken, CHANGES_MODE, Fake, GIT_DIR, HERMETIC, INTEGRATION_BASE, MERGE_BASE, PART_NAMES,
    PUSH_STATUS, REVISION, command_lines, elapsed, expected_checks, failed, fake_revision,
    hermetic_git, hermetic_git_refusal, one_mutant, passing, revision_answers, run_cli, scratch,
    system,
};
use crate::{
    Action, BestEffort, Failure, PACKAGES, Step, SystemRunner, UNVIABLE_REPORT, UNVIABLE_REVIEWED,
    USAGE, bless_benchmarks_steps, bless_step, check_steps, cli, run_steps,
};

#[test]
fn reads_the_record_real_git_holds_at_a_commit() {
    let dir = scratch("record-at");
    std::fs::create_dir_all(dir.join("conformance/algorithms.json.d")).expect("a directory");
    std::fs::write(dir.join("conformance/algorithms.json.d/x"), "x\n").expect("a near name");
    std::fs::write(dir.join("conformance/algorithms.jsonx"), "y\n").expect("a near name");
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "."]);
    let _commit = hermetic_git(&dir, &["commit", "--quiet", "-m", "without"]);
    let without = hermetic_git(&dir, &["rev-parse", "HEAD"]);
    std::fs::write(
        dir.join("conformance/algorithms.json"),
        "{\n  \"a\": 1\n}\n",
    )
    .expect("a record");
    let _add_record = hermetic_git(&dir, &["add", "."]);
    let _record = hermetic_git(&dir, &["commit", "--quiet", "-m", "with"]);
    let with = hermetic_git(&dir, &["rev-parse", "HEAD"]);
    let mut runner = system(dir.path());
    assert_eq!(
        crate::file_at(&mut runner, without.trim(), crate::CONFORMANCE_RECORD)
            .map_err(|failure| failure.summary),
        Ok(None),
        "none at a commit without it, whatever names begin like it"
    );
    assert_eq!(
        crate::file_at(&mut runner, with.trim(), crate::CONFORMANCE_RECORD)
            .map_err(|failure| failure.summary),
        Ok(Some("{\n  \"a\": 1\n}\n".to_owned())),
        "its bytes at a commit with it"
    );
    assert!(
        crate::file_at(
            &mut runner,
            "0000000000000000000000000000000000000000",
            crate::CONFORMANCE_RECORD,
        )
        .is_err_and(|failure| failure.summary.starts_with(
            "cannot read conformance/algorithms.json at the merge base \
                 0000000000000000000000000000000000000000: `git ls-tree "
        )),
        "a commit git does not have"
    );
}

#[test]
fn reads_every_kind_of_mutation_target() {
    use crate::{Target, mutation_target};
    let krate = |name: &str| {
        *crate::RUST_CRATES
            .iter()
            .find(|krate| krate.name == name)
            .expect("a crate")
    };
    let package = |dir: &str| {
        *PACKAGES
            .iter()
            .find(|package| package.dir == dir)
            .expect("a package")
    };
    assert_eq!(
        mutation_target("audio-core"),
        Ok(Target::Crate(krate("audio-core"))),
        "a crate, by its name"
    );
    assert_eq!(
        Target::ChangedLines(fake_revision()).file(),
        None,
        "the lines changed name no file"
    );
    assert_eq!(
        mutation_target("conformance/visual"),
        Ok(Target::Corpus),
        "the visual corpus: the CPU reference's code it mutates, its check the only test"
    );
    assert_eq!(Target::Corpus.file(), None, "the corpus names no file");
    assert_eq!(
        mutation_target("crates/xtask/src/lib.rs"),
        Ok(Target::RustFile {
            krate: krate("xtask"),
            path: "crates/xtask/src/lib.rs".to_owned()
        }),
        "a Rust file, in its crate"
    );
    assert_eq!(
        mutation_target("bindings/audio-wasm/src/ffi.rs"),
        Ok(Target::RustFile {
            krate: krate("audio-wasm"),
            path: "bindings/audio-wasm/src/ffi.rs".to_owned()
        }),
        "a Rust file of the crate that shares a package's directory"
    );
    assert_eq!(
        mutation_target("bindings/audio-wasm"),
        Ok(Target::Package(package("bindings/audio-wasm"))),
        "a package, by its directory"
    );
    for (path, dir, source) in [
        ("apps/roadmap/src/board.ts", "apps/roadmap", "src/board.ts"),
        (
            "apps/playground/src/app.tsx",
            "apps/playground",
            "src/app.tsx",
        ),
        (
            "bindings/audio-wasm/ts/worklet/x.mts",
            "bindings/audio-wasm",
            "ts/worklet/x.mts",
        ),
        ("tooling/oracle/src/a.cts", "tooling/oracle", "src/a.cts"),
        ("tooling/config/eslint.js", "tooling/config", "eslint.js"),
        ("tooling/config/a.jsx", "tooling/config", "a.jsx"),
        ("tooling/config/a.mjs", "tooling/config", "a.mjs"),
        ("tooling/config/a.cjs", "tooling/config", "a.cjs"),
    ] {
        assert_eq!(
            mutation_target(path),
            Ok(Target::TypeScriptFile {
                package: package(dir),
                source: source.to_owned()
            }),
            "{path}: a source, in its package"
        );
    }
}

#[test]
fn refuses_what_is_no_mutation_target() {
    for (text, reason) in [
        (
            "--changed",
            "\"--changed\" is no crate, Rust file of a crate, TypeScript package or source of one, nor conformance/visual or `--changed <revision>`",
        ),
        (
            "apps/roadmap/test/board.test.ts",
            "\"apps/roadmap/test/board.test.ts\" is test code: name the source it tests",
        ),
        (
            "apps/roadmap/src/board.test.ts",
            "\"apps/roadmap/src/board.test.ts\" is test code: name the source it tests",
        ),
        (
            "crates/xtask/../audio-core/src/lib.rs",
            "\"crates/xtask/../audio-core/src/lib.rs\" is not a plain path from the root (no `.`, `..` or empty part)",
        ),
        (
            "./crates/xtask/src/lib.rs",
            "\"./crates/xtask/src/lib.rs\" is not a plain path from the root (no `.`, `..` or empty part)",
        ),
        (
            "crates/xtask//src/lib.rs",
            "\"crates/xtask//src/lib.rs\" is not a plain path from the root (no `.`, `..` or empty part)",
        ),
        (
            "apps/roadmap/",
            "\"apps/roadmap/\" is not a plain path from the root (no `.`, `..` or empty part)",
        ),
        (
            "crates/xtask",
            "\"crates/xtask\" is no crate, Rust file of a crate, TypeScript package or source of one, nor conformance/visual or `--changed <revision>`",
        ),
        (
            "crates/other/src/lib.rs",
            "\"crates/other/src/lib.rs\" is no crate, Rust file of a crate, TypeScript package or source of one, nor conformance/visual or `--changed <revision>`",
        ),
        (
            "crates/xtaskx/src/lib.rs",
            "\"crates/xtaskx/src/lib.rs\" is no crate, Rust file of a crate, TypeScript package or source of one, nor conformance/visual or `--changed <revision>`",
        ),
        (
            "apps/roadmap/src/page.astro",
            "\"apps/roadmap/src/page.astro\" is no crate, Rust file of a crate, TypeScript package or source of one, nor conformance/visual or `--changed <revision>`",
        ),
        (
            "apps/roadmap/README.md",
            "\"apps/roadmap/README.md\" is no crate, Rust file of a crate, TypeScript package or source of one, nor conformance/visual or `--changed <revision>`",
        ),
        (
            "apps/roadmap/src/lib.rs",
            "\"apps/roadmap/src/lib.rs\" is no crate, Rust file of a crate, TypeScript package or source of one, nor conformance/visual or `--changed <revision>`",
        ),
        (
            "crates/audio-core/src/a.ts",
            "\"crates/audio-core/src/a.ts\" is no crate, Rust file of a crate, TypeScript package or source of one, nor conformance/visual or `--changed <revision>`",
        ),
        (
            "crates/xtask/src/lib_tests.rs",
            "\"crates/xtask/src/lib_tests.rs\" is test code: name the source it tests",
        ),
        (
            "crates/xtask/tests/binary.rs",
            "\"crates/xtask/tests/binary.rs\" is test code: name the source it tests",
        ),
        (
            "crates/xtask/tests/fixtures/coverage-locality/src/lib.rs",
            "\"crates/xtask/tests/fixtures/coverage-locality/src/lib.rs\" is test code: name the source it tests",
        ),
        (
            "crates/xtask/src/lib.RS",
            "\"crates/xtask/src/lib.RS\" is no crate, Rust file of a crate, TypeScript package or source of one, nor conformance/visual or `--changed <revision>`",
        ),
        (
            "\u{1b}[2J",
            "\"\\u{1b}[2J\" is no crate, Rust file of a crate, TypeScript package or source of one, nor conformance/visual or `--changed <revision>`",
        ),
    ] {
        assert_eq!(
            crate::mutation_target(text),
            Err(reason.to_owned()),
            "{text}"
        );
    }
}

#[test]
fn mutates_every_mutant_of_one_target() {
    use crate::{mutants_steps, mutation_target};
    let jobs = NonZeroUsize::new(3).expect("three is not zero");
    let lines = |text: &str| {
        command_lines(&mutants_steps(
            &mutation_target(text).expect("a target"),
            jobs,
        ))
    };
    assert_eq!(
        lines("audio-core"),
        vec![
            "preflight",
            "mutant left gate",
            "fresh mutants.out",
            "Root: cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --package audio-core --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored",
            "unviable gate (Partial)",
        ],
        "a crate"
    );
    assert_eq!(
        lines("conformance/visual"),
        vec![
            "preflight",
            "mutant left gate",
            "fresh mutants.out-corpus",
            "corpus mutants (Full { jobs: 3 })",
        ],
        "the visual corpus, every mutant as the full check runs them"
    );
    assert_eq!(
        lines("crates/xtask/src/lib.rs"),
        vec![
            "preflight",
            "mutant left gate",
            "fresh mutants.out",
            "Root: cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --package xtask --file crates/xtask/src/lib.rs --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored",
            "unviable gate (Partial)",
        ],
        "a Rust file"
    );
    assert_eq!(
        lines("apps/roadmap"),
        vec![
            "preflight",
            "mutant left gate",
            "fresh apps/roadmap/reports/mutation",
            "Package(\"apps/roadmap\"): pnpm exec stryker run stryker.config.json --incremental --incrementalFile reports/stryker-incremental.json --force",
            "typescript mutation gate of apps/roadmap (Complete)",
        ],
        "a package, every mutant, its incremental file rewritten"
    );
    assert_eq!(
        lines("apps/roadmap/src/board.ts"),
        vec![
            "preflight",
            "mutant left gate",
            "fresh apps/roadmap/reports/mutation",
            "Package(\"apps/roadmap\"): pnpm exec stryker run stryker.config.json --mutate src/board.ts",
            "typescript mutation gate of apps/roadmap (Partial)",
        ],
        "a source: its incremental file untouched"
    );
    let names = |text: &str| -> Vec<String> {
        mutants_steps(&mutation_target(text).expect("a target"), jobs)
            .into_iter()
            .map(|step| step.name)
            .collect()
    };
    assert_eq!(
        names("crates/xtask/src/lib.rs"),
        vec![
            "Tools and platform",
            "No mutant left in place in the GPU workspace",
            "Fresh Rust mutation report",
            "Rust mutation testing of crates/xtask/src/lib.rs",
            "Rust unviable mutants reviewed"
        ],
        "named"
    );
    assert_eq!(
        names("audio-core")[3],
        "Rust mutation testing of audio-core",
        "named"
    );
    assert_eq!(
        names("apps/roadmap/src/board.ts"),
        vec![
            "Tools and platform",
            "No mutant left in place in the GPU workspace",
            "Fresh mutation report of apps/roadmap",
            "Mutation testing of apps/roadmap/src/board.ts",
            "TypeScript mutants of apps/roadmap/src/board.ts killed"
        ],
        "named"
    );
    assert_eq!(
        names("apps/roadmap")[3],
        "Mutation testing of apps/roadmap",
        "named"
    );
}

#[test]
fn mutates_every_mutant_of_the_gpu_workspace_for_a_target_in_it() {
    use crate::{mutants_steps, mutation_target};
    let jobs = NonZeroUsize::new(3).expect("three is not zero");
    let lines = |text: &str| {
        command_lines(&mutants_steps(
            &mutation_target(text).expect("a target"),
            jobs,
        ))
    };
    // The GPU workspace's crate, and a file of it: never the root's run, which would find
    // none of its mutants and pass; every mutant of that workspace, as a full check runs them.
    let gpu = vec![
        "preflight".to_owned(),
        "mutant left gate".to_owned(),
        "fresh mutants.out".to_owned(),
        format!(
            "gpu mutants {}",
            crate::apart_mutants_command(crate::ApartWorkspace::Gpu).line()
        ),
        "unviable gate (Partial)".to_owned(),
    ];
    assert_eq!(lines("visual-gpu"), gpu, "the GPU workspace's crate");
    assert_eq!(
        lines("crates/visual-gpu/src/bench.rs"),
        gpu,
        "a file of the GPU workspace"
    );
    let names = |text: &str| -> Vec<String> {
        mutants_steps(&mutation_target(text).expect("a target"), jobs)
            .into_iter()
            .map(|step| step.name)
            .collect()
    };
    assert_eq!(
        names("crates/visual-gpu/src/bench.rs")[3],
        "Rust mutation testing of crates/visual-gpu/src/bench.rs: every mutant (GPU workspace)",
        "named, saying the run is the whole workspace's"
    );
    assert_eq!(
        names("visual-gpu")[3],
        "Rust mutation testing of visual-gpu: every mutant (GPU workspace)",
        "named"
    );
}

#[test]
fn derives_the_mutation_jobs_from_a_cap_of_the_threads() {
    let mut fake = Fake {
        jobs: Some("4".to_owned()),
        ..passing()
    };
    assert_eq!(
        run_cli(
            &["mutants".to_owned(), "audio-core".to_owned()],
            &mut fake,
            &mut Vec::new(),
            &mut Vec::new()
        ),
        0,
        "a crate"
    );
    assert!(
        fake.ran.contains(&"cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --package audio-core --jobs 2 --timeout-multiplier 10 --minimum-test-timeout 40 -- -- --include-ignored".to_owned()),
        "half the cap's 4 threads, the timeouts derived from them: {:?}",
        fake.ran
    );
}

#[test]
fn refuses_a_cap_of_the_threads_it_cannot_read_before_any_command_that_starts_a_tool() {
    for (jobs, shown) in [("0", "0"), ("7", "7"), ("2\u{1b}[31m", "2\\u{1b}[31m")] {
        let mut fake = Fake {
            jobs: Some(jobs.to_owned()),
            ..passing()
        };
        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(
            run_cli(&["check".to_owned()], &mut fake, &mut out, &mut err),
            2,
            "{jobs:?}: a usage error"
        );
        assert_eq!(
            (
                String::from_utf8(out).expect("UTF-8"),
                String::from_utf8(err).expect("UTF-8")
            ),
            (
                String::new(),
                format!(
                    "error: XTASK_JOBS=\"{shown}\" is not a whole number from 1 to 6 (the machine's threads) written in decimal digits alone, with no sign, space or leading zero (see: cargo xtask help)\n"
                )
            ),
            "{jobs:?}: one line, the value escaped"
        );
        assert_eq!(fake.ran, Vec::<String>::new(), "{jobs:?}: no command");
        // The refusal's hint runs in the state that gives it: the usage prints, whole.
        let mut usage = Fake {
            jobs: Some(jobs.to_owned()),
            ..passing()
        };
        let (mut usage_out, mut usage_err) = (Vec::new(), Vec::new());
        assert_eq!(
            run_cli(
                &["help".to_owned()],
                &mut usage,
                &mut usage_out,
                &mut usage_err
            ),
            0,
            "{jobs:?}: the hint's command"
        );
        assert_eq!(
            (
                String::from_utf8(usage_out).expect("UTF-8"),
                String::from_utf8(usage_err).expect("UTF-8")
            ),
            (format!("{USAGE}\n"), String::new()),
            "{jobs:?}: the usage, whole"
        );
        // The commit-msg hook starts no tool: a commit is never refused for the cap.
        let mut message = Fake {
            jobs: Some(jobs.to_owned()),
            ..passing()
        };
        let (mut message_out, mut message_err) = (Vec::new(), Vec::new());
        assert_eq!(
            run_cli(
                &["commit-msg".to_owned(), "COMMIT_EDITMSG".to_owned()],
                &mut message,
                &mut message_out,
                &mut message_err
            ),
            0,
            "{jobs:?}: a valid message accepted: {}",
            String::from_utf8_lossy(&message_err)
        );
    }
}

#[test]
fn cli_mutates_one_target() {
    let mut out = Vec::new();
    let mut fake = passing();
    assert_eq!(
        run_cli(
            &["mutants".to_owned(), "audio-core".to_owned()],
            &mut fake,
            &mut out,
            &mut Vec::new()
        ),
        0,
        "a crate"
    );
    assert_eq!(
        fake.ran,
        [
            PREFLIGHT_RAN.as_slice(),
            MUTANT_LEFT_RAN.as_slice(),
            &[
                "fresh mutants.out",
                "cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --package audio-core --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored",
                "read mutants.out/log/baseline.log",
                "read mutants.out/unviable.txt",
                "read mutants.out/unviable-gpu.txt",
                "read mutants.out/unviable-wgsl.txt",
                "read mutants-unviable.txt",
            ]
        ]
        .concat(),
        "the preflight, then the mutants in half the threads of the machine"
    );
    assert!(
        String::from_utf8(out)
            .expect("UTF-8")
            .ends_with("  done in 1.5 s\n✔ all 5 checks passed in 7.5 s\n"),
        "said"
    );
    let mut source = passing();
    assert_eq!(
        run_cli(
            &["mutants".to_owned(), "apps/roadmap/src/a.ts".to_owned()],
            &mut source,
            &mut Vec::new(),
            &mut Vec::new()
        ),
        0,
        "a source that exists"
    );
    assert_eq!(
        source.ran.first().map(String::as_str),
        Some("read apps/roadmap/src/a.ts"),
        "read first"
    );
    assert!(
        source
            .ran
            .contains(&"pnpm exec stryker run stryker.config.json --mutate src/a.ts".to_owned())
            && source
                .ran
                .contains(&"read apps/roadmap/reports/mutation/mutation.json".to_owned()),
        "mutated, its report gated: {:?}",
        source.ran
    );
    let mut survivor = passing();
    let _report = survivor.files.insert(
        "apps/roadmap/reports/mutation/mutation.json".to_owned(),
        one_mutant("Survived", "M", 4),
    );
    let mut err = Vec::new();
    assert_eq!(
        run_cli(
            &["mutants".to_owned(), "apps/roadmap".to_owned()],
            &mut survivor,
            &mut Vec::new(),
            &mut err
        ),
        1,
        "a survivor fails"
    );
    assert_eq!(
        String::from_utf8(err).expect("UTF-8"),
        "error: TypeScript mutants of apps/roadmap killed: apps/roadmap: mutants not killed: apps/roadmap/x.ts:4 M Survived\n",
        "named"
    );
    let mut unlisted = passing();
    let _sources = unlisted
        .broken
        .replace(format!("list {}", crate::stryker_sources().join(" ")));
    assert_eq!(
        run_cli(
            &["mutants".to_owned(), "apps/roadmap".to_owned()],
            &mut unlisted,
            &mut Vec::new(),
            &mut Vec::new()
        ),
        1,
        "the disable comments must be read"
    );
}

#[test]
fn refuses_a_mutation_target_in_one_line() {
    for (args, reason) in [
        (
            vec!["mutants"],
            "`mutants` takes one target, or `--changed <revision>`",
        ),
        (
            vec!["mutants", "a", "b"],
            "`mutants` takes one target, or `--changed <revision>`",
        ),
        (
            vec!["mutants", "--changed", "a", "b"],
            "`mutants` takes one target, or `--changed <revision>`",
        ),
        (
            vec!["mutants", "crates/xtask/src/gone.rs"],
            "cannot read crates/xtask/src/gone.rs: missing",
        ),
        (
            vec!["mutants", "apps/roadmap/src/gone.ts"],
            "cannot read apps/roadmap/src/gone.ts: missing",
        ),
    ] {
        let args: Vec<String> = args.into_iter().map(str::to_owned).collect();
        let mut usage = Vec::new();
        let mut fake = passing();
        assert_eq!(
            run_cli(&args, &mut fake, &mut Vec::new(), &mut usage),
            2,
            "{args:?}"
        );
        assert_eq!(
            String::from_utf8(usage).expect("UTF-8"),
            format!("error: {reason} (see: cargo xtask help)\n"),
            "{args:?}"
        );
        assert!(
            !fake.ran.iter().any(|line| !line.starts_with("read ")),
            "{args:?}: nothing runs"
        );
    }
}

#[test]
fn cli_runs_check_and_reports_errors() {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        run_cli(&["check".to_owned()], &mut passing(), &mut out, &mut err),
        0,
        "check passes"
    );
    assert!(err.is_empty(), "no error output");

    let mut failing = passing();
    failing.fail = Some("cargo deny --locked check".to_owned());
    let mut err2 = Vec::new();
    assert_eq!(
        run_cli(
            &["check".to_owned()],
            &mut failing,
            &mut Vec::new(),
            &mut err2
        ),
        1,
        "check fails"
    );
    assert_eq!(
        String::from_utf8(err2).expect("UTF-8"),
        "error: Rust supply chain: `cargo deny --locked check` exited with code 3\n",
        "the command and its exit code on stderr"
    );

    let mut killed = passing();
    killed.killed = Some("cargo deny --locked check".to_owned());
    let mut err3 = Vec::new();
    assert_eq!(
        run_cli(
            &["check".to_owned()],
            &mut killed,
            &mut Vec::new(),
            &mut err3
        ),
        1,
        "a stopped command fails the check"
    );
    assert_eq!(
        String::from_utf8(err3).expect("UTF-8"),
        "error: Rust supply chain: `cargo deny --locked check` was stopped by signal 9 (SIGKILL)\n",
        "explained"
    );

    let mut help = Vec::new();
    assert_eq!(
        run_cli(
            &["help".to_owned()],
            &mut passing(),
            &mut help,
            &mut Vec::new()
        ),
        0,
        "help succeeds"
    );
    assert_eq!(help, format!("{USAGE}\n").into_bytes(), "help on stdout");
    assert_eq!(
        run_cli(
            &["help".to_owned()],
            &mut passing(),
            &mut Broken,
            &mut Vec::new()
        ),
        1,
        "broken stdout"
    );

    assert_eq!(
        run_cli(&[], &mut passing(), &mut Vec::new(), &mut Broken),
        2,
        "broken stderr still tells"
    );
    assert_eq!(
        run_cli(
            &["commit-msg".to_owned(), "missing".to_owned()],
            &mut passing(),
            &mut Vec::new(),
            &mut Broken
        ),
        1,
        "broken stderr still fails"
    );
}

#[test]
fn ignores_a_closed_reader_but_not_other_output_errors() {
    use io::Write as _;
    let mut closed = BestEffort(Pipe(io::ErrorKind::BrokenPipe));
    assert_eq!(
        closed.write(b"abc").map_err(|error| error.kind()),
        Ok(3),
        "write"
    );
    assert_eq!(
        closed.flush().map_err(|error| error.kind()),
        Ok(()),
        "flush"
    );
    let mut full = BestEffort(Pipe(io::ErrorKind::StorageFull));
    assert_eq!(
        full.write(b"abc").map_err(|error| error.kind()),
        Err(io::ErrorKind::StorageFull),
        "write"
    );
    assert_eq!(
        full.flush().map_err(|error| error.kind()),
        Err(io::ErrorKind::StorageFull),
        "flush"
    );
}

/// What the preflight of `task` asks and reads in a passing fake: a part's only its own
/// tools ([`GATES_PREFLIGHT_RAN`], the one part the commands' test runs), every other
/// command's every tool ([`PREFLIGHT_RAN`]).
const fn preflight_ran(task: &super::Task) -> &'static [&'static str] {
    if matches!(task, super::Task::CheckPart(..)) {
        &GATES_PREFLIGHT_RAN
    } else {
        &PREFLIGHT_RAN
    }
}

/// What the gates part's preflight asks and reads in a passing fake: only the tools its steps
/// run (its gates, cargo-deny, pnpm's audit and install, tar for the vendored crates), after
/// `.node-version`, the toolchain file and the root manifest it reads first.
const GATES_PREFLIGHT_RAN: [&str; 11] = [
    "read .node-version",
    "read rust-toolchain.toml",
    "read package.json",
    "capture git --version",
    "capture grep --version",
    "capture cargo --version",
    "capture cargo deny --version",
    "capture node --version",
    "capture pnpm --version",
    "capture rustc --version",
    "capture tar --version",
];

/// What the preflight reads and asks in a passing fake: `.node-version`, the toolchain file
/// and the root manifest, then the tools.
const PREFLIGHT_RAN: [&str; 18] = [
    "read .node-version",
    "read rust-toolchain.toml",
    "read package.json",
    "capture git --version",
    "capture grep --version",
    "capture cargo --version",
    "capture cargo +nightly-2026-11-01 --version",
    "capture cargo +nightly-2026-11-01 miri --version",
    "capture cargo llvm-cov --version",
    "capture cargo mutants --version",
    "capture cargo deny --version",
    "capture cargo nextest --version",
    "capture cargo fuzz --version",
    "capture node --version",
    "capture pnpm --version",
    "capture prlimit --version",
    "capture rustc --version",
    "capture tar --version",
];

/// What the refusal of a mutant left in place runs in a passing fake: its search, which
/// finds none.
const MUTANT_LEFT_RAN: [&str; 1] = ["capture grep -rnF --include=*.rs --exclude-dir=target -e \
                                    /* ~ changed by cargo-mutants ~ */ -- crates/visual-gpu"];

#[test]
fn bless_benchmarks_counts_and_rewrites_the_baseline() {
    let steps = bless_benchmarks_steps();
    assert_eq!(
        steps
            .iter()
            .map(|step| step.name.as_str())
            .collect::<Vec<_>>(),
        [
            "Build the engine module",
            "Bless the benchmark baseline",
            "Build the visual module",
            "Bless the visual benchmark baseline",
            "Bless this GPU's time (GPU workspace)"
        ],
        "names"
    );
    let check = check_steps(crate::Mode::Full {
        jobs: crate::tests::FAKE_JOBS,
    })
    .into_iter()
    .find(|step| {
        step.name
            == "Visual GPU time benchmark, checked only on a GPU the baseline holds (GPU workspace)"
    })
    .map(|step| command_lines(&[step]))
    .expect("the GPU time is checked");
    assert_eq!(
        command_lines(steps.get(4..).unwrap_or_default()),
        check
            .iter()
            .map(|line| line.replace(" -- check", " -- bless"))
            .collect::<Vec<_>>(),
        "this GPU's time blessed as the check measures it, its last word apart"
    );
    assert_eq!(
        command_lines(&steps),
        vec![
            "Package(\"bindings/audio-wasm\"): pnpm run build:wasm",
            "Package(\"bindings/audio-wasm\"): node scripts/benchmarks.ts bless",
            "Package(\"bindings/visual-wasm\"): pnpm run build:wasm",
            "Package(\"bindings/visual-wasm\"): node scripts/benchmarks.ts bless",
            "Root: cargo run --manifest-path crates/visual-gpu/Cargo.toml --locked --quiet -- bless"
        ],
        "builds each module, then runs its benchmark command's bless, which no package script runs, then this GPU's"
    );
    let mut fake = passing();
    let mut out = Vec::new();
    assert_eq!(
        run_cli(
            &["bless-benchmarks".to_owned()],
            &mut fake,
            &mut out,
            &mut Vec::new()
        ),
        0,
        "bless-benchmarks succeeds"
    );
    assert_eq!(
        fake.ran,
        [
            PREFLIGHT_RAN.as_slice(),
            MUTANT_LEFT_RAN.as_slice(),
            &[
                "pnpm run build:wasm",
                "node scripts/benchmarks.ts bless",
                "pnpm run build:wasm",
                "node scripts/benchmarks.ts bless",
                "cargo run --manifest-path crates/visual-gpu/Cargo.toml --locked --quiet -- bless"
            ]
        ]
        .concat(),
        "the preflight, then only each module's build and benchmark bless run"
    );
    assert_eq!(
        String::from_utf8(out).expect("utf-8"),
        "▶ [1/7] Tools and platform\n  done in 1.5 s\n▶ [2/7] No mutant left in place in the GPU \
         workspace\n  done in 1.5 s\n▶ [3/7] Build the engine module\n  done in 1.5 s\n▶ [4/7] \
         Bless the benchmark baseline\n  done in 1.5 s\n▶ [5/7] Build the visual module\n  done \
         in 1.5 s\n▶ [6/7] Bless the visual benchmark baseline\n  done in 1.5 s\n▶ [7/7] Bless \
         this GPU's time (GPU workspace)\n  done in 1.5 s\n✔ all 7 checks passed in 10.5 s\n",
        "progress"
    );
}

/// A passing fake: its spent base resolves ([`INTEGRATION_BASE`]).
fn blessing() -> Fake {
    passing()
}

/// How the fake lists the branches of the integration bases, as
/// [`INTEGRATION_REFS`](crate::tests::INTEGRATION_REFS) says (held equal by
/// `checks_the_conformance_against_the_spent_record`).
const INTEGRATION_LISTED: &str = "capture git for-each-ref --format=%(refname) \
                                  refs/remotes/origin/dev refs/remotes/origin/main \
                                  refs/heads/main";

/// How the fake asks whether the integration branch holds `main`, as
/// [`DEV_HOLDS_MAIN`](crate::tests::DEV_HOLDS_MAIN) says (held equal with
/// [`INTEGRATION_LISTED`]).
const HOLDS_LISTED: &str = "capture git merge-base --is-ancestor refs/remotes/origin/main \
                            refs/remotes/origin/dev";

/// How the fake lists the record of the conformance references at its merge base.
const RECORD_AT_BASE: &str = "capture git ls-tree --name-only \
                              fed4560000000000000000000000000000000000 -- \
                              conformance/algorithms.json";

/// How the fake shows the record of the conformance references at its merge base.
const SHOW_RECORD: &str =
    "capture git show fed4560000000000000000000000000000000000:conformance/algorithms.json";

/// The command `cargo xtask bless` runs, without options.
const BLESS_RAN: &str = "cargo run --package audio-cli --locked --quiet -- bless conformance \
                         --spent target/xtask/spent-algorithms.json";

#[test]
fn bless_reports_the_failure_of_the_bless_it_runs() {
    let mut fake = Fake {
        fail: Some(BLESS_RAN.to_owned()),
        ..blessing()
    };
    drop(fake.files.insert(RECORD_AT_BASE.to_owned(), String::new()));
    let mut err = Vec::new();
    assert_eq!(
        run_cli(&["bless".to_owned()], &mut fake, &mut Vec::new(), &mut err),
        1,
        "a failing bless fails the command"
    );
    assert_eq!(
        fake.ran.last().map(String::as_str),
        Some(BLESS_RAN),
        "the bless ran last"
    );
    assert_eq!(
        String::from_utf8(err).expect("utf-8"),
        format!("error: Bless conformance references: `{BLESS_RAN}` exited with code 3\n"),
        "the bless's own failure, once"
    );
}

#[test]
fn passes_its_options_on_and_tells_a_refused_one_as_a_usage_error() {
    let options = [
        "--frm-nothing",
        "--case-changed",
        "a",
        "--case-changed",
        "a",
    ];
    let ran = format!("{BLESS_RAN} {}", options.join(" "));
    let args: Vec<String> = core::iter::once(&"bless")
        .chain(&options)
        .map(|word| (*word).to_owned())
        .collect();
    let mut fake = Fake {
        refuse: Some(ran.clone()),
        ..blessing()
    };
    drop(fake.files.insert(RECORD_AT_BASE.to_owned(), String::new()));
    drop(
        fake.files
            .insert(format!("stdout {ran}"), "OPTION a\n".to_owned()),
    );
    drop(
        fake.files.insert(
            format!("stderr {ran}"),
            "error: unknown option \"--frm-nothing\" (see: cargo run -p audio-cli -- help)\n"
                .to_owned(),
        ),
    );
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        run_cli(&args, &mut fake, &mut out, &mut err),
        2,
        "audio-cli's usage error is xtask's"
    );
    assert_eq!(
        fake.ran.last(),
        Some(&ran),
        "every option passed on unread, in its order, a repeated one included"
    );
    assert_eq!(
        String::from_utf8(err).expect("utf-8"),
        "error: Bless conformance references: `audio-cli bless` refused the options given to cargo xtask bless: unknown option \"--frm-nothing\" (see: cargo xtask help)\n",
        "one line, with the child's reason, pointing to the usage"
    );
    assert!(
        String::from_utf8(out).expect("utf-8").contains(
            "  OPTION a\n  error: unknown option \"--frm-nothing\" (see: cargo run -p audio-cli -- help)\n  \
             failed after"
        ),
        "what it said on stdout, then on stderr, replayed in that order"
    );
    // Another failure of the same command is a failure, exit 1, without the pointer.
    let mut failing = Fake {
        fail: Some(ran.clone()),
        ..blessing()
    };
    drop(
        failing
            .files
            .insert(RECORD_AT_BASE.to_owned(), String::new()),
    );
    let mut failed_err = Vec::new();
    assert_eq!(
        run_cli(&args, &mut failing, &mut Vec::new(), &mut failed_err),
        1,
        "a failure"
    );
    assert_eq!(
        String::from_utf8(failed_err).expect("utf-8"),
        format!("error: Bless conformance references: `{ran}` exited with code 3\n"),
        "said as a failure"
    );
    // A usage error of a command among several steps is still xtask's usage error: the
    // flag survives the step's summary.
    let mut refused = Fake {
        refuse: Some(BLESS_RAN.to_owned()),
        ..blessing()
    };
    drop(
        refused
            .files
            .insert(RECORD_AT_BASE.to_owned(), String::new()),
    );
    let mut refused_out = Vec::new();
    assert_eq!(
        run_steps(&[bless_step(&[])], &mut refused, &mut refused_out),
        Err(Failure {
            summary: "Bless conformance references: `audio-cli bless` refused the options \
                      given to cargo xtask bless"
                .to_owned(),
            details: Vec::new(),
            usage: true,
        }),
        "a usage error, through the step"
    );
}

#[test]
fn refuses_to_be_given_the_record_spent() {
    let mut fake = blessing();
    let mut err = Vec::new();
    assert_eq!(
        run_cli(
            &["bless", "--spent", "x"].map(str::to_owned),
            &mut fake,
            &mut Vec::new(),
            &mut err
        ),
        2,
        "a usage error"
    );
    assert_eq!(
        String::from_utf8(err).expect("utf-8"),
        "error: `bless` gives `--spent` itself: the spent record (see: cargo xtask help)\n",
        "said"
    );
    assert!(fake.ran.is_empty(), "before anything runs: {:?}", fake.ran);
}

#[test]
fn replays_the_result_lines_of_the_bless_on_stdout() {
    let results = "CHANGED sine-1000 (run bless)\nBITS sine-1000 binary32\n";
    let mut fake = blessing();
    drop(fake.files.insert(RECORD_AT_BASE.to_owned(), String::new()));
    drop(
        fake.files
            .insert(format!("stdout {BLESS_RAN}"), results.to_owned()),
    );
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        run_cli(&["bless".to_owned()], &mut fake, &mut out, &mut err),
        0,
        "bless succeeds"
    );
    let said = String::from_utf8(out).expect("utf-8");
    assert!(
        said.contains("  CHANGED sine-1000 (run bless)\n  BITS sine-1000 binary32\n  done in"),
        "each result line on stdout, as the step's: {said}"
    );
    assert!(err.is_empty(), "nothing on stderr");
    let mut refused = blessing();
    drop(
        refused
            .files
            .insert(RECORD_AT_BASE.to_owned(), String::new()),
    );
    drop(
        refused
            .files
            .insert(format!("stdout {BLESS_RAN}"), "MISMATCH a\n".to_owned()),
    );
    refused.fail = Some(BLESS_RAN.to_owned());
    let mut refused_out = Vec::new();
    assert_eq!(
        run_cli(
            &["bless".to_owned()],
            &mut refused,
            &mut refused_out,
            &mut Vec::new()
        ),
        1,
        "bless fails"
    );
    assert!(
        String::from_utf8(refused_out)
            .expect("utf-8")
            .contains("  MISMATCH a\n  failed after"),
        "what it refuses, on stdout too"
    );
}

/// `cargo xtask bless` through real processes: real git in a scratch repository whose main
/// holds no record, and a stand-in for `cargo` that refuses an option as `audio-cli` does,
/// with a result line on stdout and its error line on stderr. The step fails as a usage
/// error, its last line carrying the child's reason, after the child's lines in their order.
/// That cargo passes on the exit code of `audio-cli` is its documented behavior, review
/// only.
#[cfg(unix)]
#[test]
fn tells_a_refused_option_of_a_real_bless_as_a_usage_error_with_its_reason() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = scratch("bless-usage");
    let _init = hermetic_git(&root, &["init", "-q", "-b", "main"]);
    std::fs::write(root.join("a.txt"), "a\n").expect("file written");
    let _add = hermetic_git(&root, &["add", "a.txt"]);
    let _commit = hermetic_git(&root, &["commit", "-q", "-m", "docs: start"]);
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).expect("bin created");
    let stub = bin.join("cargo");
    std::fs::write(
        &stub,
        "#!/bin/sh\necho 'OPTION   --bogus'\necho 'error: unknown option \"--bogus\" (see: cargo run \
         -p audio-cli -- help)' >&2\nexit 2\n",
    )
    .expect("stub written");
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755))
        .expect("stub executable");
    let path: &'static str = Box::leak(
        format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").expect("a PATH")
        )
        .into_boxed_str(),
    );
    let env: &'static [(&'static str, &'static str)] = Box::leak(
        HERMETIC
            .into_iter()
            .chain([("PATH", path)])
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    let mut runner = SystemRunner {
        root: root.to_path_buf(),
        env,
        jobs: Ok(None),
    };
    let mut out = Vec::new();
    let failure = run_steps(
        &[bless_step(&["--bogus".to_owned()])],
        &mut runner,
        &mut out,
    )
    .expect_err("refused");
    assert_eq!(
        (failure.usage, failure.summary),
        (
            true,
            "Bless conformance references: `audio-cli bless` refused the options given to cargo xtask bless: unknown option \"--bogus\""
                .to_owned()
        ),
        "a usage error, with the reason the child gave"
    );
    let shown = String::from_utf8(out).expect("UTF-8");
    assert!(
        shown.contains(
            "  OPTION   --bogus\n  error: unknown option \"--bogus\" (see: cargo run -p audio-cli -- help)\n"
        ),
        "the child's result line, then its error line: {shown}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join(crate::SPENT_RECORD))
            .ok()
            .as_deref(),
        Some("null\n"),
        "the record at the merge base, none"
    );
}

#[test]
fn bless_renders_and_rewrites_the_references() {
    let step = bless_step(&[]);
    assert_eq!(step.name, "Bless conformance references", "name");
    assert_eq!(
        command_lines(&[step]),
        [format!("bless {BLESS_RAN}")],
        "blesses with the record at the merge base"
    );
    let mut fake = blessing();
    drop(fake.files.insert(
        RECORD_AT_BASE.to_owned(),
        "conformance/algorithms.json\n".to_owned(),
    ));
    drop(
        fake.files
            .insert(SHOW_RECORD.to_owned(), "{\"spent\": 1}\n".to_owned()),
    );
    let mut out = Vec::new();
    assert_eq!(
        run_cli(&["bless".to_owned()], &mut fake, &mut out, &mut Vec::new()),
        0,
        "bless succeeds"
    );
    assert_eq!(
        fake.ran,
        [
            PREFLIGHT_RAN.as_slice(),
            MUTANT_LEFT_RAN.as_slice(),
            &[
                INTEGRATION_LISTED,
                HOLDS_LISTED,
                "capture git merge-base HEAD refs/remotes/origin/dev",
                RECORD_AT_BASE,
                SHOW_RECORD,
                "write target/xtask/spent-algorithms.json",
                BLESS_RAN,
            ]
        ]
        .concat(),
        "the preflight, the record at the merge base, then bless with it"
    );
    assert_eq!(
        fake.files.get(crate::SPENT_RECORD).map(String::as_str),
        Some("{\"spent\": 1}\n"),
        "the record at the merge base, as git gives it"
    );
    assert_eq!(
        String::from_utf8(out).expect("utf-8"),
        "▶ [1/3] Tools and platform\n  done in 1.5 s\n▶ [2/3] No mutant left in place in the GPU \
         workspace\n  done in 1.5 s\n▶ [3/3] Bless conformance references\n  spent: its versions \
         at fed4560000000000000000000000000000000000 (merge base with origin/dev)\n  done in \
         1.5 s\n✔ all 3 checks passed in 4.5 s\n",
        "progress"
    );
    let mut named = blessing();
    drop(named.files.insert(RECORD_AT_BASE.to_owned(), String::new()));
    let mut named_out = Vec::new();
    assert_eq!(
        run_cli(
            &[
                "bless",
                "--case-changed",
                "a",
                "--from-nothing",
                "--case-changed",
                "b c",
                "--battery-changed"
            ]
            .map(str::to_owned),
            &mut named,
            &mut named_out,
            &mut Vec::new()
        ),
        0,
        "bless with every option succeeds"
    );
    assert_eq!(
        named.ran.last().map(String::as_str),
        Some(
            format!(
                "{BLESS_RAN} --case-changed a --from-nothing --case-changed b c --battery-changed"
            )
            .as_str()
        ),
        "every option passed on unread, in its order"
    );
    assert!(
        !named.ran.contains(&SHOW_RECORD.to_owned()),
        "nothing to show"
    );
    assert_eq!(
        named.files.get(crate::SPENT_RECORD).map(String::as_str),
        Some("null\n"),
        "no record at the merge base: nothing spent"
    );
    assert!(
        String::from_utf8(named_out)
            .expect("utf-8")
            .contains("  spent: none at fed4560000000000000000000000000000000000"),
        "said"
    );
}

#[test]
fn blesses_only_with_the_record_at_the_merge_base() {
    let mut cases: Vec<(Fake, &str)> = Vec::new();
    // The upstream of the branch resolves (MERGE_BASE), none of origin/dev, origin/main and
    // main: the versions pushed on the branch are not spent.
    let mut baseless = passing();
    crate::tests::with_integration_refs(&mut baseless, &[]);
    cases.push((
        baseless,
        "error: Bless conformance references: no merge base with origin/dev, origin/main or \
         main to read the algorithm versions spent from (fetch or create one of them)\n",
    ));
    let mut unlisted = blessing();
    unlisted.broken = Some(RECORD_AT_BASE.trim_start_matches("capture ").to_owned());
    cases.push((
        unlisted,
        "error: Bless conformance references: cannot read conformance/algorithms.json at the \
         merge base fed4560000000000000000000000000000000000: ",
    ));
    let mut unshown = blessing();
    drop(unshown.files.insert(
        RECORD_AT_BASE.to_owned(),
        "conformance/algorithms.json\n".to_owned(),
    ));
    cases.push((
        unshown,
        "error: Bless conformance references: cannot read conformance/algorithms.json at the \
         merge base fed4560000000000000000000000000000000000: ",
    ));
    let mut unwritable = blessing();
    drop(
        unwritable
            .files
            .insert(RECORD_AT_BASE.to_owned(), String::new()),
    );
    unwritable.broken = Some("write target/xtask/spent-algorithms.json".to_owned());
    cases.push((
        unwritable,
        "error: Bless conformance references: cannot write target/xtask/spent-algorithms.json: \
         read-only",
    ));
    for (mut fake, said) in cases {
        let mut err = Vec::new();
        assert_eq!(
            run_cli(&["bless".to_owned()], &mut fake, &mut Vec::new(), &mut err),
            1,
            "{said}"
        );
        assert!(
            String::from_utf8(err).expect("utf-8").starts_with(said),
            "{said}"
        );
        assert!(
            !fake.ran.contains(&BLESS_RAN.to_owned()),
            "{said}: nothing blessed"
        );
        assert!(
            !fake.ran.contains(&format!("capture {}", MERGE_BASE.0)),
            "{said}: the upstream never asked"
        );
    }
}

/// The command of the conformance step.
const CONFORMANCE_RAN: &str = "cargo run --package audio-cli --locked --quiet -- check \
                               conformance --spent target/xtask/spent-algorithms.json";

#[test]
fn checks_the_conformance_against_the_spent_record() {
    let step = Step {
        name: "Conformance (native)".to_owned(),
        action: Action::Conformance,
    };
    let mut fake = passing();
    drop(fake.files.insert(
        RECORD_AT_BASE.to_owned(),
        "conformance/algorithms.json\n".to_owned(),
    ));
    drop(
        fake.files
            .insert(SHOW_RECORD.to_owned(), "{\"spent\": 1}\n".to_owned()),
    );
    let mut out = Vec::new();
    assert_eq!(
        run_steps(core::slice::from_ref(&step), &mut fake, &mut out),
        Ok(()),
        "checked"
    );
    assert_eq!(
        [INTEGRATION_LISTED, HOLDS_LISTED].map(str::to_owned),
        [
            crate::tests::INTEGRATION_REFS.0,
            crate::tests::DEV_HOLDS_MAIN.0
        ]
        .map(|line| format!("capture {line}")),
        "the fake's answers, as written here"
    );
    assert_eq!(
        fake.ran,
        [
            INTEGRATION_LISTED,
            HOLDS_LISTED,
            "capture git merge-base HEAD refs/remotes/origin/dev",
            RECORD_AT_BASE,
            SHOW_RECORD,
            "write target/xtask/spent-algorithms.json",
            CONFORMANCE_RAN,
        ],
        "the spent record written, then the check given it"
    );
    assert_eq!(
        fake.files.get(crate::SPENT_RECORD).map(String::as_str),
        Some("{\"spent\": 1}\n"),
        "as git gives it"
    );
    assert!(
        String::from_utf8(out).expect("utf-8").contains(
            "  spent: its versions at fed4560000000000000000000000000000000000 (merge base with \
             origin/dev)\n"
        ),
        "said"
    );
    let mut failing = Fake {
        fail: Some(CONFORMANCE_RAN.to_owned()),
        ..passing()
    };
    assert_eq!(
        run_steps(core::slice::from_ref(&step), &mut failing, &mut Vec::new()),
        failed(format!(
            "Conformance (native): `{CONFORMANCE_RAN}` exited with code 3"
        )),
        "the check's failure"
    );
    let mut baseless = passing();
    crate::tests::with_integration_refs(&mut baseless, &[]);
    assert_eq!(
        run_steps(core::slice::from_ref(&step), &mut baseless, &mut Vec::new())
            .map_err(|failure| failure.summary),
        Err("Conformance (native): no merge base with origin/dev, origin/main or main to read the algorithm versions spent from (fetch or create one of them)".to_owned()),
        "no spent record to compare with: the step fails"
    );
    assert!(
        !baseless.ran.contains(&CONFORMANCE_RAN.to_owned()),
        "nothing checked without it"
    );
}

#[test]
fn says_in_its_usage_that_ci_parts_refuses_a_base_it_does_not_check() {
    let mut help = Vec::new();
    assert_eq!(
        run_cli(
            &["help".to_owned()],
            &mut passing(),
            &mut help,
            &mut Vec::new()
        ),
        0,
        "help succeeds"
    );
    let flat = String::from_utf8(help)
        .expect("UTF-8")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        flat.contains(
            "the default mode for a pull_request whose <base> is the integration branch, the \
             full mode for one whose <base> is main, any other <base> refused, and the full \
             mode for a push or a workflow_dispatch, whose <base> is empty"
        ),
        "the modes as `ci_mode` gives them: {flat}"
    );
    let mut refused = Vec::new();
    assert_eq!(
        run_cli(
            &[
                "ci-parts".to_owned(),
                "pull_request".to_owned(),
                String::new(),
                String::new(),
                "topic".to_owned(),
            ],
            &mut passing(),
            &mut Vec::new(),
            &mut refused
        ),
        1,
        "another base refused, as the usage says"
    );
    assert_eq!(
        String::from_utf8(refused).expect("UTF-8"),
        "error: the workflow checks a pull request into dev or main, not into \"topic\"\n",
        "said"
    );
}

/// Whether a command starts a tool of the checks, written apart from
/// `Task::starts_tools`: the match names every `Task`, so a command added does not
/// compile here until it is classed.
const fn starts_tools_by_class(task: &super::Task) -> bool {
    match task {
        super::Task::Check(_)
        | super::Task::CheckGates
        | super::Task::CheckNative
        | super::Task::CheckLight
        | super::Task::CheckPart(..)
        | super::Task::Mutants(_)
        | super::Task::Bless(_)
        | super::Task::BlessBenchmarks
        | super::Task::PrePush(_) => true,
        // They start no tool of the checks: they list, read a message or the event of
        // CI, install CI's system packages, or print the usage.
        super::Task::List(_)
        | super::Task::ListParts
        | super::Task::CommitMsg(_)
        | super::Task::CiParts(..)
        | super::Task::AptInstall
        | super::Task::Help => false,
    }
}

#[test]
fn refuses_a_shared_target_to_the_commands_that_start_cargo_mutants_alone() {
    // Derived from each command's steps (`mutation_preflighted`), never listed: a command
    // whose steps start cargo-mutants refuses `CARGO_TARGET_DIR` in its preflight, and the
    // step that would start them refuses it again (`run_action`), so that no command starts
    // a mutant under it, one that runs every step whatever fails included; every other
    // command runs with it. A row per action that starts cargo-mutants: the root's mutants
    // of the changes (`check`), of a crate, a file, the changed lines and a shard, the GPU
    // workspace's and the corpus's (`mutation-visual`, a GPU crate), and the changed lines'
    // mutants built and none tested (`--gates`, `--light`).
    let refusal = "CARGO_TARGET_DIR is set, which makes the jobs of cargo-mutants, each in its \
                   own copy of the tree, build into one shared target, so that a job can test \
                   another job's build and report a mutant missed or caught wrongly: unset it";
    for (command, refused) in [
        (&["check"][..], true),
        (&["check", "--full"][..], true),
        (&["check", "--full", "--part", "mutation-0"][..], true),
        (&["check", "--full", "--part", "mutation-visual"][..], true),
        (&["check", "--part", "mutation-0"][..], true),
        (&["check", "--part", "mutation-wgsl-0"][..], true),
        (&["mutants", "audio-core"][..], true),
        (&["mutants", "crates/xtask/src/lib.rs"][..], true),
        (&["mutants", "--changed", "dsp/block-2"][..], true),
        (&["mutants", "visual-gpu"][..], true),
        (&["check", "--gates"][..], true),
        (&["check", "--light"][..], true),
        (&["check", "--full", "--part", "miri"][..], false),
        (&["mutants", "apps/roadmap"][..], false),
    ] {
        let args: Vec<String> = command.iter().map(|&arg| arg.to_owned()).collect();
        let mut fake = passing();
        revision_answers(&mut fake);
        let _source = fake
            .files
            .insert("crates/xtask/src/lib.rs".to_owned(), String::new());
        fake.environment
            .variables
            .push("CARGO_TARGET_DIR".to_owned());
        let mut out = Vec::new();
        let mut err = Vec::new();
        let _code = run_cli(&args, &mut fake, &mut out, &mut err);
        let said = format!(
            "{}{}",
            String::from_utf8(out).expect("UTF-8"),
            String::from_utf8(err).expect("UTF-8")
        );
        assert_eq!(said.contains(refusal), refused, "{command:?}: {said}");
        if refused {
            // The preflight itself refuses it, before any work, not only the step that
            // would start the mutants: a preflight never told that they start cannot pass.
            assert!(
                said.contains(&format!(
                    "Tools and platform: the checks cannot run here: {refusal}"
                )),
                "{command:?}: {said}"
            );
            assert_no_mutant_started(&fake, command);
        }
    }
}

#[test]
fn refuses_a_shared_target_to_the_native_check_before_its_gpu_mutants() {
    // The native check reads its parts after its preflight, in a run of its own: its GPU
    // part's mutants refuse the shared target once the parts are read, before any runs.
    let mut fake = crate::tests::native_fake(&["crates/visual-gpu/src/lib.rs"]);
    fake.environment
        .variables
        .push("CARGO_TARGET_DIR".to_owned());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        run_cli(
            &["check".to_owned(), "--native".to_owned()],
            &mut fake,
            &mut out,
            &mut err
        ),
        1,
        "refused"
    );
    // Refused once its parts are read, before any of them runs: not after its tests.
    assert_eq!(
        String::from_utf8(out).expect("UTF-8"),
        "▶ [1/2] Tools and platform\n  done in 1.5 s\n\
         ▶ [2/2] No mutant left in place in the GPU workspace\n  done in 1.5 s\n\
         ✔ all 2 checks passed in 3.0 s\n  \
         the changes of cccccccccccccccccccccccccccccccccccccccc since \
         fed4560000000000000000000000000000000000 (merge base with origin/dev), on aarch64-apple-darwin\n  \
         no change reaches the Rust tests part: not run\n  \
         no change reaches the audio part: not run\n  \
         no change reaches the visual part: not run\n  \
         no change reaches the WGSL part: not run\n  \
         crates/visual-gpu/src/lib.rs changed: the GPU part runs\n"
    );
    assert_eq!(
        String::from_utf8(err).expect("UTF-8"),
        "error: Rust mutation testing (GPU workspace): CARGO_TARGET_DIR is set, which makes the \
         jobs of cargo-mutants, each in its own copy of the tree, build into one shared target, \
         so that a job can test another job's build and report a mutant missed or caught \
         wrongly: unset it\n"
    );
    assert_no_mutant_started(&fake, &["check", "--native"]);
}

/// Asserts that `fake` started no command sized as a mutation run (`Sizing::Mutants`):
/// `command` refused the shared target before any.
fn assert_no_mutant_started(fake: &Fake, command: &[&str]) {
    let started: Vec<&String> = fake
        .sized
        .iter()
        .filter(|(_, sizing)| matches!(sizing, crate::Sizing::Mutants(_)))
        .map(|(line, _)| line)
        .collect();
    assert!(
        started.is_empty(),
        "{command:?}: refused before any mutant: {started:?}"
    );
}

#[test]
fn sizes_every_mutation_and_stryker_run_the_checks_start_by_what_it_runs() {
    // Every command line that runs mutants, under a cap: the checks with a change, the full
    // check, its parts, the native check of a GPU change and each target of
    // `cargo xtask mutants`, each command they start held to the sizing its line shows and
    // its jobs to the cap's (`assert_sized`), so that a builder that leaves a mutation run
    // unsized fails here. Each command listed, and each `mutation-*` part, is required to
    // reach the kinds of run it starts; a part that runs Stryker is not yet, and the list is
    // typed (#24 step 243).
    let parts: Vec<(Vec<&str>, &[&str])> = PART_NAMES
        .iter()
        .map(|part| {
            let kinds: &[&str] = if part.starts_with("mutation-") {
                &["mutants"]
            } else {
                &[]
            };
            (vec!["check", "--full", "--part", *part], kinds)
        })
        .chain(
            PART_NAMES
                .iter()
                // The root's shards: the fake's change is in the root's crates, which the
                // pieces of the workspaces apart do not reach (their own test).
                .filter(|part| {
                    part.strip_prefix("mutation-")
                        .is_some_and(|shard| shard.parse::<usize>().is_ok())
                })
                .map(|part| (vec!["check", "--part", *part], &["mutants"][..])),
        )
        .collect();
    let commands: [(Vec<&str>, &[&str]); 9] = [
        (vec!["check"], &["mutants", "stryker"]),
        (vec!["check", "--full"], &["mutants", "stryker"]),
        (vec!["check", "--native"], &["mutants"]),
        (vec!["mutants", "audio-core"], &["mutants"]),
        (vec!["mutants", "crates/xtask/src/lib.rs"], &["mutants"]),
        (vec!["mutants", "visual-gpu"], &["mutants"]),
        (vec!["mutants", "apps/roadmap"], &["stryker"]),
        (vec!["mutants", "apps/roadmap/src/a.ts"], &["stryker"]),
        (vec!["mutants", "--changed", "dsp/block-2"], &["mutants"]),
    ];
    for (command, kinds) in commands.iter().chain(&parts) {
        let args: Vec<String> = command.iter().map(|&arg| arg.to_owned()).collect();
        let mut fake = if command == &["check", "--native"] {
            crate::tests::native_fake(&["crates/visual-gpu/src/lib.rs"])
        } else {
            passing()
        };
        revision_answers(&mut fake);
        // The file targets must exist; written for them alone, since an empty source fails
        // the gates of the checks before their mutants.
        if command.first() == Some(&"mutants") {
            for source in ["crates/xtask/src/lib.rs", "apps/roadmap/src/a.ts"] {
                let _source = fake.files.insert(source.to_owned(), String::new());
            }
        }
        let _change = fake.files.insert(
            format!("capture {}", crate::tests::CHANGES.0),
            crate::tests::CHANGES.1.to_owned(),
        );
        fake.jobs = Some("4".to_owned());
        let _code = run_cli(&args, &mut fake, &mut Vec::new(), &mut Vec::new());
        crate::tests::assert_sized(&fake, kinds);
    }
}

#[test]
fn every_command_that_starts_tools_runs_the_preflight_first() {
    // A law over the closed set of commands: `starts_tools_by_class` names every `Task`,
    // so a command added does not compile here until it is classed, and the count of the
    // commands met holds every class to a command line of its own.
    let commands: [&[&str]; 20] = [
        &["check"],
        &["check", "--gates"],
        &["check", "--native"],
        &["check", "--light"],
        &["check", "--full"],
        &["check", "--full", "--part", "gates"],
        &["check", "--part", "gates"],
        &["mutants", "audio-core"],
        &["mutants", "crates/xtask/src/lib.rs"],
        &["mutants", "apps/roadmap"],
        &["mutants", "--changed", "dsp/block-2"],
        &["bless"],
        &["bless-benchmarks"],
        &["pre-push"],
        &["list"],
        &["list", "--full", "--parts"],
        &["commit-msg", "message.txt"],
        &["ci-parts", "push", "a", "", ""],
        &["apt-install"],
        &["help"],
    ];
    let mut met = Vec::new();
    for command in commands {
        let args: Vec<String> = command.iter().map(|&arg| arg.to_owned()).collect();
        let mut fake = passing();
        revision_answers(&mut fake);
        let _source = fake
            .files
            .insert("crates/xtask/src/lib.rs".to_owned(), String::new());
        let os: Vec<OsString> = args.iter().map(OsString::from).collect();
        let task = super::task(&os, &mut fake).expect("a command");
        let starts_tools = starts_tools_by_class(&task);
        assert_eq!(
            task.starts_tools(),
            starts_tools,
            "{command:?}: a cap it cannot read is refused for it alone"
        );
        let discriminant = core::mem::discriminant(&task);
        if !met.contains(&discriminant) {
            met.push(discriminant);
        }
        if !starts_tools {
            continue;
        }
        let mut drifted = passing();
        revision_answers(&mut drifted);
        let _drifted_source = drifted
            .files
            .insert("crates/xtask/src/lib.rs".to_owned(), String::new());
        // A clean tree with a commit checked out, for the push of no commit.
        let _head = drifted.files.insert(
            "capture git rev-parse HEAD".to_owned(),
            "1111111111111111111111111111111111111111\n".to_owned(),
        );
        drifted.environment.variables = vec!["RUSTFLAGS".to_owned()];
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            run_cli(&args, &mut drifted, &mut out, &mut err),
            1,
            "{command:?}: refused by the preflight"
        );
        let said = String::from_utf8(out).expect("UTF-8");
        assert!(
            said.lines().next().is_some_and(
                |line| line.starts_with("▶ [1/") && line.ends_with("] Tools and platform")
            ),
            "{command:?}: the preflight first: {said}"
        );
        let first = drifted
            .ran
            .iter()
            .position(|line| line == PREFLIGHT_RAN[0])
            .expect("the preflight ran");
        let preflight = preflight_ran(&task);
        assert!(
            drifted
                .ran
                .get(first..first.saturating_add(preflight.len()))
                .is_some_and(|ran| ran.iter().eq(preflight.iter())),
            "{command:?}: the whole preflight: {:?}",
            drifted.ran
        );
        assert!(
            drifted.ran.get(..first).is_some_and(|before| before
                .iter()
                .all(|line| line.starts_with("capture git ") || line.starts_with("read "))),
            "{command:?}: before it, only git, to read the command, and reads: {:?}",
            drifted.ran
        );
    }
    assert_eq!(met.len(), 15, "every command met");
}

#[test]
fn blesses_only_where_the_checks_could_run() {
    // A bless writes what every later check compares with: it starts with the preflight of
    // the check, so that a build drifted by the environment (a profile, a wrapper, an
    // outside Cargo configuration) is never blessed.
    for (task, script) in [
        ("bless", BLESS_RAN),
        ("bless-benchmarks", "node scripts/benchmarks.ts bless"),
    ] {
        let mut fake = passing();
        fake.environment.variables = vec!["CARGO_PROFILE_RELEASE_OPT_LEVEL".to_owned()];
        let mut err = Vec::new();
        assert_eq!(
            run_cli(&[task.to_owned()], &mut fake, &mut Vec::new(), &mut err),
            1,
            "{task}: a drifting variable fails"
        );
        assert_eq!(
            String::from_utf8(err).expect("utf-8"),
            "error: Tools and platform: the checks cannot run here: \
             CARGO_PROFILE_RELEASE_OPT_LEVEL is set, which changes what cargo builds or how it \
             lints: unset it\n",
            "{task}: the preflight's reason"
        );
        assert!(
            !fake.ran.contains(&script.to_owned()),
            "{task}: nothing blessed"
        );
        let mut configured = passing();
        configured.environment.cargo_configs = vec!["/home/x/.cargo/config.toml".to_owned()];
        assert_eq!(
            run_cli(
                &[task.to_owned()],
                &mut configured,
                &mut Vec::new(),
                &mut Vec::new()
            ),
            1,
            "{task}: an outside Cargo configuration fails"
        );
        assert!(
            !configured.ran.contains(&script.to_owned()),
            "{task}: nothing blessed"
        );
    }
}

#[test]
fn lists_the_checks_in_order() {
    let mut out = Vec::new();
    assert_eq!(
        run_cli(
            &["list".to_owned()],
            &mut passing(),
            &mut out,
            &mut Vec::new()
        ),
        0,
        "listed"
    );
    let text = String::from_utf8(out).expect("UTF-8");
    assert!(
        text.starts_with(
            " 1. Tools and platform\n 2. No mutant left in place in the GPU workspace\n 3. Working \
             tree recorded\n 4. JavaScript dependencies\n"
        ),
        "{text}"
    );
    assert_eq!(
        text.lines().count(),
        check_steps(CHANGES_MODE).len(),
        "every check"
    );
    assert!(
        text.contains("Rust mutation testing of the changes\n"),
        "of the default check: {text}"
    );
    let mut full = Vec::new();
    let mut fake = passing();
    assert_eq!(
        run_cli(
            &["list".to_owned(), "--full".to_owned()],
            &mut fake,
            &mut full,
            &mut Vec::new()
        ),
        0,
        "listed"
    );
    let full = String::from_utf8(full).expect("UTF-8");
    assert!(
        full.contains(". Rust mutation testing\n") && !full.contains("of the changes"),
        "of the full check: {full}"
    );
    assert!(
        full.starts_with(
            " 1. Tools and platform\n 2. No mutant left in place in the GPU workspace\n 3. \
             Working tree recorded\n 4. Rust formatting\n"
        ),
        "in the order of the full check: {full}"
    );
    assert!(fake.ran.is_empty(), "listing runs nothing");
    assert_eq!(
        run_cli(
            &["list".to_owned()],
            &mut passing(),
            &mut Broken,
            &mut Vec::new()
        ),
        1,
        "broken stdout"
    );
}

#[test]
fn runs_the_full_check_before_pushing_a_tag() {
    let head = "1111111111111111111111111111111111111111";
    let mut tagged = passing();
    for (command, answer) in [
        ("git rev-parse HEAD".to_owned(), format!("{head}\n")),
        (
            "git status --porcelain --untracked-files=all --ignore-submodules=none".to_owned(),
            String::new(),
        ),
        (
            format!("git rev-parse --verify {head}^{{commit}}"),
            format!("{head}\n"),
        ),
    ] {
        let _answer = tagged.files.insert(format!("capture {command}"), answer);
    }
    let release = [
        "pre-push".to_owned(),
        head.to_owned(),
        "refs/heads/main".to_owned(),
        head.to_owned(),
        "refs/tags/v1.0.0".to_owned(),
    ];
    assert_eq!(
        run_cli(&release, &mut tagged, &mut Vec::new(), &mut Vec::new()),
        0,
        "a release"
    );
    assert!(
        tagged.ran.contains(
            &"cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --workspace --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored".to_owned()
        ) && !tagged.ran.contains(&format!("capture {}", MERGE_BASE.0)),
        "a pushed tag runs every mutant: {:?}",
        tagged.ran
    );
}

/// Asserts that `said`, a light check's output, opens with its opening gates, then says what
/// the changes reach, then runs the tests of what they reach.
fn light_said_in_order(said: &str) {
    let at = |text: &str| said.find(text).unwrap_or_else(|| panic!("{text}: {said}"));
    let order = [
        at("Tools and platform"),
        at("No mutant left in place in the GPU workspace"),
        at("  the changes since "),
        at("Rust tests, of the crates reached: audio-core, audio-battery"),
    ];
    assert!(order.is_sorted(), "{order:?}: {said}");
}

/// Asserts that the light check `fake` ran tested no mutant: the unviable reviews' gate
/// only lists them, the changed lines' are only built, and no Stryker run.
fn only_built(fake: &Fake) {
    assert_eq!(
        fake.ran
            .iter()
            .filter(|line| (line.starts_with("cargo mutants")
                && !line.ends_with(" --list --workspace"))
                || line.contains("stryker run"))
            .collect::<Vec<_>>(),
        [&crate::steps::changes_check_command(crate::tests::FAKE_JOBS).line()],
        "no mutant tested"
    );
}

#[test]
fn runs_the_light_check_of_what_the_changes_reach() {
    let core = "crates/audio-core/src/lib.rs";
    let mut fake = passing();
    let _diff = fake.files.insert(
        crate::tests::diff_since(INTEGRATION_BASE.1.trim()),
        crate::tests::one_line_change(core),
    );
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    let args = ["check".to_owned(), "--light".to_owned()];
    assert_eq!(
        run_cli(&args, &mut fake, &mut out, &mut errors),
        0,
        "{}{}",
        String::from_utf8_lossy(&out),
        String::from_utf8_lossy(&errors)
    );
    let said = String::from_utf8(out).expect("UTF-8");
    light_said_in_order(&said);
    assert!(
        fake.ran.contains(
            &"cargo test --package audio-core --package audio-battery --locked -- --include-ignored"
                .to_owned()
        ),
        "the reached crates' tests: {:?}",
        fake.ran
    );
    only_built(&fake);
}

/// What the fake ran for `check --light` on a diff changing `path`, once it succeeded.
fn light_ran(path: &str) -> Vec<String> {
    let mut fake = passing();
    let _diff = fake.files.insert(
        crate::tests::diff_since(INTEGRATION_BASE.1.trim()),
        crate::tests::one_line_change(path),
    );
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    let args = ["check".to_owned(), "--light".to_owned()];
    assert_eq!(
        run_cli(&args, &mut fake, &mut out, &mut errors),
        0,
        "{path}: {}{}",
        String::from_utf8_lossy(&out),
        String::from_utf8_lossy(&errors)
    );
    fake.ran
}

#[test]
fn runs_the_wgsl_gate_through_the_light_check_when_a_shader_changes() {
    // The targeted review of the fixes of the fourth deep review of the WGSL proof suite: the
    // light check's selection and its steps were each tested, never the command that wires
    // them, so that a flag dropped between them passed every test.
    let validate = "cargo run --manifest-path tooling/wgsl/Cargo.toml --package wgsl-test --locked \
                    --quiet -- validate ";
    let expected: Vec<String> = [
        "crates/visual-core/src/display.wgsl",
        "tooling/wgsl/wgsl-test/tests/fixtures/endless.wgsl",
        "tooling/wgsl/wgsl-test/tests/fixtures/invalid.wgsl",
    ]
    .into_iter()
    .map(|shader| format!("{validate}{shader}"))
    .collect();
    let validated = |ran: Vec<String>| -> Vec<String> {
        ran.into_iter()
            .filter(|line| line.contains(" validate "))
            .collect()
    };
    assert_eq!(
        validated(light_ran("crates/visual-gpu/src/square.wgsl")),
        expected,
        "a shader changed: the valid shaders together, each invalid fixture alone"
    );
    assert_eq!(
        validated(light_ran("README.md")),
        Vec::<String>::new(),
        "the control: no shader changed"
    );
}

#[test]
fn checks_a_push_then_runs_the_light_check_of_what_it_reaches() {
    let head = "1111111111111111111111111111111111111111";
    let core = "crates/audio-core/src/lib.rs";
    // The fake's own crates, which every gate reads, changed in the audio library's core.
    let mut fake = passing();
    let _diff = fake.files.insert(
        crate::tests::diff_since(INTEGRATION_BASE.1.trim()),
        crate::tests::one_line_change(core),
    );
    let _head = fake
        .files
        .insert("capture git rev-parse HEAD".to_owned(), format!("{head}\n"));
    assert_eq!(
        fake.files.get(&format!("capture {}", PUSH_STATUS.0)),
        Some(&String::new()),
        "a clean tree"
    );
    let peeled = fake.files.insert(
        format!("capture git rev-parse --verify {head}^{{commit}}"),
        format!("{head}\n"),
    );
    assert!(peeled.is_none(), "fresh fake");
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    let args = [
        "pre-push".to_owned(),
        head.to_owned(),
        "refs/heads/work".to_owned(),
    ];
    assert_eq!(
        run_cli(&args, &mut fake, &mut out, &mut errors),
        0,
        "clean push: {}{}",
        String::from_utf8_lossy(&out),
        String::from_utf8_lossy(&errors)
    );
    let said = String::from_utf8(out).expect("UTF-8");
    for reached in ["audio-battery", "audio-core"] {
        assert!(
            said.contains(&format!("  {core} changed: {reached} reached\n")),
            "{reached}: {said}"
        );
    }
    assert!(
        fake.ran.contains(
            &"cargo test --package audio-core --package audio-battery --locked -- --include-ignored"
                .to_owned()
        ),
        "the reached crates' tests: {:?}",
        fake.ran
    );
    only_built(&fake);
    assert!(said.contains("✔ all "), "then every check: {said}");
    light_said_in_order(&said);
    let mut dirty = passing();
    let third = dirty
        .files
        .insert("capture git rev-parse HEAD".to_owned(), format!("{head}\n"));
    let fourth = dirty.files.insert(
        "capture git status --porcelain --untracked-files=all --ignore-submodules=none".to_owned(),
        " M a.rs\n".to_owned(),
    );
    let fifth = dirty.files.insert(
        format!("capture git rev-parse --verify {head}^{{commit}}"),
        format!("{head}\n"),
    );
    assert!(
        third.is_none() && fourth.is_some() && fifth.is_none(),
        "fresh fake, but its clean status"
    );
    let mut err = Vec::new();
    assert_eq!(
        run_cli(&args, &mut dirty, &mut Vec::new(), &mut err),
        1,
        "dirty tree"
    );
    assert!(
        dirty.ran.iter().all(|line| !line.contains("cargo fmt")),
        "no check runs"
    );
    assert_eq!(
        String::from_utf8(err).expect("UTF-8"),
        "error: the push cannot be checked: the working tree has changes not committed, which the check would include: M a.rs\n",
        "says what to commit"
    );
    let mut blind = passing();
    let mut blind_err = Vec::new();
    assert_eq!(
        run_cli(&args, &mut blind, &mut Vec::new(), &mut blind_err),
        1,
        "no git"
    );
    assert_eq!(
        String::from_utf8(blind_err).expect("UTF-8"),
        "error: cannot read the work tree: `git rev-parse HEAD` exited with code 1: failed\n",
        "says what it could not read"
    );
}

#[test]
fn prints_the_details_of_a_failure_on_stdout_and_one_line_on_stderr() {
    let mut fake = passing();
    let unreviewed = fake.files.insert(
        UNVIABLE_REPORT.to_owned(),
        "crates/a/src/c.rs:1:1: replace g -> U with x\n".to_owned(),
    );
    assert!(unreviewed.is_some(), "report replaced");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        run_cli(
            &["check".to_owned(), "--full".to_owned()],
            &mut fake,
            &mut out,
            &mut err
        ),
        1,
        "the check fails"
    );
    assert!(
        fake.ran.contains(
            &"cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --workspace --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored".to_owned()
        ),
        "every mutant, in half the threads of the machine"
    );
    let checks = expected_checks(true);
    let took = elapsed(checks);
    assert_eq!(
        String::from_utf8(err).expect("UTF-8"),
        format!("error: 1 of {checks} checks failed, listed above\n"),
        "one line on stderr, counting the failed steps"
    );
    assert!(
        String::from_utf8(out).expect("UTF-8").ends_with(&format!(
            "▶ [{checks}/{checks}] Working tree unchanged by the checks\n  done in 1.5 s\n\
             ✘ 1 of {checks} checks failed in {took}\n\
             not reviewed: crates/a/src/c.rs: replace g -> U with x\n\
             stale review: crates/visual-core/src/image.rs: replace f -> T with Default::default()\n\
             Rust unviable mutants reviewed: unviable mutants must be reviewed in \
             {UNVIABLE_REVIEWED}: 2 problems, listed above\n"
        )),
        "every step run, then the problems and the failed step on stdout"
    );
}

#[test]
fn aligns_the_usage_in_the_order_of_its_first_line() {
    let mut lines = USAGE.lines();
    let first = lines.next().expect("a first line");
    // The commands: the alternatives of the first line, split at its `|` outside brackets
    // (`check [--full [--part <part>]|--gates|--native]` is one).
    let mut depth = 0_u32;
    let listed: Vec<&str> = first
        .trim_start_matches("usage: cargo xtask <")
        .trim_end_matches('>')
        .split(|character| {
            match character {
                '[' => depth += 1,
                ']' => depth -= 1,
                _ => {}
            }
            character == '|' && depth == 0
        })
        .filter_map(|form| form.split_whitespace().next())
        .collect();
    let mut described = Vec::new();
    let mut variables = Vec::new();
    let mut columns = Vec::new();
    let mut environment = false;
    for line in lines {
        if line == "environment:" {
            environment = true;
            continue;
        }
        let body = line.trim_start();
        let indent = line.len() - body.len();
        if indent == 2 {
            let name = body.split_whitespace().next().expect("a command");
            if environment {
                variables.push(name);
            } else {
                described.push(name);
            }
            let (_, description) = body
                .split_once("  ")
                .expect("a description after two spaces");
            columns.push(line.len() - description.trim_start().len());
        } else {
            columns.push(indent);
        }
    }
    // A command with several forms has a row for each, one after the other.
    described.dedup();
    assert_eq!(listed, described, "the rows follow the first line");
    assert_eq!(
        variables,
        [format!("{}=<n>", crate::JOBS_VARIABLE)],
        "the variables read, in a block of their own after the commands"
    );
    assert!(
        columns.windows(2).all(|pair| pair[0] == pair[1]),
        "every description starts at the same column: {columns:?}"
    );
}

#[test]
fn prints_each_hint_of_the_usage_whole_on_one_line() {
    // Finding MC-4 of the seventh deep review of visual block 2 (#34): a hint wrapped over two
    // printed lines is two shell commands to whoever copies it.
    for line in USAGE.lines() {
        if let Some((_, hint)) = line.split_once(crate::hints::HINT_OPENING.trim_end()) {
            assert!(
                hint.matches(')').count() > hint.matches('(').count(),
                "{line}"
            );
        }
    }
}

#[test]
fn names_in_the_usage_the_bases_xtask_reads_against() {
    let words = USAGE.split_whitespace().collect::<Vec<_>>().join(" ");
    let named = |base: &str| {
        if base == "@{upstream}" {
            "the upstream".to_owned()
        } else {
            base.to_owned()
        }
    };
    let (last, first) = crate::MUTATION_BASES
        .split_last()
        .expect("at least one base");
    let changes = format!(
        "the merge base with {} or {};",
        first
            .iter()
            .map(|base| named(base))
            .collect::<Vec<_>>()
            .join(", "),
        named(last)
    );
    // The integration branch while the remote's main is not ahead of it, which the rule
    // reads then, or refuses when they have diverged (`integration_base`).
    let [dev, main, local] = crate::INTEGRATION_BASES;
    let integration = format!(
        "the merge base with {dev}, unless {main} is ahead of it (then {main}) or the two have \
         diverged (then none), else {main}, else {local}"
    );
    for phrase in [&changes, &integration] {
        assert!(words.contains(phrase.as_str()), "{phrase}");
    }
    // Every mention of a base is one of the two phrases built from the constants: with them
    // taken out, no base is named.
    // The other `main`s, the branch a pull request goes into, named where it is no base.
    let rest = words
        .replace(changes.as_str(), "")
        .replace(integration.as_str(), "")
        .replace("every mutant on one into main,", "")
        .replace("the full mode for one whose <base> is main,", "");
    let rest = format!(
        " {} ",
        rest.split(|character: char| !(character.is_alphanumeric() || "/@{}".contains(character)))
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    );
    for base in crate::MUTATION_BASES
        .iter()
        .chain(&crate::INTEGRATION_BASES)
    {
        let base = named(base);
        assert!(
            !rest.contains(&format!(" {base} ")),
            "{base} named outside a phrase built from MUTATION_BASES or INTEGRATION_BASES: \
             {rest}"
        );
    }
    assert_eq!(
        words.matches(integration.as_str()).count(),
        3,
        "--native, --light and bless each name the integration bases: {words}"
    );
    assert!(
        words.contains(&format!("at {} with", crate::apt::TREE)),
        "apt-install names its tree: {words}"
    );
}

#[test]
fn says_in_the_usage_how_the_jobs_follow_the_cap_and_the_machine() {
    // The mutation jobs are half the threads (`mutation_jobs`), of the cap when it is set and
    // of the machine when it is not: never a tool's own default.
    for (threads, jobs) in [(1, 1), (2, 1), (6, 3), (7, 3), (10, 5)] {
        assert_eq!(
            crate::mutation_jobs(NonZeroUsize::new(threads).expect("threads")).get(),
            jobs,
            "{threads} threads"
        );
    }
    let words = USAGE.split_whitespace().collect::<Vec<_>>().join(" ");
    // The cap-of-1 total (`jobserver_tasks`' floor) and the jobs at 1 (half of 1, one),
    // said where a user of the variable reads them.
    for said in [
        "a mutation run's builds and tests together (2 under a cap of 1), its jobs half of <n>, \
         at least one",
        "a tool's own threads beyond its share, a compiler's or a linker's, are not counted",
        "unset, the mutation jobs are half the machine's threads and every other tool sizes itself",
    ] {
        assert!(words.contains(said), "{said}: {words}");
    }
}

#[test]
fn names_every_native_part_in_the_usage() {
    // Finding A6-3 of the second deep review of WGSL block 1 (#46): the WGSL part was not in
    // the usage when it was added. xtask's README lists them too, held by review: reading it
    // here would make it test data, every edit of it mutating the whole crate.
    let words = USAGE.split_whitespace().collect::<Vec<_>>().join(" ");
    let (_, native) = words
        .split_once("check --native ")
        .expect("the native check in the usage");
    let (native, _) = native
        .split_once(" list [--full] ")
        .expect("the command after the native check");
    assert!(!crate::NativePart::ALL.is_empty(), "parts to name");
    for part in crate::NativePart::ALL {
        let name = part.name();
        assert!(
            native.contains(&format!("{name}: ")),
            "{name} in the usage: {native}"
        );
    }
}

#[test]
fn names_every_platform_part_in_the_usage() {
    // The review of the fixes of the WGSL proof suite's Windows job (#53 step 2), from its
    // finding W3: an unknown part's hint is the usage, which must name the parts the list of
    // the matrix's does not give.
    let words = USAGE.split_whitespace().collect::<Vec<_>>().join(" ");
    let (_, full) = words
        .split_once("check [--full [--part <part>]")
        .expect("the full check in the usage");
    let (full, _) = full
        .split_once(" check --gates ")
        .expect("the command after the full check");
    assert!(!crate::PLATFORM_PARTS.is_empty(), "parts to name");
    for part in crate::PLATFORM_PARTS {
        let name = part.name();
        assert!(
            full.contains(&format!("--part {name}, a platform part")),
            "{name} in the usage: {full}"
        );
    }
}

/// The usage error of `check` with other arguments than it takes.
const CHECK_USAGE: &str = "`check` takes `--full`, `--part <part>` or both in that order, or one of `--gates`, `--native`, `--light`";

/// The usage error of `list` with other arguments than it takes.
const LIST_USAGE: &str = "`list` takes no argument but `--full`, then `--parts`";

#[test]
fn refuses_usage_errors_in_one_line() {
    for (args, reason) in [
        (vec![], "no command given"),
        (vec!["nope"], "unknown command \"nope\""),
        (vec!["nope", "x"], "unknown command \"nope\""),
        (vec!["check", "x"], CHECK_USAGE),
        (vec!["check", "--full", "x"], CHECK_USAGE),
        (vec!["check", "--part"], CHECK_USAGE),
        (vec!["check", "--part", "rust", "--full"], CHECK_USAGE),
        (vec!["check", "--full", "--part"], CHECK_USAGE),
        (vec!["check", "x", "--part", "rust"], CHECK_USAGE),
        (vec!["check", "--full", "x", "rust"], CHECK_USAGE),
        (vec!["check", "--full", "--part", "rust", "x"], CHECK_USAGE),
        (vec!["check", "--gates", "x"], CHECK_USAGE),
        (vec!["check", "--full", "--gates"], CHECK_USAGE),
        (
            vec!["check", "--full", "--part", "mutation-12"],
            "unknown part \"mutation-12\": neither a part the full check lists nor a platform part",
        ),
        (
            vec!["check", "--full", "--part", "tooling/config"],
            "unknown part \"tooling/config\": neither a part the full check lists nor a platform part",
        ),
        (
            vec!["check", "--part", "mutation-12"],
            "unknown part \"mutation-12\": neither a part the full check lists nor a platform part",
        ),
        (vec!["list", "x"], LIST_USAGE),
        (vec!["list", "--full", "--full"], LIST_USAGE),
        (vec!["list", "--parts"], LIST_USAGE),
        (vec!["list", "x", "--parts"], LIST_USAGE),
        (vec!["list", "--full", "--parts", "x"], LIST_USAGE),
        (
            vec!["bless", "--case-changed", "a", "--spent", "b"],
            "`bless` gives `--spent` itself: the spent record",
        ),
        (
            vec!["bless-benchmarks", "x"],
            "`bless-benchmarks` takes no argument",
        ),
        (vec!["help", "x"], "`help` takes no argument"),
        (vec!["commit-msg"], "`commit-msg` takes one file"),
        (
            vec!["pre-push", "abc"],
            "`pre-push` takes pairs of a commit and the remote ref it updates",
        ),
        (
            vec!["pre-push", "abc", "refs/heads/a", "def"],
            "`pre-push` takes pairs of a commit and the remote ref it updates",
        ),
        (vec!["commit-msg", "a", "b"], "`commit-msg` takes one file"),
    ] {
        let args: Vec<String> = args.into_iter().map(str::to_owned).collect();
        let (mut stdout, mut usage) = (Vec::new(), Vec::new());
        let mut fake = passing();
        assert_eq!(
            run_cli(&args, &mut fake, &mut stdout, &mut usage),
            2,
            "{args:?} is a usage error"
        );
        assert_eq!(
            String::from_utf8(usage).expect("UTF-8"),
            format!("error: {reason} (see: cargo xtask help)\n"),
            "{args:?}: one line on stderr, the reason and where to look"
        );
        assert!(stdout.is_empty(), "{args:?}: nothing on stdout");
        assert!(fake.ran.is_empty(), "{args:?}: nothing runs");
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt as _;
        let mut usage = Vec::new();
        assert_eq!(
            cli(
                &[OsString::from_vec(b"che\xffck".to_vec())],
                &mut passing(),
                &mut Vec::new(),
                &mut usage
            ),
            2,
            "an argument that is not UTF-8 is a usage error, not a panic"
        );
        assert_eq!(
            String::from_utf8(usage).expect("UTF-8"),
            "error: argument is not valid UTF-8: che\u{fffd}ck (see: cargo xtask help)\n",
            "named as well as it can be"
        );
    }
}

#[test]
fn lists_and_runs_the_parts_of_the_full_check() {
    let args =
        |words: &[&str]| -> Vec<String> { words.iter().map(|word| (*word).to_owned()).collect() };
    let mut listed = Vec::new();
    assert_eq!(
        run_cli(
            &args(&["list", "--full", "--parts"]),
            &mut passing(),
            &mut listed,
            &mut Vec::new()
        ),
        0,
        "listed"
    );
    assert_eq!(
        String::from_utf8(listed).expect("UTF-8"),
        format!("{}\n", PART_NAMES.join("\n")),
        "one part per line"
    );
    let mut fake = passing();
    let mut progress = Vec::new();
    assert_eq!(
        run_cli(
            &args(&["check", "--full", "--part", "miri"]),
            &mut fake,
            &mut progress,
            &mut Vec::new()
        ),
        0,
        "the part passes"
    );
    assert!(
        String::from_utf8(progress).expect("UTF-8").ends_with(
            "▶ [5/5] Working tree unchanged by the checks\n  done in 1.5 s\n✔ all 5 checks \
                 passed in 7.5 s\n"
        ),
        "its own steps only"
    );
    let mut failing = passing();
    failing.fail = Some(crate::miri_command().line());
    let mut err = Vec::new();
    let mut shown = Vec::new();
    let code = run_cli(
        &args(&["check", "--full", "--part", "miri"]),
        &mut failing,
        &mut shown,
        &mut err,
    );
    let text = String::from_utf8(shown).expect("UTF-8");
    assert_eq!(code, 1, "the part fails");
    assert!(
        text.contains("▶ [5/5] Working tree unchanged by the checks\n"),
        "every step runs whatever fails, as in the full check: {text}"
    );
    assert_eq!(
        String::from_utf8(err).expect("UTF-8"),
        "error: 1 of 5 checks failed, listed above\n",
        "every failure counted"
    );
}

/// An output whose reader is gone, or that fails another way.
struct Pipe(io::ErrorKind);

impl io::Write for Pipe {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::from(self.0))
    }
    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::from(self.0))
    }
}

#[test]
fn cli_mutates_the_lines_changed_since_a_revision() {
    let mut changed = passing();
    revision_answers(&mut changed);
    let mut out = Vec::new();
    assert_eq!(
        run_cli(
            &[
                "mutants".to_owned(),
                "--changed".to_owned(),
                "dsp/block-2".to_owned()
            ],
            &mut changed,
            &mut out,
            &mut Vec::new()
        ),
        0,
        "the lines changed"
    );
    assert_eq!(
        changed.ran.get(..2),
        Some(
            &[
                format!("capture {}", GIT_DIR.0),
                format!("capture {}", REVISION.0)
            ][..]
        ),
        "the repository found, then the revision resolved, first"
    );
    assert!(
        !changed.ran.contains(&format!("capture {}", MERGE_BASE.0)),
        "never the upstream: {:?}",
        changed.ran
    );
    let run = "cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --workspace --in-diff target/xtask/changes.diff --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored".to_owned();
    let listed = changed
        .ran
        .iter()
        .position(|line| line.ends_with("--list -- -- --include-ignored"));
    let mutated = changed.ran.iter().position(|line| *line == run);
    assert!(
        listed.is_some() && mutated.is_some() && listed < mutated,
        "listed, then mutated in half the threads: {:?}",
        changed.ran
    );
    assert!(
        changed.ran.ends_with(&[
            "read mutants.out/unviable.txt".to_owned(),
            "read mutants.out/unviable-gpu.txt".to_owned(),
            "read mutants.out/unviable-wgsl.txt".to_owned(),
            "read mutants-unviable.txt".to_owned()
        ]),
        "its unviable mutants gated: {:?}",
        changed.ran
    );
    let said = String::from_utf8(out).expect("UTF-8");
    assert!(
        said.contains(
            "  the Rust lines changed since abc1230 feat: the base (merge base of HEAD with \
             dsp/block-2), not widened: 2 mutants to run\n"
        ),
        "the base and the count said before the run: {said}"
    );
}

/// How xtask asks git for the branch's upstream.
const UPSTREAM_NAME: &str = "git rev-parse --abbrev-ref --symbolic-full-name @{upstream}";

#[test]
fn refuses_the_lines_changed_without_a_revision() {
    let upstream = UPSTREAM_NAME;
    let needed = "`--changed` takes the revision the changes are measured from, any revision \
                  git resolves (a commit, a branch, a tag)";
    for (answer, proposed) in [
        (
            Some("origin/dsp/block-2\n"),
            format!(
                "; the branch's upstream (see: cargo xtask mutants --changed {})",
                "origin/dsp/block-2"
            ),
        ),
        (
            None,
            format!(
                "; git names no upstream (`{upstream}` exited with code 1: failed): name where \
                 the work starts"
            ),
        ),
    ] {
        let mut fake = passing();
        if let Some(answer) = answer {
            let _upstream = fake
                .files
                .insert(format!("capture {upstream}"), answer.to_owned());
        }
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            run_cli(
                &["mutants".to_owned(), "--changed".to_owned()],
                &mut fake,
                &mut out,
                &mut err
            ),
            2,
            "{answer:?}: a usage error"
        );
        assert_eq!(
            String::from_utf8(err).expect("UTF-8"),
            format!("error: {needed}{proposed} (see: cargo xtask help)\n"),
            "{answer:?}"
        );
        assert!(out.is_empty(), "{answer:?}: nothing on stdout");
        assert_eq!(
            fake.ran,
            vec![format!("capture {upstream}")],
            "{answer:?}: nothing runs"
        );
    }
}

#[test]
fn refuses_a_revision_git_does_not_resolve() {
    let mut fake = passing();
    let _repository = fake
        .files
        .insert(format!("capture {}", GIT_DIR.0), GIT_DIR.1.to_owned());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        run_cli(
            &[
                "mutants".to_owned(),
                "--changed".to_owned(),
                "nowhere".to_owned()
            ],
            &mut fake,
            &mut out,
            &mut err
        ),
        2,
        "a usage error"
    );
    assert_eq!(
        String::from_utf8(err).expect("UTF-8"),
        "error: \"nowhere\" names no commit git resolves: `git rev-parse --verify --quiet \
         --end-of-options nowhere^{commit}` exited with code 1: failed (see: cargo xtask help)\n",
        "named"
    );
    assert!(out.is_empty(), "nothing on stdout");
    assert_eq!(
        fake.ran,
        vec![
            format!("capture {}", GIT_DIR.0),
            "capture git rev-parse --verify --quiet --end-of-options nowhere^{commit}".to_owned()
        ],
        "nothing more runs"
    );
}

#[test]
fn fails_when_git_cannot_resolve_a_revision() {
    // Git that does not start is a failure of the work, exit 1, never the user's usage
    // error; git that runs on a repository and resolves no commit from the name is a usage
    // error (exit 2, refuses_a_revision_git_does_not_resolve).
    let mut fake = passing();
    let _repository = fake
        .files
        .insert(format!("capture {}", GIT_DIR.0), GIT_DIR.1.to_owned());
    fake.broken =
        Some("git rev-parse --verify --quiet --end-of-options dsp/block-2^{commit}".to_owned());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        run_cli(
            &[
                "mutants".to_owned(),
                "--changed".to_owned(),
                "dsp/block-2".to_owned()
            ],
            &mut fake,
            &mut out,
            &mut err
        ),
        1,
        "a failure"
    );
    assert_eq!(
        String::from_utf8(err).expect("UTF-8"),
        "error: cannot resolve \"dsp/block-2\": cannot run `git rev-parse --verify --quiet \
         --end-of-options dsp/block-2^{commit}`: not found\n",
        "git's own failure, no pointer to the usage"
    );
    assert!(out.is_empty(), "nothing on stdout");
    assert_eq!(fake.ran.len(), 2, "nothing more runs: {:?}", fake.ran);
}

/// Asserts that `revision` refuses, as a usage error, every name that resolves to no commit
/// in `dir`, carrying the exit code and reason of the git this test runs.
fn refuses_each_name_as_the_git_run_does(runner: &mut SystemRunner, dir: &std::path::Path) {
    // git's code and wording of a refusal change between versions (git 2.39 exits 128 with
    // "fatal: no such branch: 'nope'" for `nope@{upstream}`, the git of CI's runner 1 with
    // nothing): what xtask says is read from the git this test runs.
    for name in [
        "nowhere",
        "--all",
        "a.txt",
        "nope@{upstream}",
        "HEAD@{99999}",
    ] {
        let commit = format!("{name}^{{commit}}");
        let (code, reason) = hermetic_git_refusal(
            dir,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &commit,
            ],
        );
        assert!(
            reason.lines().count() <= 1,
            "{name}: git writes at most one line here, its reason: {reason:?}"
        );
        let said = if reason.is_empty() {
            format!("exited with code {code} (no reason written by git)")
        } else {
            format!("exited with code {code}: {reason}")
        };
        assert_eq!(
            super::revision(runner, name),
            Err(Failure {
                summary: format!(
                    "{name:?} names no commit git resolves: `git rev-parse --verify --quiet \
                     --end-of-options {name}^{{commit}}` {said}"
                ),
                details: Vec::new(),
                usage: true,
            }),
            "{name}: refused as a usage error, whatever git exits with, never read as an \
             option, git's reason or its absence said"
        );
    }
}

#[test]
fn tells_a_git_stopped_by_a_signal_from_an_unresolved_revision() {
    // Finding B40 of the fifth catch-up review of xtask and CI: a git rev-parse stopped by a
    // signal was read as git refusing the name, a usage error. Git refuses a name by exiting
    // with a code (1, or 128 by its version: held with real git by
    // `resolves_a_revision_and_proposes_the_upstream_with_real_git`), never by a signal, so
    // a stopped git is a failure of the work.
    let line = "git rev-parse --verify --quiet --end-of-options work^{commit}";
    let mut fake = Fake::default();
    let _repository = fake.files.insert(
        "capture git rev-parse --git-dir".to_owned(),
        ".git\n".to_owned(),
    );
    fake.killed = Some(line.to_owned());
    assert_eq!(
        super::revision(&mut fake, "work"),
        Err(Failure {
            summary: format!("cannot resolve \"work\": `{line}` was stopped by signal 9 (SIGKILL)"),
            details: Vec::new(),
            usage: false,
        })
    );
    let mut err = Vec::new();
    fake.ran.clear();
    assert_eq!(
        run_cli(
            &[
                "mutants".to_owned(),
                "--changed".to_owned(),
                "work".to_owned()
            ],
            &mut fake,
            &mut Vec::new(),
            &mut err
        ),
        1,
        "a failure of the work, not a usage error"
    );
    assert_eq!(
        String::from_utf8(err).expect("UTF-8"),
        format!("error: cannot resolve \"work\": `{line}` was stopped by signal 9 (SIGKILL)\n")
    );
}

#[test]
fn resolves_a_revision_and_proposes_the_upstream_with_real_git() {
    let dir = scratch("revision");
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    std::fs::write(dir.join("a.txt"), "a\n").expect("a file");
    let _add = hermetic_git(&dir, &["add", "."]);
    let _commit = hermetic_git(&dir, &["commit", "--quiet", "-m", "first"]);
    let _tag = hermetic_git(&dir, &["tag", "-a", "v1", "-m", "the first"]);
    let first = hermetic_git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    let _work = hermetic_git(
        &dir,
        &["checkout", "--quiet", "-b", "work", "--track", "main"],
    );
    std::fs::write(dir.join("a.txt"), "b\n").expect("a change");
    let _second = hermetic_git(&dir, &["commit", "--quiet", "-am", "second"]);
    let mut runner = system(dir.path());
    let first_short = first.get(..8).expect("a full hash");
    for name in ["main", "v1", first_short, "work~1"] {
        assert_eq!(
            super::revision(&mut runner, name),
            Ok(crate::Revision {
                name: name.to_owned(),
                commit: first.clone()
            }),
            "{name}: a branch, an annotated tag, a short hash, an expression"
        );
    }
    refuses_each_name_as_the_git_run_does(&mut runner, &dir);
    let proposed = super::no_revision(&mut runner);
    assert_eq!(
        proposed,
        "`--changed` takes the revision the changes are measured from, any revision git \
         resolves (a commit, a branch, a tag); the branch's upstream (see: cargo xtask mutants --changed main)",
        "the upstream proposed, a local branch here"
    );
    // The hint is a command: followed in that state, it names the lines changed since the
    // upstream's commit.
    let command = proposed
        .split_once(concat!("(see", ": "))
        .and_then(|(_, hint)| hint.strip_suffix(')'))
        .and_then(|command| command.strip_prefix("cargo xtask "))
        .expect("a command of xtask");
    let args: Vec<OsString> = command.split(' ').map(OsString::from).collect();
    assert_eq!(
        super::task(&args, &mut runner),
        Ok(super::Task::Mutants(crate::Target::ChangedLines(
            crate::Revision {
                name: "main".to_owned(),
                commit: first.clone()
            }
        ))),
        "the hint followed"
    );
    let _detached = hermetic_git(&dir, &["checkout", "--quiet", "--detach"]);
    assert_eq!(
        super::no_revision(&mut runner),
        "`--changed` takes the revision the changes are measured from, any revision git \
         resolves (a commit, a branch, a tag); git names no upstream (`git rev-parse \
         --abbrev-ref --symbolic-full-name @{upstream}` exited with code 128: fatal: HEAD \
         does not point to a branch): name where the work starts",
        "no upstream to propose, and git's reason"
    );
    let outside = scratch("no-repository");
    let mut nowhere = system(outside.path());
    assert!(
        super::revision(&mut nowhere, "main").is_err_and(|failure| !failure.usage
            && failure.summary.starts_with(
                "cannot resolve \"main\": `git rev-parse --git-dir` exited with code 128: \
                 fatal: not a git repository"
            )),
        "outside a repository: a failure of the work, git's reason kept"
    );
}

#[test]
fn runs_the_static_gates_whatever_fails() {
    let gates = crate::gates_steps();
    let mut fake = passing();
    fake.broken = Some("pnpm licenses list --json --recursive".to_owned());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        run_cli(
            &["check".to_owned(), "--gates".to_owned()],
            &mut fake,
            &mut out,
            &mut err
        ),
        1,
        "a gate fails"
    );
    assert_eq!(
        String::from_utf8(err).expect("UTF-8"),
        format!("error: 1 of {} checks failed, listed above\n", gates.len()),
        "counted"
    );
    let said = String::from_utf8(out).expect("UTF-8");
    assert!(
        said.contains(
            "JavaScript licenses: cannot list licenses: cannot run `pnpm licenses list --json \
             --recursive`: not found"
        ) && said.contains(&format!(
            "▶ [{n}/{n}] Rust unviable mutants of the changed lines reviewed, each built, none \
             tested\n",
            n = gates.len()
        )),
        "the failure said, and the gates after it run: {said}"
    );
    assert!(
        !fake.ran.iter().any(|line| (line.starts_with("cargo test")
            && !line.contains(" --no-run "))
            || (line.starts_with("cargo mutants")
                && !line.ends_with(" --list --workspace")
                && *line != crate::steps::changes_check_command(crate::tests::FAKE_JOBS).line())
            || line.starts_with("pnpm run")),
        "no test run (the loaded-files gate only builds them), no mutant tested (the review of \
         unviable mutants only lists them, the changed lines' only builds them), no package \
         check: {:?}",
        fake.ran
    );
    let mut listed = Vec::new();
    assert_eq!(
        run_cli(
            &["check".to_owned(), "--gates".to_owned()],
            &mut passing(),
            &mut listed,
            &mut Vec::new()
        ),
        0,
        "the gates pass"
    );
}

#[test]
fn prints_the_problems_of_merged_gates_before_the_lines_that_say_they_are_listed_above() {
    let merged = crate::steps::all_of([
        crate::steps::verdict("a", vec!["the one".to_owned()]),
        crate::steps::verdict("b", vec!["first".to_owned(), "second".to_owned()]),
    ]);
    let failure = merged.expect_err("two gates fail");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(super::report(&failure, &mut out, &mut err), 1, "a failure");
    assert_eq!(
        String::from_utf8(out).expect("UTF-8"),
        "a: the one\nfirst\nsecond\nb: 2 problems, listed above\n",
        "each gate's problems, then its summary, which says they are above it"
    );
    assert_eq!(
        String::from_utf8(err).expect("UTF-8"),
        "error: 2 gates failed, listed above\n",
        "the gates of one step counted as gates"
    );
}

#[test]
fn reads_every_form_of_check_its_synopsis_allows_and_no_other() {
    // The synopsis of `check` in the usage's first line, and the forms it allows, each with
    // the task it reads: `--part` alone or after `--full`, `--gates`, `--native` and
    // `--light` only instead of them.
    let synopsis = "check [--full [--part <part>]|--part <part>|--gates|--native|--light]";
    assert!(
        USAGE
            .lines()
            .next()
            .is_some_and(|first| first.contains(&format!("<{synopsis}|"))),
        "the usage's synopsis: {USAGE}"
    );
    let rust = crate::parts::full_parts()
        .into_iter()
        .find(|part| part.name() == "rust")
        .expect("the Rust part");
    for (form, read) in [
        (&["check"][..], super::Task::Check(false)),
        (&["check", "--full"], super::Task::Check(true)),
        (
            &["check", "--full", "--part", "rust"],
            super::Task::CheckPart(rust, true),
        ),
        (
            &["check", "--full", "--part", "windows"],
            super::Task::CheckPart(crate::Part::Windows, true),
        ),
        (
            &["check", "--part", "rust"],
            super::Task::CheckPart(rust, false),
        ),
        (
            &["check", "--part", "windows"],
            super::Task::CheckPart(crate::Part::Windows, false),
        ),
        (&["check", "--gates"], super::Task::CheckGates),
        (&["check", "--native"], super::Task::CheckNative),
        (&["check", "--light"], super::Task::CheckLight),
    ] {
        let args: Vec<OsString> = form.iter().map(OsString::from).collect();
        assert_eq!(
            super::task(&args, &mut passing()),
            Ok(read),
            "{form:?}, a form the synopsis allows"
        );
    }
    for form in [
        &["check", "--full", "--gates"][..],
        &["check", "--gates", "--full"],
        &["check", "--full", "--part", "rust", "--gates"],
        &["check", "--native", "--full"],
        &["check", "--gates", "--native"],
        &["check", "--native", "x"],
        &["check", "--light", "--full"],
        &["check", "--light", "x"],
    ] {
        let args: Vec<OsString> = form.iter().map(OsString::from).collect();
        assert_eq!(
            super::task(&args, &mut passing())
                .map_err(|failure| format!("{} {}", failure.usage, failure.summary)),
            Err(format!("true {CHECK_USAGE}")),
            "{form:?}, a form it does not allow"
        );
    }
    // The single-flag forms of `check` on the usage's first line, each read by the parser
    // and each its own entry of the left column.
    let first = USAGE.lines().next().expect("a first line");
    let forms: Vec<&str> = first
        .split_once("check [")
        .and_then(|(_, rest)| rest.split_once("]|list"))
        .map(|(forms, _)| {
            forms
                .split('|')
                .filter(|form| !form.contains(' '))
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(forms, ["--gates", "--native", "--light"], "{first}");
    for form in forms {
        let args = ["check", form].map(OsString::from);
        assert!(
            super::task(&args, &mut passing()).is_ok(),
            "`check {form}` read by the parser"
        );
        assert!(
            USAGE.contains(&format!("\n  check {form} ")),
            "`check {form}` its own entry of the left column: {USAGE}"
        );
    }
}

#[test]
fn runs_the_native_parts_the_changes_since_the_integration_branch_reach() {
    let mut fake = crate::tests::native_fake(&["crates/visual-gpu/src/lib.rs"]);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        run_cli(
            &["check".to_owned(), "--native".to_owned()],
            &mut fake,
            &mut out,
            &mut err
        ),
        0,
        "the GPU part passes"
    );
    assert_eq!(String::from_utf8(err).expect("UTF-8"), "", "no error");
    let said = String::from_utf8(out).expect("UTF-8");
    // The parts said in order, then the GPU part's eight steps (its six, framed by the
    // tree recorded and unchanged), 1.5 s each by the fake's clock.
    let (base, head) = (INTEGRATION_BASE.1.trim(), "c".repeat(40));
    assert!(
        said.contains(&format!(
            "  the changes of {head} since {base} (merge base with origin/dev), on aarch64-apple-darwin\n  no change \
             reaches the Rust tests part: not run\n  no change reaches the audio part: not run\n  \
             no change reaches the visual part: not run\n  no change reaches the WGSL part: not \
             run\n  crates/visual-gpu/src/lib.rs changed: the GPU part runs\n▶ [1/8] "
        )) && said.ends_with("✔ all 8 checks passed in 12.0 s\n"),
        "the parts said, then the GPU part's steps run: {said}"
    );
    let ran = |line: &str| fake.ran.iter().any(|ran| ran == line);
    assert!(
        ran(&crate::apart_mutants_command(crate::ApartWorkspace::Gpu).line())
            && !ran("cargo test --workspace --locked -- --include-ignored"),
        "the GPU workspace's mutants, not the root's tests: {:?}",
        fake.ran
    );
}

#[test]
fn refuses_to_run_the_native_check_on_uncommitted_changes() {
    let mut fake = crate::tests::native_fake(&["crates/fpenv/src/lib.rs"]);
    let _replaced = fake.files.insert(
        "capture git status --porcelain --untracked-files=all --ignore-submodules=none".to_owned(),
        " M crates/fpenv/src/lib.rs\n".to_owned(),
    );
    let mut err = Vec::new();
    assert_eq!(
        run_cli(
            &["check".to_owned(), "--native".to_owned()],
            &mut fake,
            &mut Vec::new(),
            &mut err
        ),
        1,
        "refused"
    );
    assert_eq!(
        String::from_utf8(err).expect("UTF-8"),
        "error: the native check cannot run: the working tree has changes not committed, which \
         the check would include: \
         M crates/fpenv/src/lib.rs\n",
        "what to commit first"
    );
    assert!(
        !fake.ran.iter().any(|line| line.starts_with("cargo test")),
        "nothing run: {:?}",
        fake.ran
    );
}

#[test]
fn refuses_the_native_check_off_its_host_before_any_work() {
    // Choice 8 of the fifth catch-up review of xtask and CI (decided on
    // 2026-12-10): the native check proves what CI's x86_64 Linux runner cannot, on the
    // maintainer's Mac, so another host is a usage error, said after the opening gates (the
    // preflight every command starting tools runs first, and the check that no mutant is left
    // in place), before any other read.
    for host in [
        "x86_64-unknown-linux-gnu",
        "x86_64-apple-darwin",
        "aarch64-unknown-linux-gnu",
    ] {
        let mut fake = crate::tests::native_fake(&["crates/fpenv/src/lib.rs"]);
        let _host = fake.files.insert(
            format!("capture {}", crate::tests::HOST.0),
            crate::tests::HOST
                .1
                .replace("host: aarch64-apple-darwin", &format!("host: {host}")),
        );
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            run_cli(
                &["check".to_owned(), "--native".to_owned()],
                &mut fake,
                &mut out,
                &mut err
            ),
            2,
            "{host}"
        );
        assert_eq!(
            (
                String::from_utf8(out).expect("UTF-8"),
                String::from_utf8(err).expect("UTF-8")
            ),
            (
                "▶ [1/2] Tools and platform\n  done in 1.5 s\n▶ [2/2] No mutant left in place \
                 in the GPU workspace\n  done in 1.5 s\n✔ all 2 checks passed in 3.0 s\n"
                    .to_owned(),
                format!(
                    "error: the native check runs on aarch64-apple-darwin, the host CI cannot \
                     run, not on {host} (see: cargo xtask help)\n"
                )
            ),
            "{host}"
        );
        assert_eq!(
            fake.ran.last().map(String::as_str),
            Some("capture rustc -vV"),
            "{host}: nothing after the host read: {:?}",
            fake.ran
        );
    }
}

#[test]
fn escapes_and_bounds_the_host_it_refuses() {
    // The host
    // rustc names is untrusted text, read where the proof record's tests alone tried its
    // edges. Refused, it is escaped and the line bounded (`spec/safe-message-vectors.json`:
    // 1,000 characters, the last one cut marked `…`), the hint after the bound.
    let opening = "the native check runs on aarch64-apple-darwin, the host CI cannot run, not on ";
    let long = "x".repeat(2_000);
    let kept = 999 - opening.chars().count();
    // The line at the bound, 1,000 characters, is shown whole; one more is cut.
    let (at_bound, past) = ("x".repeat(kept + 1), "x".repeat(kept + 2));
    for (host, shown) in [
        ("x86\u{1b}[2J-linux", "x86\\u{1b}[2J-linux".to_owned()),
        (long.as_str(), format!("{}…", "x".repeat(kept))),
        (at_bound.as_str(), at_bound.clone()),
        (past.as_str(), format!("{}…", "x".repeat(kept))),
    ] {
        let mut fake = crate::tests::native_fake(&["crates/fpenv/src/lib.rs"]);
        let _host = fake.files.insert(
            format!("capture {}", crate::tests::HOST.0),
            crate::tests::HOST
                .1
                .replace("host: aarch64-apple-darwin", &format!("host: {host}")),
        );
        let mut err = Vec::new();
        assert_eq!(
            run_cli(
                &["check".to_owned(), "--native".to_owned()],
                &mut fake,
                &mut Vec::new(),
                &mut err
            ),
            2
        );
        assert_eq!(
            String::from_utf8(err).expect("UTF-8"),
            format!("error: {opening}{shown} (see: cargo xtask help)\n"),
            "{host}"
        );
    }
}

#[test]
fn says_when_no_native_part_is_reached() {
    let mut fake = crate::tests::native_fake(&["README.md"]);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        run_cli(
            &["check".to_owned(), "--native".to_owned()],
            &mut fake,
            &mut out,
            &mut err
        ),
        0,
        "nothing to check"
    );
    assert_eq!(String::from_utf8(err).expect("UTF-8"), "", "no error");
    let (base, head) = (INTEGRATION_BASE.1.trim(), "c".repeat(40));
    assert_eq!(
        String::from_utf8(out).expect("UTF-8"),
        format!(
            "▶ [1/2] Tools and platform\n  done in 1.5 s\n▶ [2/2] No mutant left in place in the \
             GPU workspace\n  done in 1.5 s\n✔ all 2 checks passed in 3.0 s\n  the changes of \
             {head} since {base} (merge base with origin/dev), on aarch64-apple-darwin\n  no change reaches the Rust \
             tests part: not run\n  no change reaches the audio part: not run\n  no change \
             reaches the visual part: not run\n  no change reaches the WGSL part: not run\n  no \
             change reaches the GPU part: not run\n✔ no \
             change since the merge base reaches a native part: \
             nothing to check on this machine\n"
        ),
        "the opening gates, the commit and its base, each part not run, and nothing checked \
         here: no framing step run for no part"
    );
}

#[test]
fn fails_the_native_check_at_its_first_failing_step() {
    let tests = "cargo test --workspace --locked -- --include-ignored";
    let mut fake = crate::tests::native_fake(&["crates/fpenv/src/lib.rs"]);
    fake.fail = Some(tests.to_owned());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        run_cli(
            &["check".to_owned(), "--native".to_owned()],
            &mut fake,
            &mut out,
            &mut err
        ),
        1,
        "the root workspace's tests fail"
    );
    assert_eq!(
        String::from_utf8(err).expect("UTF-8"),
        format!("error: Rust tests: `{tests}` exited with code 3\n"),
        "the step named"
    );
    assert!(
        !fake
            .ran
            .iter()
            .any(|line| line.contains(" check conformance")),
        "stopped there: {:?}",
        fake.ran
    );
    let mut unread = crate::tests::native_fake(&[]);
    crate::tests::with_integration_refs(&mut unread, &[]);
    let mut said = Vec::new();
    assert_eq!(
        run_cli(
            &["check".to_owned(), "--native".to_owned()],
            &mut unread,
            &mut Vec::new(),
            &mut said
        ),
        1,
        "no base"
    );
    assert_eq!(
        String::from_utf8(said).expect("UTF-8"),
        "error: no merge base with origin/dev, origin/main or main to read the changes of the \
         native check from (fetch or create one of them)\n",
        "said"
    );
}

#[test]
fn stops_each_command_at_whichever_call_fails() {
    // The harness of the whole checks, over the steps of `cargo xtask mutants` (a crate, a
    // file, the GPU workspace's crate, a TypeScript package) and of `cargo xtask bless`, its
    // child writing on both streams.
    let jobs = crate::tests::FAKE_JOBS;
    let mut unnamed = Vec::new();
    for target in [
        "audio-core",
        "crates/audio-core/src/math.rs",
        "visual-gpu",
        "apps/roadmap",
    ] {
        let steps = crate::mutants_steps(&crate::mutation_target(target).expect("a target"), jobs);
        unnamed.extend(crate::tests::unrefused(target, &steps, &passing));
    }
    let bless = [bless_step(&[])];
    let writing = || {
        let mut fake = blessing();
        drop(fake.files.insert(RECORD_AT_BASE.to_owned(), String::new()));
        drop(
            fake.files
                .insert(format!("stdout {BLESS_RAN}"), "CHANGED a\n".to_owned()),
        );
        drop(
            fake.files
                .insert(format!("stderr {BLESS_RAN}"), "1 changed\n".to_owned()),
        );
        fake
    };
    unnamed.extend(crate::tests::unrefused("bless", &bless, &writing));
    assert_eq!(
        unnamed,
        Vec::<String>::new(),
        "each broken call refused or said"
    );
}

#[test]
fn mutates_a_crate_or_a_file_of_a_workspace_in_copies_alone() {
    use crate::{Action, ApartWorkspace, Target};
    let krate = |name: &str| {
        *crate::RUST_CRATES
            .iter()
            .find(|krate| krate.name == name)
            .expect("a crate")
    };
    // Finding A6-5 of the second deep review of WGSL block 1 (#46): a file of wgsl-test
    // mutated the whole WGSL tools workspace, about 480 mutants for one file.
    let mutation = |target: &Target| -> Vec<(String, Action)> {
        crate::mutants_steps(target, NonZeroUsize::MIN)
            .into_iter()
            .filter(|step| matches!(step.action, Action::ApartMutants(..)))
            .map(|step| (step.name, step.action))
            .collect()
    };
    let scoped = |scope: &[&str]| {
        Action::ApartMutants(
            ApartWorkspace::Wgsl,
            scope.iter().map(|&arg| arg.to_owned()).collect(),
        )
    };
    let file = "tooling/wgsl/wgsl-test/src/depth.rs";
    assert_eq!(
        mutation(&Target::RustFile {
            krate: krate("wgsl-test"),
            path: file.to_owned()
        }),
        vec![(
            format!("Rust mutation testing of {file} (WGSL tools workspace)"),
            scoped(&["--package", "wgsl-test", "--file", "wgsl-test/src/depth.rs"])
        )],
        "a file of the WGSL tools, alone, its path from their workspace's root"
    );
    assert_eq!(
        mutation(&Target::Crate(krate("wgsl-test"))),
        vec![(
            "Rust mutation testing of wgsl-test (WGSL tools workspace)".to_owned(),
            scoped(&["--package", "wgsl-test"])
        )],
        "a crate of the WGSL tools, alone"
    );
    for target in [
        Target::RustFile {
            krate: krate("visual-gpu"),
            path: "crates/visual-gpu/src/lib.rs".to_owned(),
        },
        Target::Crate(krate("visual-gpu")),
    ] {
        let what = target.file().unwrap_or_else(|| "visual-gpu".to_owned());
        assert_eq!(
            mutation(&target),
            vec![(
                format!("Rust mutation testing of {what}: every mutant (GPU workspace)"),
                Action::ApartMutants(ApartWorkspace::Gpu, Vec::new())
            )],
            "{what}: the GPU workspace, mutated in place, whole"
        );
    }
    let whole = crate::apart_mutants_command(ApartWorkspace::Wgsl).line();
    let (before, after) = whole
        .split_once(" -- -- ")
        .expect("the test runner's arguments after the separators");
    assert_eq!(
        crate::scoped_apart_mutants_command(
            ApartWorkspace::Wgsl,
            &["--package".to_owned(), "wgsl-test".to_owned()]
        )
        .line(),
        format!("{before} --package wgsl-test -- -- {after}"),
        "the scope after the workspace's manifest, before the test runner's arguments"
    );
}

#[test]
fn says_that_mutants_changed_mutates_a_changed_workspace_apart_whole() {
    // Finding C4b-25 of the fourth deep review of the WGSL proof suite: the usage said the changed
    // lines only, not widened, where a workspace apart that changed is mutated whole, as the run
    // itself says once started.
    let usage = USAGE.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        usage.contains(
            "--changed <revision>: the root's Rust lines changed since the merge base of HEAD \
             with <revision> (a commit, branch or tag), not widened, and every mutant of a \
             workspace apart any file of which changed;"
        ),
        "{usage}"
    );
}

/// Every mutation run of a command starts behind the gate refusing a mutant a killed run left
/// in place (`Action::MutantLeftGate`): the GPU workspace's in-place builds of the changed
/// lines, which `cargo xtask check --gates` and the light check run, and every run the
/// default and full checks start, so that none reads a source mutated by an earlier one.
#[test]
fn starts_every_mutation_run_behind_the_gate_of_a_mutant_left() {
    let behind = |steps: &[Step], case: &str| {
        let gate = steps
            .iter()
            .position(|step| step.action == Action::MutantLeftGate);
        let runs: Vec<usize> = steps
            .iter()
            .enumerate()
            .filter(|(_, step)| step.action.starts_cargo_mutants())
            .map(|(index, _)| index)
            .collect();
        assert!(!runs.is_empty(), "{case}: a mutation run");
        assert!(
            gate.is_some_and(|gate| runs.iter().all(|&run| gate < run)),
            "{case}: the gate at {gate:?}, the runs at {runs:?}"
        );
    };
    let gates = crate::gates_steps();
    assert!(
        gates
            .iter()
            .any(|step| step.action == Action::UnviableOfChangedLines),
        "the changed lines' builds among the gates"
    );
    behind(&gates, "cargo xtask check --gates");
    behind(
        &[
            cli::light_opening(),
            crate::light::light_steps(&alloc::collections::BTreeSet::new(), &[], false),
        ]
        .concat(),
        "the light check",
    );
    let jobs = NonZeroUsize::MIN;
    behind(
        &check_steps(crate::Mode::Changes { jobs }),
        "the default check",
    );
    behind(&check_steps(crate::Mode::Full { jobs }), "the full check");
}
