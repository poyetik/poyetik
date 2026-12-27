//! Tests of the parts of the full check that CI runs as parallel jobs, and the gate that proves
//! they cover it.

use crate::tests::{
    FAKE_JOBS, Fake, PART_NAMES, added_package_steps, added_packages, command_lines, failed,
    parts_refused, visual_steps,
};
use crate::{
    Action, Cmd, Dir, Extent, Failure, Mode, Step, UNVIABLE_REVIEWED, check_steps, run_steps,
};

/// The steps of the part named `name` of the full check, with the fake's jobs.
fn part_named(name: &str) -> Vec<Step> {
    let part = crate::full_parts()
        .into_iter()
        .find(|part| part.name() == name)
        .expect("a part of that name");
    crate::part_steps(part, Mode::Full { jobs: FAKE_JOBS })
}

/// Every part of the full check, named, with its steps.
fn every_part() -> Vec<(String, Vec<Step>)> {
    PART_NAMES
        .iter()
        .map(|name| ((*name).to_owned(), part_named(name)))
        .collect()
}

/// The steps of the full check, with the fake's jobs.
fn full_check() -> Vec<Step> {
    check_steps(Mode::Full { jobs: FAKE_JOBS })
}

#[test]
fn splits_the_full_check_into_named_parts() {
    assert_eq!(crate::MUTATION_SHARDS, 12, "twelve mutation shards");
    assert_eq!(
        crate::full_parts()
            .into_iter()
            .map(crate::Part::name)
            .collect::<Vec<_>>(),
        PART_NAMES,
        "the parts, in order, the final one last"
    );
    assert_eq!(
        crate::Shard::all()
            .map(crate::Shard::index)
            .collect::<Vec<_>>(),
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
        "every shard, as cargo-mutants counts them"
    );
    for name in PART_NAMES {
        let steps = part_named(name);
        let names: Vec<&str> = steps.iter().map(|step| step.name.as_str()).collect();
        assert_eq!(
            names.get(..3),
            Some(
                &[
                    "Tools and platform",
                    "No mutant left in place in the GPU workspace",
                    "Working tree recorded"
                ][..]
            ),
            "{name}: the tools, the sources and the tree first"
        );
        assert_eq!(
            names.last(),
            Some(&"Working tree unchanged by the checks"),
            "{name}: the tree checked last"
        );
    }
}

/// The lines of a part with no GPU driver whose preflight requires `tools`: its preflight,
/// the search for a mutant left in place and the tree recorded, then `inner`, then the tree
/// unchanged.
fn frame(tools: &str, inner: &[&str]) -> Vec<String> {
    let mut all = vec![
        format!("preflight, no GPU driver ({tools})"),
        "mutant left gate".to_owned(),
        "tree recorded".to_owned(),
    ];
    all.extend(inner.iter().map(|line| (*line).to_owned()));
    all.push("tree unchanged".to_owned());
    all
}

#[test]
fn runs_each_part_of_the_full_check_as_its_own_job() {
    let lines = |name: &str| command_lines(&part_named(name));
    assert_eq!(
        lines("mutation-3"),
        frame(
            "Git Grep Cargo Mutants Nextest Prlimit Rustc",
            &[
                "fresh mutants.out",
                "Root: cargo mutants --no-config --output=. --cap-lints=true --gitignore=true --cargo-arg=--locked --cargo-arg=--config=profile.test.debug=false --cargo-arg=--config=target.'cfg(target_os = \"linux\")'.runner=[\"prlimit\", \"--as=4294967296\"] --test-tool=nextest --cargo-test-arg=--max-fail=1:immediate --cargo-test-arg=--no-tests=warn --workspace --shard 3/12 --sharding=round-robin --jobs 3 --timeout-multiplier 15 --minimum-test-timeout 60 -- -- --include-ignored",
            ]
        ),
        "one shard of the mutants, round-robin"
    );
    assert_eq!(
        part_named("mutation-3")
            .get(4)
            .map(|step| step.name.as_str()),
        Some("Rust mutation testing (shard 3/12)"),
        "named after its shard"
    );
    assert_eq!(
        lines("final"),
        frame(
            "Git Grep",
            &[
                "unviable gate over mutants.out/shards/unviable-mutation-0/unviable.txt mutants.out/shards/unviable-mutation-1/unviable.txt mutants.out/shards/unviable-mutation-2/unviable.txt mutants.out/shards/unviable-mutation-3/unviable.txt mutants.out/shards/unviable-mutation-4/unviable.txt mutants.out/shards/unviable-mutation-5/unviable.txt mutants.out/shards/unviable-mutation-6/unviable.txt mutants.out/shards/unviable-mutation-7/unviable.txt mutants.out/shards/unviable-mutation-8/unviable.txt mutants.out/shards/unviable-mutation-9/unviable.txt mutants.out/shards/unviable-mutation-10/unviable.txt mutants.out/shards/unviable-mutation-11/unviable.txt mutants.out/shards/unviable-mutation-visual/unviable-gpu.txt mutants.out/shards/unviable-mutation-wgsl-0/unviable-wgsl.txt mutants.out/shards/unviable-mutation-wgsl-1/unviable-wgsl.txt mutants.out/shards/unviable-mutation-wgsl-2/unviable-wgsl.txt mutants.out/shards/unviable-mutation-wgsl-3/unviable-wgsl.txt",
                "typescript reports gate of tooling/oracle over mutants.out/shards/stryker-tooling-oracle-mutation-0/mutation.json mutants.out/shards/stryker-tooling-oracle-mutation-1/mutation.json",
                "typescript scope gate of tooling/oracle over mutants.out/shards/stryker-tooling-oracle-mutation-0/mutation.json mutants.out/shards/stryker-tooling-oracle-mutation-1/mutation.json",
            ]
        ),
        "the unviable mutants of every shard, then each workspace apart's, then the oracle's \
         reports over its halves"
    );
    assert_eq!(
        lines("miri"),
        frame(
            "Git Grep Cargo Nightly Miri Rustc",
            &[&format!(
                "Root: cargo +nightly-2026-11-01 {} test --package visual-wasm --package alloc-counter --package audio-wasm --package web-page --locked -- --include-ignored",
                "miri"
            )]
        ),
        "Miri alone"
    );
    assert_eq!(
        lines("tooling-oracle").get(3..8).map(<[String]>::to_vec),
        Some(
            [
                "fresh target/conformance target/visual-conformance",
                "Root: cargo run --package audio-cli --locked --quiet -- export conformance target/conformance",
                "Root: cargo run --release --package visual-cli --locked --quiet -- export conformance/visual target/visual-conformance",
                "Root: cargo build --package visual-cli --locked --quiet",
                "Root: pnpm install --frozen-lockfile",
            ]
            .map(str::to_owned)
            .to_vec()
        ),
        "the oracle on the exported conformance files and images"
    );
    assert_eq!(
        lines("tooling-config").len(),
        4 + 6 + 3,
        "the frame, the JavaScript preparation (and no other) and the package's six steps: its \
         three scripts, its Stryker run and its two gates"
    );
    let gates = lines("gates");
    assert!(
        gates.contains(&"parts gate".to_owned())
            && gates.contains(&"workflow gate".to_owned())
            && gates.contains(&"Root: pnpm install --frozen-lockfile".to_owned())
            && !gates.iter().any(|line| line.contains("export conformance")),
        "the gates, with the JavaScript dependencies their license gate reads"
    );
    assert_eq!(
        crate::preparation_steps(),
        [
            "Tools and platform",
            "No mutant left in place in the GPU workspace",
            "Working tree recorded",
            "Fresh Rust mutation report",
            "Fresh conformance export directories",
            "Conformance export (native WAV files)",
            "Visual conformance export (the images of every visual case)",
            "Build of visual-cli unoptimized, for the oracle's differential test",
            "JavaScript dependencies",
            "Fresh TypeScript report directories",
            "Fresh TypeScript build outputs",
            "Build of bindings/audio-wasm, for the packages that use it",
            "Build of bindings/visual-wasm, for the packages that use it",
            "Build of bindings/web-page, for the packages that use it",
            "Working tree unchanged by the checks",
        ]
        .map(str::to_owned)
        .to_vec(),
        "only preparation runs in several parts, never a proof"
    );
}

#[test]
fn requires_a_gpu_driver_only_of_the_parts_that_run_gpu_code() {
    let mut requiring = Vec::new();
    for name in PART_NAMES {
        let steps = part_named(name);
        let runs = steps.iter().any(|step| step.action.runs_gpu_code());
        let preflights: Vec<&Action> = steps
            .iter()
            .map(|step| &step.action)
            .filter(|action| matches!(action, Action::Preflight(.., crate::MutationRun::Absent)))
            .collect();
        let driver = if runs {
            crate::GpuDriver::Required
        } else {
            crate::GpuDriver::Unneeded
        };
        assert_eq!(
            preflights
                .iter()
                .map(|action| {
                    if let Action::Preflight(preflight, _) = action {
                        Some((preflight.driver(), preflight.windows()))
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>(),
            [Some((driver, crate::Windows::Refused))],
            "{name}: one preflight, requiring a driver exactly when a step runs GPU code"
        );
        if runs {
            requiring.push(name);
        }
    }
    assert_eq!(
        requiring,
        [
            "rust",
            "coverage",
            "mutation-visual",
            "mutation-wgsl-0",
            "mutation-wgsl-1",
            "mutation-wgsl-2",
            "mutation-wgsl-3",
            "fuzz"
        ],
        "the GPU workspace's tests, benchmark and doc tests, its coverage, its mutants and the \
         WGSL tools' (parts of their own, no shard of the root's), and the fuzzing of the \
         WGSL tools' kernels"
    );
    assert_eq!(
        crate::parts_gate(
            &full_check(),
            &every_part(),
            &[],
            &crate::preparation_steps()
        ),
        Ok(()),
        "a part's preflight stands for the full check's, whatever driver it requires"
    );
}

#[test]
fn builds_what_the_playground_reads_for_its_part() {
    assert_eq!(
        command_lines(&part_named("apps-playground")),
        frame(
            "Git Grep Node Pnpm",
            &[
                "Root: pnpm install --frozen-lockfile",
                "fresh tooling/config/coverage tooling/config/reports/mutation tooling/oracle/coverage tooling/oracle/reports/mutation tooling/wasm-build/coverage tooling/wasm-build/reports/mutation bindings/audio-wasm/coverage bindings/audio-wasm/reports/mutation bindings/visual-wasm/coverage bindings/visual-wasm/reports/mutation bindings/web-page/coverage bindings/web-page/reports/mutation apps/playground/coverage apps/playground/reports/mutation apps/roadmap/coverage apps/roadmap/reports/mutation",
                "fresh bindings/audio-wasm/dist bindings/visual-wasm/dist bindings/web-page/dist",
                "Package(\"bindings/audio-wasm\"): pnpm run build",
                "Package(\"bindings/visual-wasm\"): pnpm run build",
                "Package(\"bindings/web-page\"): pnpm run build",
                "Package(\"apps/playground\"): pnpm run typecheck",
                "Package(\"apps/playground\"): pnpm run lint",
                "Package(\"apps/playground\"): pnpm run test",
                "Package(\"apps/playground\"): pnpm run test:allocation",
                "Package(\"apps/playground\"): pnpm run build",
                "Package(\"apps/playground\"): pnpm run test:e2e",
                "Package(\"apps/playground\"): pnpm exec stryker run stryker.config.json --incremental --incrementalFile reports/stryker-incremental.json --force",
                "typescript reports gate of apps/playground",
                "typescript scope gate of apps/playground",
            ]
        ),
        "the playground on the builds of the engine, the visual library and the page \
         module, the visual library's first, without their checks"
    );
}

#[test]
fn builds_the_visual_library_for_the_page_module_s_part() {
    let lines = |name: &str| command_lines(&part_named(name));
    assert_eq!(
        lines("bindings-web-page").get(6..8).map(<[String]>::to_vec),
        Some(
            [
                "Package(\"bindings/visual-wasm\"): pnpm run build",
                "Package(\"bindings/web-page\"): pnpm run build",
            ]
            .map(str::to_owned)
            .to_vec()
        ),
        "the page module on the visual library's build, without its checks, then its own"
    );
}

#[test]
fn the_parts_run_every_step_of_the_full_check_once() {
    let preparation = crate::preparation_steps();
    assert_eq!(
        crate::parts_gate(&full_check(), &every_part(), &[], &preparation),
        Ok(()),
        "the real parts"
    );
    let mut steps_run = 0;
    for (_, steps) in every_part() {
        steps_run += steps.len();
    }
    assert_eq!(
        steps_run,
        (28 + added_packages()) * 4
            + (129 + visual_steps() + added_package_steps() - 4 - 8 - 2)
            // The unoptimized build of visual-cli for the oracle's differential test.
            + 1
            + 12 * 2
            + 1
            + 1
            + 3
            + (6 + added_packages()) * 3
            + crate::PACKAGES
                .iter()
                .flat_map(|package| package.needs)
                .filter(|setup| matches!(setup, crate::Setup::Build(_)))
                .count()
            + 9
            + 2
            + 1
            + 2
            + ORACLE.mutation_halves.len() * (4 + 3 + 4)
            + 1
            + 1
            + 11
            // Its mutation testing in each of its four shards, one step a shard.
            + 3
            + 3
            + 3
            + 4,
        "each part's frame (four steps); every other step of the 128 (more with the visual \
         library's) once, but the eight preparations (and each build prepared for the packages \
         beyond the engine's, a step and a preparation both), the mutation run and its unviable \
         gate; in each of the twelve shards, the report emptied and the shard's run; the report \
         emptied in the part of the mutants not split; the gate over the shards; the conformance \
         export (three steps: the fresh directories, the sounds, the images) for the oracle; the \
         JavaScript preparation (three steps) for the gates and each package; each build a \
         package uses, in its part; the GPU workspace's nine steps (formatting, lints, lints for \
         Windows, documentation, tests, supply chain, CPU reference, time benchmark, mutation \
         testing); the build-time code gate; the visual corpus's mutation report emptied and its \
         run, in the part of the mutants not split; the zero tests step; and in each half of the \
         oracle's mutation testing, its frame, the JavaScript preparation, the conformance export \
         and visual-cli's unoptimized build, then its half, one step more than the whole it splits (its two gates move to the \
         final part); the WGSL tools workspace's eleven (formatting, lints, lints for Windows, \
         documentation, tests, supply chain, mutation testing, its crate's and its binary's \
         coverage, the WGSL gate and the gate on its copies); the WGSL fuzzing workspace's three \
         (formatting, lints, supply chain); its fuzzing, in its part: its corpora emptied, then \
         each target fuzzed; and the report emptied in each of the four parts of the WGSL tools' mutants"
    );
}

#[test]
fn refuses_parts_that_miss_or_repeat_a_step() {
    let [first, second, third] = abc();
    assert_eq!(
        gate(
            &[
                ("x", vec![first.clone(), second.clone()]),
                ("y", vec![third.clone()])
            ],
            &[]
        ),
        Ok(()),
        "each step once"
    );
    assert_eq!(
        gate(
            &[("x", vec![first.clone()]), ("y", vec![third.clone()])],
            &[]
        ),
        parts_refused(&["`b` runs in no part"]),
        "a step missing"
    );
    assert_eq!(
        gate(
            &[
                ("x", vec![first.clone(), second.clone()]),
                ("y", vec![second.clone(), third.clone()])
            ],
            &[]
        ),
        parts_refused(&["`b` runs in 2 parts"]),
        "a proof run twice"
    );
    assert_eq!(
        gate(
            &[
                ("x", vec![first.clone(), second.clone()]),
                ("y", vec![second.clone(), third.clone()])
            ],
            &["b"]
        ),
        Ok(()),
        "a preparation, run where it is needed"
    );
    assert_eq!(
        gate(
            &[("x", vec![first.clone()]), ("y", vec![third.clone()])],
            &["b"]
        ),
        parts_refused(&["`b` runs in no part"]),
        "a preparation runs somewhere"
    );
    assert_eq!(
        gate(
            &[
                ("x", vec![second.clone(), first.clone()]),
                ("y", vec![third.clone()])
            ],
            &[]
        ),
        parts_refused(&["x: `a` runs out of the order of the full check"]),
        "out of order"
    );
    assert_eq!(
        gate(
            &[
                ("x", vec![first.clone(), first, second]),
                ("y", vec![third])
            ],
            &["a"]
        ),
        parts_refused(&["x: `a` runs out of the order of the full check"]),
        "twice in one part"
    );
}

#[test]
fn refuses_parts_with_steps_or_names_of_their_own() {
    let [first, second, third] = abc();
    let renamed = Step {
        name: "B".to_owned(),
        ..second.clone()
    };
    let changed = plain("b", "b", &["--more"]);
    assert_eq!(
        gate(
            &[
                ("x", vec![first.clone(), renamed, changed]),
                ("y", vec![third.clone()])
            ],
            &[]
        ),
        parts_refused(&[
            "x: `B` is no step of the full check",
            "x: `b` is no step of the full check",
            "`b` runs in no part",
        ]),
        "a step of a part is a step of the full check, name and action"
    );
    assert_eq!(
        gate(&[("x", vec![first, second]), ("x", vec![third])], &[]),
        parts_refused(&["two parts are named x"]),
        "unique part names"
    );
}

#[test]
fn repeats_on_windows_the_tests_of_the_workspaces_apart_and_accepts_windows_there_alone() {
    assert_eq!(
        crate::PLATFORM_PARTS,
        [crate::Part::Windows],
        "one platform part"
    );
    let windows = crate::part_steps(crate::Part::Windows, Mode::Full { jobs: FAKE_JOBS });
    assert_eq!(
        command_lines(&windows),
        [
            "preflight, Windows accepted (Git Grep Cargo Rustc)",
            "mutant left gate",
            "tree recorded",
            "Root: cargo test --manifest-path crates/visual-gpu/Cargo.toml --workspace --locked -- \
             --include-ignored",
            "Root: cargo test --manifest-path tooling/wgsl/Cargo.toml --workspace --locked -- \
             --include-ignored",
            "tree unchanged",
        ]
        .map(str::to_owned)
        .to_vec(),
        "the frame of every part, Windows accepted, around the tests of the GPU workspace \
         and the WGSL tools"
    );
    let mut parts = every_part();
    parts.push(("windows".to_owned(), windows));
    let accepting: Vec<&str> = parts
        .iter()
        .filter(|(_, steps)| {
            steps
                .iter()
                .any(|step| matches!(&step.action, Action::Preflight(preflight, _) if preflight.windows() == crate::Windows::Accepted))
        })
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        accepting,
        ["windows"],
        "Windows accepted by the Windows part alone"
    );
    let (matrix, platform) = parts.split_at(PART_NAMES.len());
    assert_eq!(
        crate::parts_gate(&full_check(), matrix, platform, &crate::preparation_steps()),
        Ok(()),
        "the Windows part repeats steps the matrix runs"
    );
}

#[test]
fn refuses_a_platform_part_that_runs_a_step_no_part_of_the_matrix_runs() {
    // The cheat this law catches: a step that only the Windows part runs, which the matrix
    // (and so every full run of CI on Linux) would never prove.
    let windows_only = plain("w", "w", &[]);
    let platform = |steps: Vec<Step>| -> Result<(), Failure> {
        crate::parts_gate(
            &abc(),
            &[("x".to_owned(), abc().to_vec())],
            &[("windows".to_owned(), steps)],
            &[],
        )
    };
    assert_eq!(
        platform(vec![plain("b", "b", &[])]),
        Ok(()),
        "a platform part repeating a step of the matrix"
    );
    assert_eq!(
        platform(vec![plain("b", "b", &[]), windows_only]),
        parts_refused(&[
            "windows: `w` runs in no part of the matrix, which a platform part only repeats"
        ]),
        "a step of a platform part alone"
    );
    assert_eq!(
        crate::parts_gate(
            &abc(),
            &[(
                "x".to_owned(),
                vec![plain("a", "a", &[]), plain("b", "b", &[])]
            )],
            &[("windows".to_owned(), vec![plain("c", "c", &[])])],
            &[],
        ),
        parts_refused(&[
            "windows: `c` runs in no part of the matrix, which a platform part only repeats",
            "`c` runs in no part",
        ]),
        "a step of the full check the matrix leaves to a platform part"
    );
    assert_eq!(
        crate::parts_gate(
            &abc(),
            &[("x".to_owned(), abc().to_vec())],
            &[("x".to_owned(), vec![plain("b", "b", &[])])],
            &[],
        ),
        parts_refused(&["two parts are named x"]),
        "a platform part named as a part of the matrix"
    );
}

/// A shard `value` of the mutation step `m`, named `name`, as a step of a part.
fn shard(name: &str, value: &str, sharding: &str) -> Step {
    mutants(
        name,
        &[
            "mutants",
            "--workspace",
            "--shard",
            value,
            sharding,
            "--",
            "x",
        ],
    )
}

/// Round-robin sharding, as cargo-mutants reads it.
const ROUND_ROBIN: &str = "--sharding=round-robin";

#[test]
fn refuses_shards_that_do_not_split_the_mutants_exactly() {
    let rr = ROUND_ROBIN;
    let gate = shards_gate;
    let full = mutation_check();
    assert_eq!(
        two(
            shard("m (shard 0/2)", "0/2", rr),
            shard("m (shard 1/2)", "1/2", rr),
            &["s0", "s1"]
        ),
        Ok(()),
        "two shards of two, their reports read by the final part"
    );
    assert_eq!(
        crate::shard_unviable_report("s0"),
        "mutants.out/shards/unviable-s0/unviable.txt",
        "where the final job downloads the artifact of a shard"
    );
    assert_eq!(
        two(
            shard("m (shard 0/2)", "0/2", rr),
            shard("m (shard 0/2)", "0/2", rr),
            &["s0", "s1"]
        ),
        parts_refused(&[
            "shard 0/2 of `m` runs in 2 parts: s0, s1",
            "shard 1/2 of `m` runs in no part",
        ]),
        "a shard twice, another never"
    );
    assert_eq!(
        two(
            shard("m (shard 0/2)", "0/2", rr),
            shard("m (shard 2/2)", "2/2", rr),
            &["s0", "s1"]
        ),
        parts_refused(&[
            "s1: shard 2/2 of `m` is no shard",
            "shard 1/2 of `m` runs in no part",
        ]),
        "an index out of range"
    );
    assert_eq!(
        two(
            shard("m (shard 0/2)", "0/2", rr),
            shard("m (shard 1/3)", "1/3", rr),
            &["s0", "s1"]
        ),
        parts_refused(&["`m` is split into shards of different counts"]),
        "two counts"
    );
    assert_eq!(
        gate(vec![
            ("s0", vec![shard("m (shard 0/1)", "0/1", rr)]),
            ("w", vec![full[0].clone()]),
            ("f", vec![across(&["s0"])]),
        ]),
        parts_refused(&["`m` runs both whole (w) and in shards"]),
        "whole and in shards"
    );
    assert_eq!(
        gate(vec![
            (
                "s",
                vec![
                    shard("m (shard 0/2)", "0/2", rr),
                    shard("m (shard 1/2)", "1/2", rr)
                ]
            ),
            ("f", vec![across(&["s", "s"])]),
        ]),
        parts_refused(&[
            "s: runs a second shard, whose report would replace the first",
            "s: `m (shard 1/2)` runs out of the order of the full check",
        ]),
        "one shard per part, since each writes the same report"
    );
}

#[test]
fn refuses_a_final_part_that_reads_not_every_shard() {
    let rr = ROUND_ROBIN;
    let gate = shards_gate;
    let full = mutation_check();
    assert_eq!(
        two(
            shard("m (shard 0/2)", "0/2", rr),
            shard("m (shard 1/2)", "1/2", rr),
            &["s0"]
        ),
        parts_refused(&[
            "the unviable-mutant gate over the shards reads mutants.out/shards/unviable-s0/unviable.txt, \
             not the reports of the parts that find unviable mutants: \
             mutants.out/shards/unviable-s0/unviable.txt \
             mutants.out/shards/unviable-s1/unviable.txt"
        ]),
        "a shard's unviable mutants unread"
    );
    assert_eq!(
        gate(vec![
            ("s0", vec![shard("m (shard 0/1)", "0/1", rr)]),
            ("f", vec![across(&["s0"])]),
            ("g", vec![across(&["s0"])]),
        ]),
        parts_refused(&["`u` runs in 2 parts"]),
        "the gate over the shards once"
    );
    assert_eq!(
        gate(vec![
            ("s0", vec![shard("m (shard 0/1)", "0/1", rr)]),
            ("f", vec![full[1].clone()]),
        ]),
        Ok(()),
        "the gate run whole stands for itself (the full check, in one part)"
    );
    assert_eq!(
        gate(vec![("s0", vec![shard("m (shard 0/1)", "0/1", rr)])]),
        parts_refused(&["`u` runs in no part"]),
        "the unviable mutants of the shards unread"
    );
}

#[test]
fn refuses_shards_written_otherwise_than_cargo_mutants_reads_them() {
    let rr = ROUND_ROBIN;
    let gate = shards_gate;
    let full = mutation_check();
    for (value, sharding) in [
        ("+0/1", rr),
        ("00/1", rr),
        ("0/01", rr),
        ("0-1", rr),
        ("x/1", rr),
        ("0/x", rr),
        ("0/1", "--sharding=slice"),
    ] {
        let named = format!("m (shard {value})");
        assert_eq!(
            gate(vec![
                ("s0", vec![shard(&named, value, sharding)]),
                ("f", vec![full[1].clone()]),
            ]),
            parts_refused(&[
                &format!("s0: `{named}` is no step of the full check"),
                "`m` runs in no part",
            ]),
            "{value} {sharding}: only the canonical shard of cargo-mutants, round-robin"
        );
    }
    let cut = mutants(
        "m (shard 0/1)",
        &["mutants", "--workspace", "--shard", "0/1"],
    );
    let ended = mutants("m (shard 0/1)", &["mutants", "--shard"]);
    for step in [cut, ended] {
        assert_eq!(
            gate(vec![("s0", vec![step]), ("f", vec![full[1].clone()])])
                .map_err(|failure| failure.summary),
            Err("the parts of the full check do not run each of its steps once: 2 problems, listed above".to_owned()),
            "a command cut short is no shard"
        );
    }
    let misnamed = shard("m (shard 1/1)", "0/1", rr);
    assert_eq!(
        gate(vec![("s0", vec![misnamed]), ("f", vec![full[1].clone()])]),
        parts_refused(&[
            "s0: `m (shard 1/1)` is no step of the full check",
            "`m` runs in no part",
        ]),
        "named after the shard it runs"
    );
    let misnamed_gate = Step {
        name: "u".to_owned(),
        ..across(&["s0"])
    };
    let partial = Step {
        name: "u (every shard)".to_owned(),
        action: Action::UnviableGate(Extent::Partial),
    };
    assert_eq!(
        gate(vec![
            ("s0", vec![shard("m (shard 0/1)", "0/1", rr)]),
            ("f", vec![misnamed_gate, partial]),
        ]),
        parts_refused(&[
            "f: `u` is no step of the full check",
            "f: `u (every shard)` is no step of the full check",
            "`u` runs in no part",
        ]),
        "the gate over the shards is named after the complete gate, and stands for no other"
    );
}

#[test]
fn reviews_the_unviable_mutants_the_shards_of_a_partial_run_found() {
    let reports: Vec<String> = ["s0", "s1"]
        .iter()
        .map(|part| crate::shard_unviable_report(part))
        .collect();
    let step = [Step {
        name: "Shards".to_owned(),
        action: Action::ShardsUnviableGate(Extent::Partial, reports.clone()),
    }];
    let one = "crates/a/src/b.rs:3:5: replace f -> T with Default::default()\n";
    let reviews = "crates/a/src/b.rs: replace f -> T with Default::default() -- T has no Default\n\
                   crates/a/src/c.rs: replace g -> U with Default::default() -- U has none\n";
    let with_both = |found: [Option<&str>; 2], reviewed: &str| {
        let mut fake = Fake::default();
        for (path, text) in reports.iter().zip(found) {
            if let Some(text) = text {
                let _new = fake.files.insert(path.clone(), text.to_owned());
            }
        }
        let _new = fake
            .files
            .insert(UNVIABLE_REVIEWED.to_owned(), reviewed.to_owned());
        run_steps(&step, &mut fake, &mut Vec::new())
    };
    let with = |first: Option<&str>, reviewed: &str| with_both([first, None], reviewed);
    assert_eq!(
        with_both(
            [
                None,
                Some("crates/a/src/d.rs:2:1: replace h -> V with Default::default()\n")
            ],
            reviews
        ),
        failed(
            "Shards: unviable mutants must be reviewed in mutants-unviable.txt: not reviewed: \
             crates/a/src/d.rs: replace h -> V with Default::default()"
        ),
        "the first shard's report missing: the second's is read"
    );
    assert_eq!(
        with_both(
            [
                Some(one),
                Some("crates/a/src/d.rs:2:1: replace h -> V with Default::default()\n")
            ],
            reviews
        ),
        failed(
            "Shards: unviable mutants must be reviewed in mutants-unviable.txt: not reviewed: \
             crates/a/src/d.rs: replace h -> V with Default::default()"
        ),
        "both shards' reports read, the second's after the first's"
    );
    assert_eq!(
        with(Some(one), reviews),
        Ok(()),
        "the second shard's report missing: it found none; a review no shard needed is not \
         stale after a partial run, which the stale reviews step judges against the list"
    );
    assert_eq!(with(None, reviews), Ok(()), "no report at all: none found");
    assert_eq!(
        with(Some(one), ""),
        failed(
            "Shards: unviable mutants must be reviewed in mutants-unviable.txt: not reviewed: \
             crates/a/src/b.rs: replace f -> T with Default::default()"
        ),
        "what a shard found is still reviewed"
    );
    let complete = [Step {
        name: "Shards".to_owned(),
        action: Action::ShardsUnviableGate(Extent::Complete, reports.clone()),
    }];
    let mut fake = Fake::default();
    let _report = fake.files.insert(reports[0].clone(), one.to_owned());
    let _reviews = fake
        .files
        .insert(UNVIABLE_REVIEWED.to_owned(), reviews.to_owned());
    assert_eq!(
        run_steps(&complete, &mut fake, &mut Vec::new()),
        failed(format!("Shards: cannot read {}: missing", reports[1])),
        "the control: after a complete run, a report missing is refused"
    );
}

#[test]
fn reviews_the_unviable_mutants_of_every_shard_together() {
    let reports: Vec<String> = ["s0", "s1"]
        .iter()
        .map(|part| crate::shard_unviable_report(part))
        .collect();
    let step = [Step {
        name: "Shards".to_owned(),
        action: Action::ShardsUnviableGate(Extent::Complete, reports.clone()),
    }];
    let with = |first: &str, second: &str, reviewed: &str| {
        let mut fake = Fake::default();
        for (path, text) in reports.iter().zip([first, second]) {
            let _new = fake.files.insert(path.clone(), text.to_owned());
        }
        let _new = fake
            .files
            .insert(UNVIABLE_REVIEWED.to_owned(), reviewed.to_owned());
        run_steps(&step, &mut fake, &mut Vec::new())
    };
    let one = "crates/a/src/b.rs:3:5: replace f -> T with Default::default()";
    let other = "crates/a/src/c.rs:4:1: replace g -> U with Default::default()\n";
    let reviews = "crates/a/src/b.rs: replace f -> T with Default::default() -- T has no Default\n\
                   crates/a/src/c.rs: replace g -> U with Default::default() -- U has none\n";
    assert_eq!(
        with(one, other, reviews),
        Ok(()),
        "each shard's own, reviewed"
    );
    assert_eq!(
        with(one, "", reviews),
        failed(
            "Shards: unviable mutants must be reviewed in mutants-unviable.txt: stale review: \
             crates/a/src/c.rs: replace g -> U with Default::default()"
        ),
        "a review no shard needs is stale, as after a complete run"
    );
    assert_eq!(
        with(one, one, reviews),
        failed(
            "Shards: unviable mutants must be reviewed in mutants-unviable.txt: 2 problems, \
             listed above\n\
             not reviewed: crates/a/src/b.rs: replace f -> T with Default::default() \
             (2 found, 1 reviewed)\n\
             stale review: crates/a/src/c.rs: replace g -> U with Default::default()"
        ),
        "the shards counted together, a report without a final newline kept apart"
    );
    let mut lacking = Fake::default();
    let _new = lacking.files.insert(reports[0].clone(), one.to_owned());
    assert_eq!(
        run_steps(&step, &mut lacking, &mut Vec::new()),
        failed(format!("Shards: cannot read {}: missing", reports[1])),
        "a shard that wrote no report"
    );
}

/// A step that runs `program`.
fn plain(name: &str, program: &'static str, args: &[&str]) -> Step {
    Step {
        name: name.to_owned(),
        action: Action::Run(Cmd::new(program, args, Dir::Root)),
    }
}

/// A step that runs cargo-mutants with `args`, then its doc-test pass.
fn mutants(name: &str, args: &[&str]) -> Step {
    Step {
        name: name.to_owned(),
        action: Action::RustMutants(Cmd::new("cargo", args, Dir::Root)),
    }
}

/// The steps `a`, `b` and `c`: a full check of three steps.
fn abc() -> [Step; 3] {
    [
        plain("a", "a", &[]),
        plain("b", "b", &[]),
        plain("c", "c", &[]),
    ]
}

/// The parts gate on `parts` of the full check [`abc`], with `preparation`.
fn gate(parts: &[(&str, Vec<Step>)], preparation: &[&str]) -> Result<(), Failure> {
    let parts: Vec<(String, Vec<Step>)> = parts
        .iter()
        .map(|(name, steps)| ((*name).to_owned(), steps.clone()))
        .collect();
    let preparation: Vec<String> = preparation.iter().map(|name| (*name).to_owned()).collect();
    crate::parts_gate(&abc(), &parts, &[], &preparation)
}

/// The unviable-mutant gate over the reports of the parts `parts`.
fn across(parts: &[&str]) -> Step {
    Step {
        name: "u (every shard)".to_owned(),
        action: Action::ShardsUnviableGate(
            Extent::Complete,
            parts
                .iter()
                .map(|part| crate::shard_unviable_report(part))
                .collect(),
        ),
    }
}

#[test]
fn refuses_a_final_part_that_reads_not_the_gpu_workspace_s_report() {
    let rr = ROUND_ROBIN;
    let full = [
        mutants("m", &["mutants", "--workspace", "--", "x"]),
        Step {
            name: "g".to_owned(),
            action: Action::ApartMutants(crate::ApartWorkspace::Gpu, Vec::new()),
        },
        Step {
            name: "u".to_owned(),
            action: Action::UnviableGate(Extent::Complete),
        },
    ];
    let gate = |reports: Vec<String>| {
        crate::parts_gate(
            &full,
            &[
                ("s0".to_owned(), vec![shard("m (shard 0/1)", "0/1", rr)]),
                ("v".to_owned(), vec![full[1].clone()]),
                (
                    "f".to_owned(),
                    vec![Step {
                        name: "u (every shard)".to_owned(),
                        action: Action::ShardsUnviableGate(Extent::Complete, reports),
                    }],
                ),
            ],
            &[],
            &[],
        )
    };
    assert_eq!(
        crate::apart_unviable_report("v", crate::ApartWorkspace::Gpu),
        "mutants.out/shards/unviable-v/unviable-gpu.txt",
        "where the final job downloads the GPU workspace's report"
    );
    assert_eq!(
        gate(vec![
            crate::shard_unviable_report("s0"),
            crate::apart_unviable_report("v", crate::ApartWorkspace::Gpu)
        ]),
        Ok(()),
        "the shard's report, then the GPU workspace's from the part that runs its mutants"
    );
    let refusal = |read: &str| {
        parts_refused(&[&format!(
            "the unviable-mutant gate over the shards reads {read}, not the reports of the parts \
             that find unviable mutants: mutants.out/shards/unviable-s0/unviable.txt \
             mutants.out/shards/unviable-v/unviable-gpu.txt"
        )])
    };
    assert_eq!(
        gate(vec![crate::shard_unviable_report("s0")]),
        refusal("mutants.out/shards/unviable-s0/unviable.txt"),
        "the GPU workspace's unviable mutants unread"
    );
    assert_eq!(
        gate(vec![
            crate::shard_unviable_report("s0"),
            crate::apart_unviable_report("s0", crate::ApartWorkspace::Gpu)
        ]),
        refusal(
            "mutants.out/shards/unviable-s0/unviable.txt \
             mutants.out/shards/unviable-s0/unviable-gpu.txt"
        ),
        "read from a part that does not run them"
    );
    assert_eq!(
        gate(vec![
            crate::apart_unviable_report("v", crate::ApartWorkspace::Gpu),
            crate::shard_unviable_report("s0")
        ]),
        refusal(
            "mutants.out/shards/unviable-v/unviable-gpu.txt \
             mutants.out/shards/unviable-s0/unviable.txt"
        ),
        "out of order"
    );
}

/// A full check of a mutation step `m` and its unviable-mutant gate `u`.
fn mutation_check() -> [Step; 2] {
    [
        mutants("m", &["mutants", "--workspace", "--", "x"]),
        Step {
            name: "u".to_owned(),
            action: Action::UnviableGate(Extent::Complete),
        },
    ]
}

/// The parts gate on `parts` of [`mutation_check`], without preparation.
fn shards_gate(parts: Vec<(&str, Vec<Step>)>) -> Result<(), Failure> {
    let parts: Vec<(String, Vec<Step>)> = parts
        .into_iter()
        .map(|(name, steps)| (name.to_owned(), steps))
        .collect();
    crate::parts_gate(&mutation_check(), &parts, &[], &[])
}

/// The parts gate on two shard parts `s0` and `s1` running `first` and `second`, and a
/// final part reading the reports of `reports`.
fn two(first: Step, second: Step, reports: &[&str]) -> Result<(), Failure> {
    shards_gate(vec![
        ("s0", vec![first]),
        ("s1", vec![second]),
        ("f", vec![across(reports)]),
    ])
}

#[test]
fn reads_a_shard_only_from_its_three_arguments() {
    use crate::parts::unsharded;
    let cmd = |args: &[&str]| Cmd::new("cargo", args, Dir::Root);
    assert_eq!(
        unsharded(&cmd(&[
            "mutants",
            "--shard",
            "2/7",
            "--sharding=round-robin",
            "-j1"
        ])),
        Some((cmd(&["mutants", "-j1"]), 2, 7)),
        "a shard, its arguments removed"
    );
    for args in [
        &["mutants", "-j1"][..],
        &["mutants", "--shard", "2/7"],
        &["mutants", "--shard", "02/7", "--sharding=round-robin"],
        &["mutants", "--shard", "2/7", "--sharding=slice"],
    ] {
        assert_eq!(unsharded(&cmd(args)), None, "{args:?}: no shard");
    }
}

/// Parts of the full check, each named, with its steps, as the parts gate reads them.
type Parts = Vec<(String, Vec<Step>)>;

/// The oracle, the one package whose mutation testing is split in halves.
const ORACLE: crate::Package = crate::PACKAGES[1];

/// The name of the oracle's Stryker step in the full check.
const ORACLE_MUTANTS: &str = "Mutation testing of tooling/oracle (every mutant)";

#[test]
fn runs_the_oracle_s_mutation_testing_in_halves_and_its_gates_over_them_last() {
    assert_eq!(ORACLE.dir, "tooling/oracle", "the oracle");
    let names = |part: &str| -> Vec<String> {
        part_named(part).into_iter().map(|step| step.name).collect()
    };
    let gates = [
        "TypeScript coverage and mutation reports of tooling/oracle",
        "Every TypeScript source of tooling/oracle measured and mutated, or reviewed",
    ];
    let own = names("tooling-oracle");
    assert!(
        !own.iter()
            .any(|name| name == ORACLE_MUTANTS || gates.contains(&name.as_str())),
        "the package's part runs its checks only: {own:?}"
    );
    for (half, files) in ORACLE.mutation_halves.iter().enumerate() {
        let part = format!("tooling-oracle-mutation-{half}");
        assert_eq!(
            crate::Part::PackageMutation(ORACLE, half).name(),
            part,
            "named after its package"
        );
        assert_eq!(
            crate::Part::PackageMutation(ORACLE, half).needs(),
            crate::Part::Package(ORACLE).needs(),
            "{part}: prepared as its package's part"
        );
        let lines = command_lines(&part_named(&part));
        let stryker = format!(
            "Package(\"tooling/oracle\"): pnpm exec stryker run stryker.config.json \
             --incremental --incrementalFile reports/stryker-incremental.json --force --mutate {}",
            files.join(",")
        );
        assert!(lines.contains(&stryker), "{part}: {lines:?}");
        assert!(
            names(&part).contains(&format!("{ORACLE_MUTANTS} (half {half}/2)")),
            "{part}: its half named"
        );
    }
    let reports = crate::half_reports(ORACLE);
    assert_eq!(
        reports,
        [
            "mutants.out/shards/stryker-tooling-oracle-mutation-0/mutation.json",
            "mutants.out/shards/stryker-tooling-oracle-mutation-1/mutation.json",
        ],
        "where the final job downloads each half's report"
    );
    let last = command_lines(&part_named("final"));
    for gate in ["reports", "scope"] {
        let line = format!(
            "typescript {gate} gate of tooling/oracle over {}",
            reports.join(" ")
        );
        assert!(last.contains(&line), "final: {line} in {last:?}");
    }
    assert!(
        names("final")
            .iter()
            .filter(|name| name.ends_with(" (every half)"))
            .eq(gates.map(|gate| format!("{gate} (every half)")).iter()),
        "the two gates, named after the full check's"
    );
}

#[test]
fn refuses_halves_that_do_not_split_the_package_s_mutants_exactly() {
    let full = full_check();
    let preparation = crate::preparation_steps();
    let with = |edit: &dyn Fn(&mut Parts)| {
        let mut parts = every_part();
        edit(&mut parts);
        crate::parts_gate(&full, &parts, &[], &preparation)
    };
    let half = |parts: &mut Parts, index: usize| -> Step {
        let (_, steps) = parts
            .iter_mut()
            .find(|(name, _)| *name == format!("tooling-oracle-mutation-{index}"))
            .expect("the half's part");
        let at = steps
            .iter()
            .position(|step| step.name.starts_with(ORACLE_MUTANTS))
            .expect("its Stryker step");
        steps.remove(at)
    };
    assert_eq!(with(&|_| {}), Ok(()), "the real parts");
    assert_eq!(
        with(&|parts| {
            let _second = half(parts, 1);
        }),
        parts_refused(&[
            &format!("half 1/2 of `{ORACLE_MUTANTS}` runs in no part"),
            "a gate of tooling/oracle over its halves reads \
             mutants.out/shards/stryker-tooling-oracle-mutation-0/mutation.json \
             mutants.out/shards/stryker-tooling-oracle-mutation-1/mutation.json, not the reports \
             of the parts that run them: \
             mutants.out/shards/stryker-tooling-oracle-mutation-0/mutation.json",
            "a gate of tooling/oracle over its halves reads \
             mutants.out/shards/stryker-tooling-oracle-mutation-0/mutation.json \
             mutants.out/shards/stryker-tooling-oracle-mutation-1/mutation.json, not the reports \
             of the parts that run them: \
             mutants.out/shards/stryker-tooling-oracle-mutation-0/mutation.json",
        ]),
        "a half never run, whose report the gates still read"
    );
    assert_eq!(
        with(&|parts| {
            let first = half(parts, 0);
            parts.push(("again".to_owned(), vec![first.clone()]));
            parts.push(("first".to_owned(), vec![first]));
        }),
        parts_refused(&[
            &format!("half 0/2 of `{ORACLE_MUTANTS}` runs in 2 parts: again, first"),
            "a gate of tooling/oracle over its halves reads \
             mutants.out/shards/stryker-tooling-oracle-mutation-0/mutation.json \
             mutants.out/shards/stryker-tooling-oracle-mutation-1/mutation.json, not the reports \
             of the parts that run them: mutants.out/shards/stryker-again/mutation.json \
             mutants.out/shards/stryker-first/mutation.json \
             mutants.out/shards/stryker-tooling-oracle-mutation-1/mutation.json",
            "a gate of tooling/oracle over its halves reads \
             mutants.out/shards/stryker-tooling-oracle-mutation-0/mutation.json \
             mutants.out/shards/stryker-tooling-oracle-mutation-1/mutation.json, not the reports \
             of the parts that run them: mutants.out/shards/stryker-again/mutation.json \
             mutants.out/shards/stryker-first/mutation.json \
             mutants.out/shards/stryker-tooling-oracle-mutation-1/mutation.json",
        ]),
        "a half run in two parts, whose reports the gates do not read"
    );
    assert_eq!(
        with(&|parts| {
            let whole = full
                .iter()
                .find(|step| step.name == ORACLE_MUTANTS)
                .cloned()
                .expect("the whole step");
            parts.push(("whole".to_owned(), vec![whole]));
        }),
        parts_refused(&[&format!(
            "`{ORACLE_MUTANTS}` runs both whole (whole) and in halves"
        )]),
        "a half run beside the whole"
    );
}

#[test]
fn reads_a_half_only_from_its_package_and_its_sources() {
    let Some(Step {
        action: Action::Run(cmd),
        ..
    }) = super::halved(
        full_check()
            .iter()
            .find(|step| step.name == ORACLE_MUTANTS)
            .expect("the whole step"),
        ORACLE,
        1,
    )
    else {
        panic!("a half of the oracle's mutation testing");
    };
    let whole = Cmd {
        args: cmd
            .args
            .get(..cmd.args.len() - 2)
            .expect("the whole command's")
            .to_vec(),
        ..cmd.clone()
    };
    assert_eq!(
        super::unhalved(&cmd),
        Some((whole.clone(), ORACLE, 1)),
        "the half it runs"
    );
    let with = |args: &[&str], dir: Dir| {
        super::unhalved(&Cmd {
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            dir,
            ..whole.clone()
        })
    };
    let oracle = Dir::Package("tooling/oracle");
    assert_eq!(with(&[], oracle), None, "no arguments");
    assert_eq!(
        with(&["run", "--mutate", "src/a.ts"], oracle),
        None,
        "sources of no half"
    );
    assert_eq!(
        with(&["run", "--force", "src/bin.ts"], oracle),
        None,
        "no `--mutate`"
    );
    let first = ORACLE.mutation_halves.first().expect("a half").join(",");
    assert_eq!(
        with(&["run", "--mutate", &first], Dir::Package("tooling/config")),
        None,
        "a package with no halves"
    );
    assert_eq!(
        with(&["run", "--mutate", &first], Dir::Root),
        None,
        "no package"
    );
    let gate = Step {
        name: "g".to_owned(),
        action: Action::PartsGate,
    };
    assert_eq!(
        super::halved(&gate, ORACLE, 0),
        None,
        "a step running no command"
    );
    assert_eq!(
        super::halved(
            &Step {
                name: "s".to_owned(),
                action: Action::Run(whole)
            },
            ORACLE,
            2
        ),
        None,
        "a half the package does not have"
    );
    assert_eq!(
        super::over_halves(&Action::PartsGate, ORACLE),
        None,
        "no gate of its reports"
    );
}

#[test]
fn gives_each_half_part_only_its_own_package_s_half() {
    // A second package split in halves: its half part runs none of the oracle's halves.
    let other = crate::Package {
        dir: "tooling/other",
        mutation_halves: &[&["src/x.ts"], &["src/y.ts"]],
        ..ORACLE
    };
    let names: Vec<String> = crate::part_steps(
        crate::Part::PackageMutation(other, 0),
        Mode::Full { jobs: FAKE_JOBS },
    )
    .into_iter()
    .map(|step| step.name)
    .collect();
    assert!(
        !names
            .iter()
            .any(|name| name.starts_with("Mutation testing")),
        "no other package's half: {names:?}"
    );
}

#[test]
fn refuses_a_half_or_a_gate_over_halves_named_otherwise_than_the_full_check_s_step() {
    let full = full_check();
    let preparation = crate::preparation_steps();
    let renamed = |part: &str, from: &str| {
        let mut parts = every_part();
        let (_, steps) = parts
            .iter_mut()
            .find(|(name, _)| name == part)
            .expect("the part");
        let step = steps
            .iter_mut()
            .find(|step| step.name.starts_with(from))
            .expect("the step");
        step.name = format!("Renamed {}", step.name);
        let name = step.name.clone();
        (crate::parts_gate(&full, &parts, &[], &preparation), name)
    };
    let (half, _) = renamed("tooling-oracle-mutation-0", ORACLE_MUTANTS);
    assert_eq!(
        half,
        parts_refused(&[
            &format!(
                "tooling-oracle-mutation-0: `Renamed {ORACLE_MUTANTS} (half 0/2)` is no step of \
                 the full check"
            ),
            &format!("half 0/2 of `{ORACLE_MUTANTS}` runs in no part"),
            "a gate of tooling/oracle over its halves reads \
             mutants.out/shards/stryker-tooling-oracle-mutation-0/mutation.json \
             mutants.out/shards/stryker-tooling-oracle-mutation-1/mutation.json, not the reports \
             of the parts that run them: \
             mutants.out/shards/stryker-tooling-oracle-mutation-1/mutation.json",
            "a gate of tooling/oracle over its halves reads \
             mutants.out/shards/stryker-tooling-oracle-mutation-0/mutation.json \
             mutants.out/shards/stryker-tooling-oracle-mutation-1/mutation.json, not the reports \
             of the parts that run them: \
             mutants.out/shards/stryker-tooling-oracle-mutation-1/mutation.json",
        ]),
        "a half named after no step, whose report the gates still read"
    );
    let (gate, _) = renamed(
        "final",
        "TypeScript coverage and mutation reports of tooling/oracle",
    );
    assert_eq!(
        gate,
        parts_refused(&[
            "final: `Renamed TypeScript coverage and mutation reports of tooling/oracle (every \
             half)` is no step of the full check",
            "`TypeScript coverage and mutation reports of tooling/oracle` runs in no part",
        ]),
        "a gate over halves named after no step, its gate of the full check then run nowhere"
    );
    // Each gate over the halves named after the other: a name of a step of the full check,
    // whose gate is not of its kind.
    let mut parts = every_part();
    let (_, steps) = parts
        .iter_mut()
        .find(|(name, _)| name == "final")
        .expect("the part");
    let halves: Vec<String> = steps
        .iter()
        .map(|step| step.name.clone())
        .filter(|name| name.ends_with(" (every half)"))
        .collect();
    assert_eq!(halves.len(), 2, "the two gates over the halves: {halves:?}");
    for step in steps.iter_mut() {
        if let Some(other) = halves
            .iter()
            .find(|name| halves.contains(&step.name) && **name != step.name)
        {
            step.name.clone_from(other);
        }
    }
    assert_eq!(
        crate::parts_gate(&full, &parts, &[], &preparation),
        parts_refused(&[
            "final: `Every TypeScript source of tooling/oracle measured and mutated, or \
             reviewed (every half)` is no step of the full check",
            "final: `TypeScript coverage and mutation reports of tooling/oracle (every half)` \
             is no step of the full check",
            "`TypeScript coverage and mutation reports of tooling/oracle` runs in no part",
            "`Every TypeScript source of tooling/oracle measured and mutated, or reviewed` runs \
             in no part",
        ]),
        "gates over the halves named after each other's step"
    );
}

/// The tools of [`crate::TOOLS`] a line of the fake's record starts, read from the line
/// alone (the program, Cargo's toolchain and subcommand), or the program when it is no tool
/// of the preflight.
fn started(line: &str) -> Result<Vec<crate::ToolId>, String> {
    use crate::ToolId::{
        Cargo, Deny, Fuzz, Git, Grep, LlvmCov, Miri, Mutants, Nextest, Nightly, Node, Pnpm,
        Prlimit, Rustc, Tar,
    };
    let line = line.strip_prefix("capture ").unwrap_or(line);
    // What xtask does itself: files read, written, emptied, hashed and walked.
    if ["read ", "write ", "fresh ", "sha256 ", "walk "]
        .iter()
        .any(|kind| line.starts_with(kind))
    {
        return Ok(Vec::new());
    }
    // The fake records the tracked files listed as `list`: git's.
    if line.starts_with("list ") {
        return Ok(vec![Git]);
    }
    let mut words = line.split(' ').skip_while(|word| word.contains('='));
    let mut tools = match words.next() {
        Some("git") => vec![Git],
        Some("grep") => vec![Grep],
        Some("rustc") => vec![Rustc],
        Some("node") => vec![Node],
        Some("pnpm") => vec![Pnpm, Node],
        Some("tar") => vec![Tar],
        Some("cargo") => vec![Cargo, Rustc],
        other => return Err(other.unwrap_or_default().to_owned()),
    };
    let mut rest = words.peekable();
    if rest
        .next_if(|word| *word == "+nightly-2026-11-01")
        .is_some()
    {
        tools.push(Nightly);
    }
    tools.extend(match rest.next() {
        Some("miri") if tools.contains(&Cargo) => vec![Miri],
        Some("llvm-cov") => vec![LlvmCov],
        Some("mutants") => vec![Mutants],
        Some("deny") => vec![Deny],
        Some("nextest") => vec![Nextest],
        Some("fuzz") => vec![Fuzz],
        _ => Vec::new(),
    });
    if line.contains("--test-tool=nextest") {
        tools.push(Nextest);
    }
    if line.contains("\"prlimit\"") {
        tools.push(Prlimit);
    }
    Ok(tools)
}

/// What `steps` start, on a passing fake, that their preflight does not require: each
/// program no tool of the preflight is, and each tool it does not name.
fn unrequired(steps: &[Step]) -> Vec<String> {
    let Some(Action::Preflight(preflight, _)) = steps.first().map(|step| &step.action) else {
        return vec!["no preflight first".to_owned()];
    };
    let mut problems = Vec::new();
    for step in steps.iter().skip(1) {
        let mut fake = crate::tests::passing();
        drop(run_steps(
            core::slice::from_ref(step),
            &mut fake,
            &mut Vec::new(),
        ));
        for line in &fake.ran {
            match started(line) {
                Err(program) => problems.push(format!("{}: {program}, no tool", step.name)),
                Ok(tools) => problems.extend(
                    tools
                        .into_iter()
                        .filter(|tool| !preflight.tools().contains(tool))
                        .map(|tool| format!("{}: {tool:?} not required", step.name)),
                ),
            }
        }
    }
    problems.sort();
    problems.dedup();
    problems
}

#[test]
fn requires_of_each_part_every_tool_its_steps_start() {
    let mut parts = every_part();
    parts.push((
        "windows".to_owned(),
        crate::part_steps(crate::Part::Windows, Mode::Full { jobs: FAKE_JOBS }),
    ));
    for (name, steps) in &parts {
        assert_eq!(unrequired(steps), Vec::<String>::new(), "{name}");
    }
    // The cheat: a step starting a tool its part's preflight does not require, which would
    // pass the preflight on a runner without it and fail only when the step runs.
    let cheat = [
        Step {
            name: "Tools and platform".to_owned(),
            action: Action::Preflight(
                crate::Preflight::of(
                    &[crate::ToolId::Git],
                    crate::GpuDriver::Unneeded,
                    crate::Windows::Refused,
                ),
                crate::MutationRun::Absent,
            ),
        },
        mutants("m", &["mutants", "--workspace"]),
        plain("s", "sh", &["-c", "true"]),
    ];
    assert_eq!(
        unrequired(&cheat),
        [
            "m: Cargo not required",
            "m: Mutants not required",
            "m: Rustc not required",
            "s: sh, no tool",
        ],
        "a tool not required, and a program no tool of the preflight is"
    );
}

/// A step `name` of the WGSL tools' mutants, of the cargo-mutants scope `scope`.
fn wgsl(name: &str, scope: &[&str]) -> Step {
    Step {
        name: name.to_owned(),
        action: Action::ApartMutants(
            crate::ApartWorkspace::Wgsl,
            scope.iter().map(|&arg| arg.to_owned()).collect(),
        ),
    }
}

/// The parts gate on a full check of the WGSL tools' mutants `w` and its unviable gate `u`,
/// run by `parts`, then a final part reading the WGSL report of each part of `reports`.
fn wgsl_gate(parts: Vec<(&str, Vec<Step>)>, reports: &[&str]) -> Result<(), Failure> {
    let full = [
        wgsl("w", &[]),
        Step {
            name: "u".to_owned(),
            action: Action::UnviableGate(Extent::Complete),
        },
    ];
    let mut parts: Vec<(String, Vec<Step>)> = parts
        .into_iter()
        .map(|(name, steps)| (name.to_owned(), steps))
        .collect();
    parts.push((
        "f".to_owned(),
        vec![Step {
            name: "u (every shard)".to_owned(),
            action: Action::ShardsUnviableGate(
                Extent::Complete,
                reports
                    .iter()
                    .map(|part| crate::apart_unviable_report(part, crate::ApartWorkspace::Wgsl))
                    .collect(),
            ),
        }],
    ));
    crate::parts_gate(&full, &parts, &[], &[])
}

#[test]
fn runs_the_wgsl_mutants_in_four_shards_of_their_own() {
    let names: Vec<String> = crate::full_parts()
        .into_iter()
        .map(crate::Part::name)
        .filter(|name| name.starts_with("mutation-wgsl"))
        .collect();
    assert_eq!(
        names,
        [
            "mutation-wgsl-0",
            "mutation-wgsl-1",
            "mutation-wgsl-2",
            "mutation-wgsl-3"
        ],
        "four parts, no unsplit one"
    );
    for (index, name) in names.iter().enumerate() {
        let scope: Vec<String> = ["--shard", &format!("{index}/4"), ROUND_ROBIN]
            .map(str::to_owned)
            .to_vec();
        let ran: Vec<(String, Action)> = part_named(name)
            .into_iter()
            .filter(|step| matches!(step.action, Action::ApartMutants(..)))
            .map(|step| (step.name, step.action))
            .collect();
        assert_eq!(
            ran,
            [(
                format!("Rust mutation testing (WGSL tools workspace) (shard {index}/4)"),
                Action::ApartMutants(crate::ApartWorkspace::Wgsl, scope.clone())
            )],
            "{name}: its own shard, round-robin"
        );
        let args = crate::scoped_apart_mutants_command(crate::ApartWorkspace::Wgsl, &scope).args;
        assert_eq!(
            (
                args.windows(3).any(|three| three == scope.as_slice()),
                args.windows(2)
                    .any(|two| two == ["--timeout-multiplier", "2"])
            ),
            (true, true),
            "{name}: its shard on cargo-mutants' command line, and a timeout of twice the \
             baseline: {args:?}"
        );
    }
}

#[test]
fn refuses_wgsl_shards_that_do_not_split_its_mutants_exactly() {
    let shard = |index: u8, count: u8| {
        wgsl(
            &format!("w (shard {index}/{count})"),
            &["--shard", &format!("{index}/{count}"), ROUND_ROBIN],
        )
    };
    assert_eq!(
        wgsl_gate(
            vec![("a", vec![shard(0, 2)]), ("b", vec![shard(1, 2)])],
            &["a", "b"]
        ),
        Ok(()),
        "two shards of two, their reports read by the final part in order"
    );
    assert_eq!(
        wgsl_gate(
            vec![("a", vec![shard(0, 2)]), ("b", vec![shard(0, 2)])],
            &["a", "b"]
        ),
        parts_refused(&[
            "shard 0/2 of `w` runs in 2 parts: a, b",
            "shard 1/2 of `w` runs in no part",
        ]),
        "a shard twice, another never"
    );
    assert_eq!(
        wgsl_gate(
            vec![("a", vec![shard(0, 2)]), ("b", vec![wgsl("w", &[])])],
            &["b", "a"]
        ),
        parts_refused(&[
            "`w` runs both whole (b) and in shards",
            "shard 1/2 of `w` runs in no part",
        ]),
        "whole and in shards"
    );
    assert_eq!(
        wgsl_gate(vec![("a", vec![shard(0, 2), shard(1, 2)])], &["a", "a"]),
        parts_refused(&[
            "a: runs a second shard, whose report would replace the first",
            "a: `w (shard 1/2)` runs out of the order of the full check",
        ]),
        "one shard per part, since each writes the same report"
    );
    assert_eq!(
        wgsl_gate(
            vec![("a", vec![shard(0, 2)]), ("b", vec![shard(1, 2)])],
            &["b", "a"]
        ),
        parts_refused(&["the unviable-mutant gate over the shards reads \
             mutants.out/shards/unviable-b/unviable-wgsl.txt \
             mutants.out/shards/unviable-a/unviable-wgsl.txt, not the reports of the parts that \
             find unviable mutants: mutants.out/shards/unviable-a/unviable-wgsl.txt \
             mutants.out/shards/unviable-b/unviable-wgsl.txt"]),
        "the shards' reports out of order"
    );
    assert_eq!(
        wgsl_gate(
            vec![(
                "a",
                vec![wgsl(
                    "w (shard 0/1)",
                    &["--shard", "0/1", "--sharding=slice"]
                )]
            )],
            &[]
        ),
        parts_refused(&[
            "a: `w (shard 0/1)` is no step of the full check",
            "`w` runs in no part",
        ]),
        "a shard written otherwise than round-robin"
    );
    assert_eq!(
        wgsl_gate(
            vec![(
                "a",
                vec![wgsl("x (shard 0/1)", &["--shard", "0/1", ROUND_ROBIN])]
            )],
            &[]
        ),
        parts_refused(&[
            "a: `x (shard 0/1)` is no step of the full check",
            "`w` runs in no part",
        ]),
        "a shard named after no step of the full check"
    );
}

#[test]
fn reads_a_wgsl_shard_only_from_its_three_arguments() {
    use crate::parts::apart_shard;
    let scope = |args: &[&str]| args.iter().map(|&arg| arg.to_owned()).collect::<Vec<_>>();
    assert_eq!(
        apart_shard(&scope(&["--shard", "2/7", ROUND_ROBIN])),
        Some((2, 7)),
        "a shard"
    );
    for args in [
        &[][..],
        &["--shard", "2/7"],
        &["--shard", "02/7", ROUND_ROBIN],
        &["--shard", "2/07", ROUND_ROBIN],
        &["--shard", "2/7", "--sharding=slice"],
        &["--shard", "2-7", ROUND_ROBIN],
        &["--shard", "a/7", ROUND_ROBIN],
        &["--shard", "2/b", ROUND_ROBIN],
        &["--file", "2/7", ROUND_ROBIN],
        &["--shard", "2/7", ROUND_ROBIN, "-j1"],
    ] {
        assert_eq!(apart_shard(&scope(args)), None, "{args:?}: no shard");
    }
}

/// The default check's mode, with the fake's jobs.
const DEFAULT: Mode = Mode::Changes { jobs: FAKE_JOBS };

/// The steps of the part named `name` in the default mode, with the fake's jobs.
fn default_part(name: &str) -> Vec<Step> {
    let part = crate::full_parts()
        .into_iter()
        .find(|part| part.name() == name)
        .expect("a part of that name");
    crate::part_steps(part, DEFAULT)
}

/// Every part in the default mode, named, with its steps.
fn every_default_part() -> Vec<(String, Vec<Step>)> {
    PART_NAMES
        .iter()
        .map(|name| ((*name).to_owned(), default_part(name)))
        .collect()
}

/// The lines of the part named `name` in the default mode, between its frame's three opening
/// steps and its closing one.
fn default_inner(name: &str) -> Vec<String> {
    let lines = command_lines(&default_part(name));
    lines
        .get(3..lines.len().saturating_sub(1))
        .map(<[String]>::to_vec)
        .unwrap_or_default()
}

#[test]
fn runs_in_each_mutation_part_of_the_default_mode_its_share_of_the_changes() {
    assert_eq!(
        default_inner("mutation-3"),
        [
            "fresh mutants.out",
            "rust mutants of the changes (3 jobs), shard 3/12 of the root's"
        ],
        "one shard of the root's mutants of the changes"
    );
    assert_eq!(
        default_part("mutation-3")
            .get(4)
            .map(|step| step.name.as_str()),
        Some("Rust mutation testing of the changes (shard 3/12)"),
        "named after its shard"
    );
    assert_eq!(
        default_inner("mutation-visual"),
        [
            "fresh mutants.out",
            "rust mutants of the changes (3 jobs), gpu",
            "fresh mutants.out-corpus",
            "corpus mutants (Changes { jobs: 3 })",
        ],
        "the GPU workspace's mutants when the changes reach it, then the corpus's"
    );
    assert_eq!(
        default_part("mutation-visual")
            .get(4)
            .map(|step| step.name.as_str()),
        Some("Rust mutation testing of the changes (GPU workspace)"),
        "named after its workspace"
    );
    assert_eq!(
        default_inner("mutation-wgsl-2"),
        [
            "fresh mutants.out",
            "rust mutants of the changes (3 jobs), wgsl --shard 2/4 --sharding=round-robin",
        ],
        "one shard of the WGSL tools' mutants when the changes reach them"
    );
    assert_eq!(
        default_part("mutation-wgsl-2")
            .get(4)
            .map(|step| step.name.as_str()),
        Some("Rust mutation testing of the changes (WGSL tools workspace) (shard 2/4)"),
        "named after its workspace and its shard"
    );
    let reports = crate::parts::final_reports().join(" ");
    assert_eq!(
        default_inner("final"),
        [
            "typescript reports gate of tooling/oracle over mutants.out/shards/stryker-tooling-oracle-mutation-0/mutation.json mutants.out/shards/stryker-tooling-oracle-mutation-1/mutation.json".to_owned(),
            "typescript scope gate of tooling/oracle over mutants.out/shards/stryker-tooling-oracle-mutation-0/mutation.json mutants.out/shards/stryker-tooling-oracle-mutation-1/mutation.json".to_owned(),
            format!("unviable gate (Partial) over {reports}"),
            "unviable reviews current".to_owned(),
            "mutation proof not recorded, a CI part".to_owned(),
        ],
        "the oracle's gates over its halves, then the unviable mutants of the parts that \
         ran, a missing report none found, every review current against the list, and no \
         record"
    );
}

#[test]
fn reads_and_writes_no_proof_record_in_any_part_of_the_default_mode() {
    for (name, steps) in every_default_part() {
        let by_hand: Vec<&str> = steps
            .iter()
            .filter(|step| {
                matches!(
                    step.action,
                    Action::RustMutantsOfChanges {
                        of: crate::Changed::Every,
                        ..
                    } | Action::MutationProofRecorded(crate::Invocation::ByHand)
                )
            })
            .map(|step| step.name.as_str())
            .collect();
        assert_eq!(
            by_hand,
            Vec::<&str>::new(),
            "{name}: no step that reads or writes the record"
        );
    }
    assert!(
        check_steps(DEFAULT).iter().any(|step| matches!(
            step.action,
            Action::RustMutantsOfChanges {
                of: crate::Changed::Every,
                ..
            }
        )) && check_steps(DEFAULT)
            .iter()
            .any(|step| step.action == Action::MutationProofRecorded(crate::Invocation::ByHand)),
        "the default check run by hand reads and writes it"
    );
}

#[test]
fn the_parts_run_every_step_of_the_default_check_once() {
    let preparation = crate::preparation_steps();
    let default_check = check_steps(DEFAULT);
    assert_eq!(
        crate::parts_gate_of(
            "default check",
            &default_check,
            &every_default_part(),
            &[],
            &preparation
        ),
        Ok(()),
        "the real parts in the default mode"
    );
    assert_eq!(
        crate::actions::parts_of_the_full_check(&crate::full_parts(), &crate::PLATFORM_PARTS),
        Ok(()),
        "the parts gate's step holds both modes"
    );
}

#[test]
fn refuses_a_part_of_the_default_check_that_reads_the_proof_record() {
    let preparation = crate::preparation_steps();
    let default_check = check_steps(DEFAULT);
    let replaced = |name: &str, step: Step| -> Vec<(String, Vec<Step>)> {
        every_default_part()
            .into_iter()
            .map(|(part, steps)| {
                if part == name {
                    let kept: Vec<Step> = steps
                        .into_iter()
                        .map(|own| {
                            if matches!(own.action, Action::RustMutantsOfChanges { .. }) {
                                step.clone()
                            } else {
                                own
                            }
                        })
                        .collect();
                    (part, kept)
                } else {
                    (part, steps)
                }
            })
            .collect()
    };
    let every = default_check
        .iter()
        .find(|step| matches!(step.action, Action::RustMutantsOfChanges { .. }))
        .cloned()
        .expect("the default check mutates the changes");
    assert_eq!(
        crate::parts_gate_of(
            "default check",
            &default_check,
            &replaced("mutation-visual", every),
            &[],
            &preparation
        )
        .map_err(|failure| failure.details),
        Err(vec![
            "mutation-visual: `Rust mutation testing of the changes` reads the mutation proof \
             record, which no CI part does"
                .to_owned(),
            "`Rust mutation testing of the changes` runs both whole (mutation-visual) and in \
             pieces"
                .to_owned(),
            "the GPU workspace's piece of `Rust mutation testing of the changes` runs in no part"
                .to_owned(),
            "the unviable-mutant gate over the shards reads mutants.out/shards/unviable-mutation-0/unviable.txt mutants.out/shards/unviable-mutation-1/unviable.txt mutants.out/shards/unviable-mutation-2/unviable.txt mutants.out/shards/unviable-mutation-3/unviable.txt mutants.out/shards/unviable-mutation-4/unviable.txt mutants.out/shards/unviable-mutation-5/unviable.txt mutants.out/shards/unviable-mutation-6/unviable.txt mutants.out/shards/unviable-mutation-7/unviable.txt mutants.out/shards/unviable-mutation-8/unviable.txt mutants.out/shards/unviable-mutation-9/unviable.txt mutants.out/shards/unviable-mutation-10/unviable.txt mutants.out/shards/unviable-mutation-11/unviable.txt mutants.out/shards/unviable-mutation-visual/unviable-gpu.txt mutants.out/shards/unviable-mutation-wgsl-0/unviable-wgsl.txt mutants.out/shards/unviable-mutation-wgsl-1/unviable-wgsl.txt mutants.out/shards/unviable-mutation-wgsl-2/unviable-wgsl.txt mutants.out/shards/unviable-mutation-wgsl-3/unviable-wgsl.txt, not the reports of the parts that find unviable mutants: mutants.out/shards/unviable-mutation-0/unviable.txt mutants.out/shards/unviable-mutation-1/unviable.txt mutants.out/shards/unviable-mutation-2/unviable.txt mutants.out/shards/unviable-mutation-3/unviable.txt mutants.out/shards/unviable-mutation-4/unviable.txt mutants.out/shards/unviable-mutation-5/unviable.txt mutants.out/shards/unviable-mutation-6/unviable.txt mutants.out/shards/unviable-mutation-7/unviable.txt mutants.out/shards/unviable-mutation-8/unviable.txt mutants.out/shards/unviable-mutation-9/unviable.txt mutants.out/shards/unviable-mutation-10/unviable.txt mutants.out/shards/unviable-mutation-11/unviable.txt mutants.out/shards/unviable-mutation-wgsl-0/unviable-wgsl.txt mutants.out/shards/unviable-mutation-wgsl-1/unviable-wgsl.txt mutants.out/shards/unviable-mutation-wgsl-2/unviable-wgsl.txt mutants.out/shards/unviable-mutation-wgsl-3/unviable-wgsl.txt".to_owned(),
        ]),
        "a part that runs the whole step, which reads the record, in place of its piece"
    );
}

#[test]
fn refuses_a_final_part_of_the_default_check_that_writes_the_proof_record() {
    let preparation = crate::preparation_steps();
    let default_check = check_steps(DEFAULT);
    let recorded = default_check
        .iter()
        .find(|step| matches!(step.action, Action::MutationProofRecorded(_)))
        .cloned()
        .expect("the default check records its proof");
    let by_hand: Vec<(String, Vec<Step>)> = every_default_part()
        .into_iter()
        .map(|(part, steps)| {
            let steps = steps
                .into_iter()
                .map(|step| {
                    if matches!(step.action, Action::MutationProofRecorded(_)) {
                        recorded.clone()
                    } else {
                        step
                    }
                })
                .collect();
            (part, steps)
        })
        .collect();
    assert_eq!(
        crate::parts_gate_of("default check", &default_check, &by_hand, &[], &preparation)
            .map_err(|failure| (failure.summary, failure.details)),
        Err((
            "the parts of the default check do not run each of its steps once: 2 problems, \
             listed above"
                .to_owned(),
            vec![
                "final: `Rust mutation proof recorded for the next default check` is no step \
                 of the default check"
                    .to_owned(),
                "`Rust mutation proof recorded for the next default check` runs in no part"
                    .to_owned(),
            ]
        )),
        "a final part that would write the record"
    );
}

#[test]
fn refuses_a_wgsl_shard_of_the_default_check_left_out() {
    let preparation = crate::preparation_steps();
    let default_check = check_steps(DEFAULT);
    let unsplit: Vec<(String, Vec<Step>)> = every_default_part()
        .into_iter()
        .map(|(part, steps)| {
            let steps = steps
                .into_iter()
                .filter(|step| {
                    !(part == "mutation-wgsl-1"
                        && matches!(step.action, Action::RustMutantsOfChanges { .. }))
                })
                .collect();
            (part, steps)
        })
        .collect();
    let every = crate::parts::final_reports();
    let read: Vec<String> = every
        .iter()
        .filter(|report| !report.contains("unviable-mutation-wgsl-1/"))
        .cloned()
        .collect();
    assert_eq!(
        crate::parts_gate_of("default check", &default_check, &unsplit, &[], &preparation),
        Err(Failure {
            summary: "the parts of the default check do not run each of its steps once: 2 \
                      problems, listed above"
                .to_owned(),
            details: vec![
                "shard 1/4 of `Rust mutation testing of the changes (WGSL tools workspace)` \
                 runs in no part"
                    .to_owned(),
                format!(
                    "the unviable-mutant gate over the shards reads {}, not the reports of the \
                     parts that find unviable mutants: {}",
                    every.join(" "),
                    read.join(" ")
                ),
            ],
            usage: false,
        }),
        "a WGSL shard missing, and so its report"
    );
}

#[test]
fn refuses_a_default_check_whose_root_shards_run_in_no_part() {
    let preparation = crate::preparation_steps();
    let default_check = check_steps(DEFAULT);
    let rootless: Vec<(String, Vec<Step>)> = every_default_part()
        .into_iter()
        .map(|(part, steps)| {
            let steps = steps
                .into_iter()
                .filter(|step| {
                    !matches!(
                        step.action,
                        Action::RustMutantsOfChanges {
                            of: crate::Changed::RootShard(_),
                            ..
                        }
                    )
                })
                .collect();
            (part, steps)
        })
        .collect();
    assert_eq!(
        crate::parts_gate_of(
            "default check",
            &default_check,
            &rootless,
            &[],
            &preparation
        )
        .map_err(|failure| failure.details),
        Err(vec![
            ROOTLESS.to_owned(),
            crate::tests::unviable_reads(&crate::tests::final_reports_kept(&|report| {
                !crate::tests::of_a_root_shard(report)
            })),
        ]),
        "no part mutates the root's changes"
    );
}

/// What the parts gate says of the default check whose root shards run in no part.
const ROOTLESS: &str = "the root's shards of `Rust mutation testing of the changes` run in no part";

#[test]
fn refuses_a_piece_of_a_workspace_apart_run_in_two_parts() {
    let preparation = crate::preparation_steps();
    let default_check = check_steps(DEFAULT);
    let mut twice = every_default_part();
    twice.push((
        "mutation-visual-again".to_owned(),
        default_part("mutation-visual"),
    ));
    let every = crate::parts::final_reports();
    // Each part's report, by the part's name, in the order of the workspaces' reports.
    let read: Vec<String> = every
        .iter()
        .flat_map(|report| {
            let again = report
                .contains("/unviable-mutation-visual/")
                .then(|| report.replace("mutation-visual/", "mutation-visual-again/"));
            core::iter::once(report.clone()).chain(again)
        })
        .collect();
    assert_eq!(
        crate::parts_gate_of("default check", &default_check, &twice, &[], &preparation)
            .map_err(|failure| failure.details),
        Err(vec![
            "the GPU workspace's piece of `Rust mutation testing of the changes` runs in 2 \
             parts: mutation-visual, mutation-visual-again"
                .to_owned(),
            "`Fresh visual corpus mutation report` runs in 2 parts".to_owned(),
            "`Visual corpus kills every mutant of the CPU reference's code that writes image \
             bytes` runs in 2 parts"
                .to_owned(),
            crate::tests::unviable_reads(&read),
        ]),
        "the GPU piece in two parts, with the visual part's other steps"
    );
}

#[test]
fn refuses_a_part_of_the_default_check_running_two_root_shards() {
    let preparation = crate::preparation_steps();
    let default_check = check_steps(DEFAULT);
    let second = default_part("mutation-2")
        .into_iter()
        .find(|step| {
            matches!(
                step.action,
                Action::RustMutantsOfChanges {
                    of: crate::Changed::RootShard(_),
                    ..
                }
            )
        })
        .expect("the second root shard");
    let doubled: Vec<(String, Vec<Step>)> = every_default_part()
        .into_iter()
        .map(|(part, mut steps)| {
            if part == "mutation-1" {
                let at = steps
                    .iter()
                    .position(|step| matches!(step.action, Action::RustMutantsOfChanges { .. }))
                    .expect("its root shard");
                steps.insert(at.saturating_add(1), second.clone());
            }
            (part, steps)
        })
        .collect();
    assert_eq!(
        crate::parts_gate_of("default check", &default_check, &doubled, &[], &preparation)
            .map_err(|failure| (failure.summary, failure.details)),
        Err((
            "the parts of the default check do not run each of its steps once: 4 problems, \
             listed above"
                .to_owned(),
            vec![
                "mutation-1: runs a second shard, whose report would replace the first".to_owned(),
                "mutation-1: `Rust mutation testing of the changes (shard 2/12)` runs out of \
                 the order of the default check"
                    .to_owned(),
                "shard 2/12 of `Rust mutation testing of the changes` runs in 2 parts: \
                 mutation-1, mutation-2"
                    .to_owned(),
                // Each shard a report: mutation-1's twice, in the order of the shards.
                crate::tests::unviable_reads(
                    &crate::parts::final_reports()
                        .into_iter()
                        .flat_map(|report| {
                            let twice = report.contains("/unviable-mutation-1/");
                            core::iter::repeat_n(report, if twice { 2 } else { 1 })
                        })
                        .collect::<Vec<_>>()
                ),
            ]
        )),
        "two root shards in one part, the second also in its own"
    );
}

/// The WGSL tools workspace's piece of the changes' mutants, as the default check names it.
const WGSL_PIECE: &str = "Rust mutation testing of the changes (WGSL tools workspace)";

/// The default check's parts with the piece of the changes' mutants of `part` replaced by
/// what `edit` makes of it (none: removed), then the parts `added`.
fn default_parts_edited(
    part: &str,
    edit: &dyn Fn(Step) -> Option<Step>,
    added: Vec<(String, Vec<Step>)>,
) -> Vec<(String, Vec<Step>)> {
    every_default_part()
        .into_iter()
        .map(|(name, steps)| {
            if name != part {
                return (name, steps);
            }
            let steps = steps
                .into_iter()
                .filter_map(|step| {
                    if matches!(step.action, Action::RustMutantsOfChanges { .. }) {
                        edit(step)
                    } else {
                        Some(step)
                    }
                })
                .collect();
            (name, steps)
        })
        .chain(added)
        .collect()
}

/// `step`, a WGSL shard of the default check's parts, as the piece `of` named `name`; any
/// other step as it is.
fn as_wgsl_piece(step: Step, name: String, of: crate::Changed) -> Step {
    if let Action::RustMutantsOfChanges { jobs, .. } = step.action {
        Step {
            name,
            action: Action::RustMutantsOfChanges { jobs, of },
        }
    } else {
        step
    }
}

/// What the parts gate says of `parts` against the default check.
fn default_refusal(parts: &[(String, Vec<Step>)]) -> Result<(), Failure> {
    crate::parts_gate_of(
        "default check",
        &check_steps(DEFAULT),
        parts,
        &[],
        &crate::preparation_steps(),
    )
}

/// The parts gate's refusal of the default check's parts, listing `problems`.
fn default_found(problems: &[String]) -> Result<(), Failure> {
    crate::tests::found(
        "the parts of the default check do not run each of its steps once",
        problems,
    )
}

#[test]
fn refuses_a_wgsl_piece_whole_or_twice_in_the_default_check() {
    let refused = default_refusal;
    let found = default_found;
    let whole = default_parts_edited(
        "mutation-wgsl-0",
        &|step| {
            Some(as_wgsl_piece(
                step,
                WGSL_PIECE.to_owned(),
                crate::Changed::Apart(crate::ApartWorkspace::Wgsl, Vec::new()),
            ))
        },
        Vec::new(),
    );
    assert_eq!(
        refused(&whole),
        found(&[
            format!("`{WGSL_PIECE}` runs both whole (mutation-wgsl-0) and in shards"),
            format!("shard 0/4 of `{WGSL_PIECE}` runs in no part"),
        ]),
        "the WGSL workspace whole in one part, in shards in the others"
    );
    let again = default_parts_edited(
        "",
        &Some,
        vec![(
            "mutation-wgsl-again".to_owned(),
            default_part("mutation-wgsl-1"),
        )],
    );
    let read: Vec<String> = crate::parts::final_reports()
        .iter()
        .flat_map(|report| {
            let copy = report
                .contains("/unviable-mutation-wgsl-1/")
                .then(|| report.replace("mutation-wgsl-1/", "mutation-wgsl-again/"));
            core::iter::once(report.clone()).chain(copy)
        })
        .collect();
    assert_eq!(
        refused(&again),
        found(&[
            format!(
                "shard 1/4 of `{WGSL_PIECE}` runs in 2 parts: mutation-wgsl-1, \
                 mutation-wgsl-again"
            ),
            crate::tests::unviable_reads(&read),
        ]),
        "a WGSL shard in two parts"
    );
}

#[test]
fn refuses_wgsl_shards_recounted_or_a_root_shard_missing_in_the_default_check() {
    let refused = default_refusal;
    let found = default_found;
    let recounted = default_parts_edited(
        "mutation-wgsl-3",
        &|step| {
            Some(as_wgsl_piece(
                step,
                format!("{WGSL_PIECE} (shard 1/3)"),
                crate::Changed::Apart(
                    crate::ApartWorkspace::Wgsl,
                    ["--shard", "1/3", "--sharding=round-robin"]
                        .map(str::to_owned)
                        .to_vec(),
                ),
            ))
        },
        Vec::new(),
    );
    // The reports in the order of the shards, 1/3 before 1/4.
    let reordered: Vec<String> = crate::parts::final_reports()
        .into_iter()
        .filter(|report| !report.contains("/unviable-mutation-wgsl-3/"))
        .flat_map(|report| {
            let after = report
                .contains("/unviable-mutation-wgsl-0/")
                .then(|| report.replace("mutation-wgsl-0/", "mutation-wgsl-3/"));
            core::iter::once(report).chain(after)
        })
        .collect();
    assert_eq!(
        refused(&recounted),
        found(&[
            format!("`{WGSL_PIECE}` is split into shards of different counts"),
            crate::tests::unviable_reads(&reordered),
        ]),
        "a WGSL shard of another count"
    );
    let unsharded = default_parts_edited("mutation-5", &|_step| None, Vec::new());
    assert_eq!(
        refused(&unsharded),
        found(&[
            "shard 5/12 of `Rust mutation testing of the changes` runs in no part".to_owned(),
            crate::tests::unviable_reads(&crate::tests::final_reports_kept(&|report| {
                !report.contains("/unviable-mutation-5/")
            })),
        ]),
        "one root shard in no part"
    );
}

/// A part's step of the changes' mutants that is no piece of the default check's: a root
/// shard under a name no piece has, or the whole mutation under another name, each refused
/// as no step of it, and the shard it replaced then run in no part.
#[test]
fn refuses_a_step_of_the_changes_mutants_that_is_no_piece() {
    let preparation = crate::preparation_steps();
    let default_check = check_steps(DEFAULT);
    // The whole mutation also reads the mutation proof record, which a piece never does.
    for (shard, name, of, record) in [
        (
            5_usize,
            "Rust mutation testing of the changes (shard 5/12) again",
            None,
            false,
        ),
        (
            6_usize,
            "Rust mutation testing of the changes, whole",
            Some(crate::Changed::Every),
            true,
        ),
    ] {
        let part = format!("mutation-{shard}");
        let renamed = default_parts_edited(
            &part,
            &|step| {
                if let Action::RustMutantsOfChanges { jobs, of: piece } = step.action {
                    Some(Step {
                        name: name.to_owned(),
                        action: Action::RustMutantsOfChanges {
                            jobs,
                            of: of.clone().unwrap_or(piece),
                        },
                    })
                } else {
                    Some(step)
                }
            },
            Vec::new(),
        );
        let report = format!("/unviable-{part}/");
        assert_eq!(
            crate::parts_gate_of("default check", &default_check, &renamed, &[], &preparation),
            crate::tests::found(
                "the parts of the default check do not run each of its steps once",
                &record
                    .then(|| {
                        format!(
                            "{part}: `{name}` reads the mutation proof record, which no CI part \
                             does"
                        )
                    })
                    .into_iter()
                    .chain([
                        format!("{part}: `{name}` is no step of the default check"),
                        format!(
                            "shard {shard}/12 of `Rust mutation testing of the changes` runs in no \
                         part"
                        ),
                        crate::tests::unviable_reads(&crate::tests::final_reports_kept(&|kept| {
                            !kept.contains(&report)
                        })),
                    ])
                    .collect::<Vec<_>>(),
            ),
            "{name}: no piece of the default check"
        );
    }
}

/// The label each piece of the default check's mutation of the changes ends its name with:
/// the whole mutation is no piece and has none, nor has a scope of a workspace apart that is
/// no shard; every other label as the parts' names give it.
#[test]
fn labels_each_piece_of_the_changes_mutation_and_no_other() {
    let fourth = crate::Shard::all().nth(3).expect("a fourth shard");
    assert_eq!(
        [
            crate::Changed::Every,
            crate::Changed::RootShard(fourth),
            crate::Changed::Apart(crate::ApartWorkspace::Gpu, Vec::new()),
            crate::Changed::Apart(crate::ApartWorkspace::Wgsl, Vec::new()),
            crate::Changed::Apart(crate::ApartWorkspace::Wgsl, crate::parts::shard_scope(2, 4)),
            crate::Changed::Apart(
                crate::ApartWorkspace::Wgsl,
                vec!["--package".to_owned(), "wgsl-test".to_owned()]
            ),
        ]
        .map(|of| crate::parts::piece_label(&of)),
        [
            None,
            Some(" (shard 3/12)".to_owned()),
            Some(" (GPU workspace)".to_owned()),
            Some(" (WGSL tools workspace)".to_owned()),
            Some(" (WGSL tools workspace) (shard 2/4)".to_owned()),
            None,
        ],
        "the whole mutation, then a root shard, each workspace apart whole, a WGSL shard, and \
         a WGSL scope that is no shard"
    );
}
