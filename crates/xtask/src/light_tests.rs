//! Tests of the light check: which crates and packages a change reaches, and the steps it
//! runs for them, taken from the full check's.

use alloc::collections::{BTreeMap, BTreeSet};

use super::{light_steps, reached_crates, reached_packages};
use crate::{
    Action, PACKAGES, Package, Step,
    changes::{Closures, Reach, crate_closures},
};

/// The crates the light tests build, each with what it depends on: a fixture of `cargo
/// metadata` written out, merged with the GPU workspace's.
const LIGHT_METADATA: &str = r#"{"workspace_root":"/r","packages":[
{"name":"audio-core","dependencies":[]},
{"name":"audio-boxes","dependencies":[{"name":"audio-core","kind":null,"path":"/r/crates/audio-core"}]},
{"name":"audio-wasm","dependencies":[{"name":"audio-core","kind":null,"path":"/r/crates/audio-core"}]},
{"name":"audio-cli","dependencies":[{"name":"audio-core","kind":null,"path":"/r/crates/audio-core"},{"name":"fpenv","kind":"dev","path":"/r/crates/fpenv"}]},
{"name":"fpenv","dependencies":[]},
{"name":"visual-core","dependencies":[]},
{"name":"visual-cli","dependencies":[{"name":"visual-core","kind":null,"path":"/r/crates/visual-core"}]},
{"name":"xtask","dependencies":[]}
]}"#;

/// The closures of [`LIGHT_METADATA`] and of the GPU workspace's fixture.
fn closures() -> Closures {
    let metadata = crate::merged_metadata(LIGHT_METADATA, &[crate::tests::GPU_METADATA.to_owned()])
        .expect("merged");
    crate_closures(&metadata).expect("valid metadata")
}

/// The crates `paths` reach, changed, with nothing widened.
fn reached(paths: &[&str]) -> BTreeMap<&'static str, String> {
    let changed: Vec<String> = paths.iter().map(|&path| path.to_owned()).collect();
    reached_crates(&changed, &Reach::Crates(BTreeMap::new()), &closures())
}

/// `pairs` as a map of crates to the path that reaches each.
fn map(pairs: &[(&'static str, &str)]) -> BTreeMap<&'static str, String> {
    pairs
        .iter()
        .map(|&(name, path)| (name, path.to_owned()))
        .collect()
}

#[test]
fn reaches_a_changed_crate_and_every_crate_depending_on_it() {
    let core = "crates/audio-core/src/lib.rs";
    assert_eq!(
        reached(&[core]),
        map(&[
            ("audio-boxes", core),
            ("audio-cli", core),
            ("audio-core", core),
            ("audio-wasm", core)
        ])
    );
    // A dev-dependency is a dependency of the tests.
    let fpenv = "crates/fpenv/src/lib.rs";
    assert_eq!(
        reached(&[fpenv]),
        map(&[("audio-cli", fpenv), ("fpenv", fpenv)])
    );
    // The GPU workspace's crate depends on the visual library's core.
    let visual = "crates/visual-core/src/lib.rs";
    assert_eq!(
        reached(&[visual]),
        map(&[
            ("visual-cli", visual),
            ("visual-core", visual),
            ("visual-gpu", visual)
        ])
    );
    // A crate nothing depends on reaches itself alone.
    let xtask = "crates/xtask/src/light.rs";
    assert_eq!(reached(&[xtask]), map(&[("xtask", xtask)]));
}

#[test]
fn reaches_nothing_for_a_file_of_no_crate_and_names_the_first_path_of_each() {
    assert_eq!(
        reached(&["README.md", "spec/engine-design.md"]),
        BTreeMap::new()
    );
    assert_eq!(reached(&[]), BTreeMap::new());
    // The first changed path that reaches a crate is the one named.
    let boxes = "crates/audio-boxes/src/lib.rs";
    let core = "crates/audio-core/src/lib.rs";
    assert_eq!(
        reached(&[boxes, core]).get("audio-boxes"),
        Some(&boxes.to_owned())
    );
    assert_eq!(
        reached(&[boxes, core]).get("audio-core"),
        Some(&core.to_owned())
    );
}

#[test]
fn reaches_a_crate_through_its_declared_test_data() {
    let declaring: Vec<&'static str> = crate::RUST_CRATES
        .iter()
        .filter(|krate| krate.test_data.contains(&"spec/safe-message-vectors.json"))
        .map(|krate| krate.name)
        .collect();
    assert!(!declaring.is_empty(), "a crate declares the shared vectors");
    let reached = reached(&["spec/safe-message-vectors.json"]);
    for name in &declaring {
        assert!(reached.contains_key(name), "{name}");
    }
}

#[test]
fn reaches_every_crate_reach_widens_to_or_every_crate_when_it_cannot_narrow() {
    let lock = "Cargo.lock".to_owned();
    let widened = Reach::Crates(BTreeMap::from([("visual-core", lock.clone())]));
    assert_eq!(
        reached_crates(core::slice::from_ref(&lock), &widened, &closures()),
        map(&[("visual-core", "Cargo.lock")])
    );
    let everything = Reach::Everything {
        path: "rust-toolchain.toml".to_owned(),
        unnarrowed: None,
    };
    let all = reached_crates(
        &["rust-toolchain.toml".to_owned()],
        &everything,
        &closures(),
    );
    assert_eq!(all.len(), crate::RUST_CRATES.len());
    assert!(
        all.values().all(|path| path == "rust-toolchain.toml"),
        "{all:?}"
    );
}

/// The directories of the packages `paths` reach, with `crates` reached and the workspace
/// packages each package uses written out.
fn packages(paths: &[&str], crates: &[(&'static str, &str)]) -> Vec<&'static str> {
    whys(paths, crates)
        .into_iter()
        .map(|(dir, _why)| dir)
        .collect()
}

/// The packages `paths` and `crates` reach, each with why, its directory, in their order
/// (the uses of the packages: a fixture written out).
fn whys(paths: &[&str], crates: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    let changed: Vec<String> = paths.iter().map(|&path| path.to_owned()).collect();
    let uses: BTreeMap<&'static str, Vec<&'static str>> = BTreeMap::from([
        ("tooling/oracle", vec!["tooling/config"]),
        ("tooling/wasm-build", vec!["tooling/config"]),
        (
            "bindings/audio-wasm",
            vec!["tooling/config", "tooling/wasm-build"],
        ),
        (
            "bindings/visual-wasm",
            vec!["tooling/config", "tooling/wasm-build"],
        ),
        (
            "bindings/web-page",
            vec!["tooling/config", "bindings/visual-wasm"],
        ),
        (
            "apps/playground",
            vec!["tooling/config", "bindings/audio-wasm", "bindings/web-page"],
        ),
        ("apps/roadmap", vec!["tooling/config"]),
    ]);
    reached_packages(&changed, &map(crates), &uses)
        .into_iter()
        .map(|(package, why)| (package.dir, why))
        .collect()
}

#[test]
fn says_why_each_package_is_reached() {
    assert_eq!(
        whys(&[], &[("audio-wasm", "crates/audio-core/src/lib.rs")]),
        vec![
            (
                "bindings/audio-wasm",
                "its module's crate audio-wasm is reached by crates/audio-core/src/lib.rs"
                    .to_owned()
            ),
            (
                "apps/playground",
                "it uses bindings/audio-wasm, reached".to_owned()
            ),
        ]
    );
    assert_eq!(
        whys(&[], &[("audio-cli", "crates/audio-cli/src/main.rs")]),
        vec![(
            "tooling/oracle",
            "the conformance export's crate audio-cli is reached by crates/audio-cli/src/main.rs"
                .to_owned()
        )]
    );
    // A shared file comes first, whatever the order of the changes: one reason per package.
    assert_eq!(
        whys(&["apps/roadmap/src/a.ts", "pnpm-lock.yaml"], &[])
            .into_iter()
            .find(|(dir, _)| *dir == "apps/roadmap"),
        Some(("apps/roadmap", "pnpm-lock.yaml changed".to_owned()))
    );
}

#[test]
fn reaches_the_shared_policy_alone_when_a_file_it_reads_changes() {
    assert_eq!(
        whys(&["CLAUDE.md"], &[]),
        vec![(
            "tooling/config",
            "its tests read CLAUDE.md, changed".to_owned()
        )]
    );
    assert_eq!(
        whys(&["apps/roadmap/src/board.ts"], &[]),
        vec![
            (
                "tooling/config",
                "its tests read apps/roadmap/src/board.ts, changed".to_owned()
            ),
            (
                "apps/roadmap",
                "apps/roadmap/src/board.ts changed".to_owned()
            ),
        ],
        "the policy, but no package using it"
    );
    assert_eq!(
        whys(&["scripts/tool.mjs"], &[]),
        vec![(
            "tooling/config",
            "its tests read scripts/tool.mjs, changed".to_owned()
        )],
        "a source outside every package"
    );
    // Neither a file of another kind nor another Markdown file.
    for unread in [
        "README.md",
        "spec.md",
        "apps/roadmap/board.json",
        "CLAUDE.md.orig",
    ] {
        assert_eq!(
            whys(&[unread], &[])
                .iter()
                .find(|(dir, _)| *dir == "tooling/config"),
            None,
            "{unread}"
        );
    }
}

#[test]
fn reaches_every_package_when_shared_data_changes() {
    let all: Vec<(&str, String)> = PACKAGES
        .iter()
        .map(|package| {
            (
                package.dir,
                "spec/render-hash-vectors.json changed".to_owned(),
            )
        })
        .collect();
    assert_eq!(whys(&["spec/render-hash-vectors.json"], &[]), all);
    assert_eq!(
        packages(&["conformance/test-matrix.json"], &[]),
        PACKAGES
            .iter()
            .map(|package| package.dir)
            .collect::<Vec<_>>()
    );
    // Only below those directories, never a directory whose name starts alike.
    for elsewhere in ["specs/a.json", "conformances/a.json", "crates/spec/a.json"] {
        assert_eq!(
            packages(&[elsewhere], &[]),
            Vec::<&str>::new(),
            "{elsewhere}"
        );
    }
}

#[test]
fn reaches_a_package_by_its_files_its_crate_its_export_or_a_package_it_uses() {
    assert_eq!(
        packages(&["apps/roadmap/board.json"], &[]),
        vec!["apps/roadmap"]
    );
    // A directory whose name merely starts like a package's is not in it: only the shared
    // policy, which reads every source, is reached.
    assert_eq!(
        packages(&["apps/roadmapper/x.ts"], &[]),
        vec!["tooling/config"]
    );
    assert_eq!(
        packages(&[], &[("audio-wasm", "crates/audio-core/src/lib.rs")]),
        vec!["bindings/audio-wasm", "apps/playground"]
    );
    assert_eq!(
        packages(&[], &[("audio-cli", "crates/audio-cli/src/main.rs")]),
        vec!["tooling/oracle"]
    );
    assert_eq!(
        packages(&["bindings/visual-wasm/src/index.ts"], &[]),
        vec![
            "tooling/config",
            "bindings/visual-wasm",
            "bindings/web-page",
            "apps/playground"
        ]
    );
    assert_eq!(
        packages(&["tooling/wasm-build/src/x.ts"], &[]),
        vec![
            "tooling/config",
            "tooling/wasm-build",
            "bindings/audio-wasm",
            "bindings/visual-wasm",
            "bindings/web-page",
            "apps/playground"
        ]
    );
    // No crate of another name builds a package: xtask reaches none.
    assert_eq!(
        packages(&[], &[("xtask", "crates/xtask/src/lib.rs")]),
        Vec::<&str>::new()
    );
}

#[test]
fn reaches_every_package_when_a_shared_javascript_file_changes() {
    let all: Vec<&str> = PACKAGES.iter().map(|package| package.dir).collect();
    for root in ["package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml"] {
        assert_eq!(packages(&[root], &[]), all, "{root}");
    }
    // A manifest of the same name inside a package is that package's own.
    assert_eq!(
        packages(&["apps/roadmap/package.json"], &[]),
        vec!["apps/roadmap"]
    );
    assert_eq!(packages(&["tooling/config/x.ts"], &[]), all);
}

/// The command `step` runs, if it runs one.
const fn command(step: &Step) -> Option<&crate::Cmd> {
    if let Action::Run(cmd) | Action::ToolGate(cmd) = &step.action {
        Some(cmd)
    } else {
        None
    }
}

/// The commands of `steps`, each as its line.
fn lines(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .filter_map(|step| command(step).map(crate::Cmd::line))
        .collect()
}

/// The crates whose coverage `steps` measure.
fn covered(steps: &[Step]) -> Vec<&'static str> {
    steps
        .iter()
        .filter_map(|step| {
            if let Action::Coverage(coverage) = &step.action {
                Some(coverage.krate.name)
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn runs_the_gates_formatting_lints_and_coverage_control_alone_when_nothing_is_reached() {
    let steps = light_steps(&BTreeSet::new(), &[], false);
    let opening = crate::steps::opening_gates();
    let gates: Vec<Step> = crate::gates_steps()
        .into_iter()
        .filter(|gate| !opening.contains(gate))
        .collect();
    for gate in &gates {
        assert!(steps.contains(gate), "{}", gate.name);
    }
    let rest: Vec<String> = steps
        .iter()
        .filter(|step| !gates.contains(step))
        .map(|step| command(step).map_or_else(|| format!("{:?}", step.action), crate::Cmd::line))
        .collect();
    assert_eq!(
        rest,
        [
            "TreeRecorded",
            "cargo fmt --all --check",
            "cargo clippy --workspace --all-targets --locked",
            "cargo fmt --manifest-path crates/visual-gpu/Cargo.toml --all --check",
            "cargo clippy --manifest-path crates/visual-gpu/Cargo.toml --workspace --all-targets --locked",
            "cargo clippy --manifest-path crates/visual-gpu/Cargo.toml --workspace --all-targets --locked --target x86_64-pc-windows-msvc",
            "cargo fmt --manifest-path tooling/wgsl/Cargo.toml --all --check",
            "cargo clippy --manifest-path tooling/wgsl/Cargo.toml --workspace --all-targets --locked",
            "cargo clippy --manifest-path tooling/wgsl/Cargo.toml --workspace --all-targets --locked --target x86_64-pc-windows-msvc",
            "cargo fmt --manifest-path tooling/wgsl/fuzz/Cargo.toml --all --check",
            "cargo clippy --manifest-path tooling/wgsl/fuzz/Cargo.toml --workspace --all-targets --locked",
            "cargo clippy --package fpenv --package audio-cli --package audio-boxes --package audio-core --package visual-cli --all-targets --locked --target aarch64-apple-darwin",
            "cargo clippy --package fpenv --package audio-cli --package audio-boxes --package audio-core --package visual-cli --all-targets --locked --target x86_64-unknown-linux-gnu",
            // The coverage's control, which needs no reached crate: the gate proven to refuse
            // a path covered only from another crate.
            "FreshDirs([\"target/coverage\"])",
            "CoverageLocality",
            "TreeUnchanged",
        ],
        "exactly these steps besides the gates"
    );
    let lines = lines(&steps);
    for expected in [
        "cargo fmt --all --check",
        "cargo clippy --workspace --all-targets --locked",
        "cargo fmt --manifest-path crates/visual-gpu/Cargo.toml --all --check",
        "cargo clippy --manifest-path crates/visual-gpu/Cargo.toml --workspace --all-targets --locked",
    ] {
        assert!(
            lines.contains(&expected.to_owned()),
            "{expected}: {lines:?}"
        );
    }
    assert!(covered(&steps).is_empty(), "no crate's coverage");
    assert!(
        !lines.iter().any(|line| line.starts_with("cargo test")),
        "no test: {lines:?}"
    );
    assert!(
        !lines.iter().any(|line| line.starts_with("pnpm run")),
        "no package's script: {lines:?}"
    );
    assert_eq!(
        steps.first().map(|step| &step.action),
        Some(&Action::TreeRecorded)
    );
    assert_eq!(
        steps.last().map(|step| &step.action),
        Some(&Action::TreeUnchanged)
    );
    assert!(
        crate::steps::opening_gates()
            .iter()
            .all(|gate| !steps.contains(gate)),
        "the light check ran them first"
    );
}

#[test]
fn tests_documents_and_covers_the_reached_crates_of_each_workspace_alone() {
    let reached = BTreeSet::from(["xtask", "audio-core", "visual-gpu"]);
    let steps = light_steps(&reached, &[], false);
    let lines = lines(&steps);
    for expected in [
        "cargo test --package audio-core --package xtask --locked -- --include-ignored",
        "cargo test --manifest-path crates/visual-gpu/Cargo.toml --package visual-gpu --locked -- --include-ignored",
    ] {
        assert!(
            lines.contains(&expected.to_owned()),
            "{expected}: {lines:?}"
        );
    }
    let doc = lines
        .iter()
        .filter(|line| line.contains(" --doc "))
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(doc.len(), 2, "{doc:?}");
    assert!(doc[0].contains("test --package audio-core --package xtask --doc --locked --target-dir target/doc-codes -- --include-ignored"), "{doc:?}");
    assert!(
        doc[1].contains(
            "test --manifest-path crates/visual-gpu/Cargo.toml --package visual-gpu --doc"
        ),
        "{doc:?}"
    );
    let mut covered = covered(&steps);
    covered.sort_unstable();
    covered.dedup();
    assert_eq!(covered, vec!["audio-core", "visual-gpu", "xtask"]);
}

#[test]
fn runs_no_mutation_testing_no_miri_and_no_conformance() {
    let every: BTreeSet<&str> = crate::RUST_CRATES.iter().map(|krate| krate.name).collect();
    let steps = light_steps(&every, &PACKAGES, false);
    for step in &steps {
        let line = command(step).map_or_else(|| format!("{:?}", step.action), crate::Cmd::line);
        assert!(!line.contains("mutants"), "{}: {line}", step.name);
        assert!(!line.contains("stryker"), "{}: {line}", step.name);
        assert!(!line.contains("miri"), "{}: {line}", step.name);
        assert!(
            !matches!(
                step.action,
                Action::Conformance | Action::FusedBuild | Action::Bless(_)
            ),
            "{}",
            step.name
        );
        assert!(
            !matches!(step.action, Action::TypeScriptReportsGate(_)),
            "{}",
            step.name
        );
    }
}

/// The position in `steps` of the first step `found` accepts.
fn position(steps: &[Step], found: impl Fn(&Step) -> bool) -> usize {
    steps
        .iter()
        .position(found)
        .unwrap_or_else(|| panic!("not found: {:?}", lines(steps)))
}

/// Whether `step` runs the command `line`.
fn runs(step: &Step, line: &str) -> bool {
    command(step).is_some_and(|cmd| cmd.line() == line)
}

#[test]
fn runs_the_conformance_export_before_the_oracle_s_checks() {
    let oracle: Vec<Package> = PACKAGES
        .iter()
        .copied()
        .filter(|package| package.dir == "tooling/oracle")
        .collect();
    let steps = light_steps(&BTreeSet::new(), &oracle, false);
    let fresh = position(&steps, |step| {
        step.action
            == Action::FreshDirs(vec![
                "target/conformance".to_owned(),
                "target/visual-conformance".to_owned(),
            ])
    });
    let export = position(&steps, |step| {
        runs(
            step,
            "cargo run --package audio-cli --locked --quiet -- export conformance target/conformance",
        )
    });
    let images = position(&steps, |step| {
        runs(
            step,
            "cargo run --release --package visual-cli --locked --quiet -- export conformance/visual target/visual-conformance",
        )
    });
    let check = position(&steps, |step| {
        runs(step, "pnpm run oracle")
            && command(step).is_some_and(|cmd| cmd.dir == crate::Dir::Package("tooling/oracle"))
    });
    assert!(
        fresh < export && fresh < images && export < check && images < check,
        "{fresh} {export} {images} {check}"
    );
    assert_eq!(
        lines(&steps)
            .iter()
            .filter(|line| *line == "pnpm install --frozen-lockfile")
            .count(),
        1,
        "the frozen install once, as a static gate"
    );
}

#[test]
fn builds_the_reached_crates_for_every_target_they_are_proven_on() {
    let builds = |reached: &[&str]| -> Vec<String> {
        lines(&light_steps(&reached.iter().copied().collect(), &[], false))
            .into_iter()
            .filter(|line| line.starts_with("cargo build") || line.starts_with("cargo run"))
            .collect()
    };
    let libraries = "--package audio-core --package audio-boxes --package audio-patch \
                     --package audio-hash --package audio-host --package visual-core \
                     --package visual-boxes --package visual-hash --package visual-host \
                     --package coordinator";
    assert_eq!(
        builds(&["visual-hash"]),
        [
            "aarch64-apple-darwin",
            "x86_64-unknown-linux-gnu",
            "wasm32-unknown-unknown",
            "thumbv7em-none-eabihf",
        ]
        .map(|target| format!("cargo build {libraries} --locked --target {target}"))
    );
    assert_eq!(
        builds(&["fpenv"]),
        ["aarch64-apple-darwin", "x86_64-unknown-linux-gnu"].map(|target| format!(
            "cargo build --lib --package fpenv --package audio-cli --locked --target {target}"
        ))
    );
    assert_eq!(builds(&["xtask"]), Vec::<String>::new(), "no crate built");
    assert_eq!(builds(&[]), Vec::<String>::new(), "nothing reached");
}

#[test]
fn proves_rustdoc_checks_the_codes_once_before_the_reached_crates_doc_tests() {
    let steps = light_steps(&BTreeSet::from(["xtask", "visual-gpu"]), &[], false);
    let controls: Vec<usize> = steps
        .iter()
        .enumerate()
        .filter(|(_, step)| step.action == Action::DocCodesChecked)
        .map(|(at, _)| at)
        .collect();
    let doc_tests: Vec<usize> = steps
        .iter()
        .enumerate()
        .filter(|(_, step)| command(step).is_some_and(|cmd| cmd.args.contains(&"--doc".to_owned())))
        .map(|(at, _)| at)
        .collect();
    assert_eq!(controls.len(), 1, "{controls:?}");
    assert_eq!(doc_tests.len(), 2, "{doc_tests:?}");
    assert!(
        controls
            .iter()
            .all(|control| doc_tests.iter().all(|doc| control < doc)),
        "{controls:?} {doc_tests:?}"
    );
    let gpu_alone = light_steps(&BTreeSet::from(["visual-gpu"]), &[], false);
    let control = position(&gpu_alone, |step| step.action == Action::DocCodesChecked);
    let doc = position(&gpu_alone, |step| {
        command(step).is_some_and(|cmd| cmd.args.contains(&"--doc".to_owned()))
    });
    assert!(control < doc, "the GPU workspace's alone: {control} {doc}");
    assert!(
        !light_steps(&BTreeSet::new(), &[], false)
            .iter()
            .any(|step| step.action == Action::DocCodesChecked),
        "no doc test, no control"
    );
}

#[test]
fn requires_the_coverage_of_each_reached_package_after_its_checks() {
    let roadmap: Vec<Package> = PACKAGES
        .iter()
        .copied()
        .filter(|package| package.dir == "apps/roadmap")
        .collect();
    let steps = light_steps(&BTreeSet::new(), &roadmap, false);
    let gates: Vec<usize> = steps
        .iter()
        .enumerate()
        .filter(|(_, step)| matches!(step.action, Action::TypeScriptCoverageGate(package) if package.dir == "apps/roadmap"))
        .map(|(at, _)| at)
        .collect();
    let checks: Vec<usize> = ["typecheck", "lint", "test", "build", "test:e2e"]
        .iter()
        .map(|script| position(&steps, |step| runs(step, &format!("pnpm run {script}"))))
        .collect();
    assert_eq!(gates.len(), 1, "{gates:?}");
    assert!(
        gates
            .iter()
            .all(|gate| checks.iter().all(|check| check < gate)),
        "after every check of the package: {gates:?} {checks:?}"
    );
    assert!(
        steps.iter().all(|step| !matches!(
            step.action,
            Action::TypeScriptReportsGate(_) | Action::TypeScriptScopeGate(_)
        )),
        "no gate reading a mutation report"
    );
    assert!(
        !light_steps(&BTreeSet::new(), &[], false)
            .iter()
            .any(|step| matches!(step.action, Action::TypeScriptCoverageGate(_))),
        "no package, no coverage gate"
    );
}

/// The `pnpm` commands of `steps`, each with the directory it runs in (`.` for the root).
fn pnpm(steps: &[Step]) -> Vec<(String, &'static str)> {
    steps
        .iter()
        .filter_map(command)
        .filter(|cmd| cmd.program == "pnpm")
        .map(|cmd| {
            (
                cmd.args.join(" "),
                match cmd.dir {
                    crate::Dir::Package(dir) => dir,
                    crate::Dir::Root => ".",
                },
            )
        })
        .collect()
}

#[test]
fn runs_each_reached_package_s_checks_after_the_builds_it_reads() {
    let only = |dir: &str| -> Vec<Package> {
        PACKAGES
            .iter()
            .copied()
            .filter(|package| package.dir == dir)
            .collect()
    };
    let playground = only("apps/playground");
    let ran = pnpm(&light_steps(&BTreeSet::new(), &playground, false));
    let at = |args: &str, dir: &str| {
        ran.iter()
            .position(|(known, at)| known == args && *at == dir)
            .unwrap_or_else(|| panic!("{args} in {dir}: {ran:?}"))
    };
    let install = at("install --frozen-lockfile", ".");
    let builds = [
        at("run build", "bindings/audio-wasm"),
        at("run build", "bindings/visual-wasm"),
        at("run build", "bindings/web-page"),
    ];
    let checks: Vec<usize> = playground
        .iter()
        .flat_map(|package| package.checks)
        .map(|script| at(&format!("run {script}"), "apps/playground"))
        .collect();
    assert_ne!(checks, Vec::<usize>::new());
    for build in builds {
        assert!(install < build, "{ran:?}");
        assert!(checks.iter().all(|check| build < *check), "{ran:?}");
    }
    // The playground's scripts alone run in its directory: no other package's check.
    assert_eq!(
        ran.iter()
            .filter(|(args, dir)| *dir == "apps/playground" && args.starts_with("run "))
            .count(),
        checks.len(),
        "{ran:?}"
    );
    let roadmap = pnpm(&light_steps(&BTreeSet::new(), &only("apps/roadmap"), false));
    assert!(
        roadmap
            .iter()
            .all(|(args, dir)| !args.starts_with("run ") || *dir == "apps/roadmap"),
        "the roadmap reads no other package's build: {roadmap:?}"
    );
}

/// The package of [`PACKAGES`] in `dir`.
fn package(dir: &str) -> Package {
    PACKAGES
        .iter()
        .copied()
        .find(|package| package.dir == dir)
        .expect("a package")
}

#[test]
fn reads_the_workspace_packages_each_manifest_uses_in_every_section() {
    let manifests = [
        (package("tooling/config"), r#"{"name":"@poyetik/config"}"#.to_owned()),
        (
            package("tooling/oracle"),
            r#"{"name":"@poyetik/oracle","devDependencies":{"@poyetik/config":"workspace:*","typescript":"5"}}"#
                .to_owned(),
        ),
        (
            package("apps/roadmap"),
            r#"{"name":"@poyetik/roadmap","dependencies":{"@poyetik/oracle":"workspace:*"},"peerDependencies":{"@poyetik/config":"workspace:*"}}"#
                .to_owned(),
        ),
    ];
    assert_eq!(
        super::package_uses(&manifests).map_err(|failure| failure.summary),
        Ok(BTreeMap::from([
            ("tooling/config", vec![]),
            ("tooling/oracle", vec!["tooling/config"]),
            ("apps/roadmap", vec!["tooling/oracle", "tooling/config"]),
        ]))
    );
}

#[test]
fn refuses_a_manifest_it_cannot_read_or_a_package_of_the_scope_it_does_not_know() {
    let refused = |text: &str| {
        super::package_uses(&[(package("apps/roadmap"), text.to_owned())])
            .map_err(|failure| failure.summary)
    };
    assert_eq!(
        refused("{"),
        Err("apps/roadmap/package.json: invalid manifest: EOF while parsing an object at line 1 column 1".to_owned())
    );
    assert_eq!(
        refused(r#"{"version":"1"}"#),
        Err("apps/roadmap/package.json: no `name`".to_owned())
    );
    assert_eq!(
        refused(r#"{"name":"@poyetik/roadmap","dependencies":{"@poyetik/gone":"1"}}"#),
        Err("apps/roadmap/package.json: depends on @poyetik/gone, which is no package of the checks".to_owned())
    );
}

/// What the light check selects in the fake of the checks when `paths` changed since the
/// merge base with `main`, and what it says.
fn selected(paths: &[&str]) -> (BTreeSet<&'static str>, Vec<&'static str>, String) {
    let mut fake = crate::tests::passing();
    let diff: String = paths
        .iter()
        .map(|path| crate::tests::one_line_change(path))
        .collect();
    let _diff = fake.files.insert(
        crate::tests::diff_since(crate::tests::INTEGRATION_BASE.1.trim()),
        diff,
    );
    let mut out = Vec::new();
    let (crates, packages, _wgsl) = super::light_selection(&mut fake, &mut out).expect("selected");
    (
        crates,
        packages.iter().map(|package| package.dir).collect(),
        String::from_utf8(out).expect("UTF-8"),
    )
}

#[test]
fn says_what_each_change_reaches_or_that_none_reaches_anything() {
    let base = crate::tests::INTEGRATION_BASE.1.trim();
    assert_eq!(
        selected(&["README.md"]),
        (
            BTreeSet::new(),
            vec![],
            format!(
                "  the changes since {base} (merge base with origin/dev)\n  no change reaches a crate or a package: the gates, formatting and lints only\n"
            )
        )
    );
    assert_eq!(
        selected(&["apps/roadmap/board.json"]),
        (
            BTreeSet::new(),
            vec!["apps/roadmap"],
            format!(
                "  the changes since {base} (merge base with origin/dev)\n  apps/roadmap: apps/roadmap/board.json changed\n"
            )
        )
    );
}

#[test]
fn says_each_crate_a_change_reaches_with_the_path_that_reaches_it() {
    let base = crate::tests::INTEGRATION_BASE.1.trim();
    let core = "crates/audio-core/src/lib.rs";
    let (crates, _packages, said) = selected(&[core]);
    assert_eq!(crates, BTreeSet::from(["audio-battery", "audio-core"]));
    assert!(
        said.starts_with(&format!(
            "  the changes since {base} (merge base with origin/dev)\n  {core} changed: audio-battery reached\n  {core} changed: audio-core reached\n"
        )),
        "{said}"
    );
    assert!(!said.contains("no change reaches"), "{said}");
}

#[test]
fn fails_on_a_manifest_it_cannot_read() {
    let mut fake = crate::tests::passing();
    let removed = fake.files.remove("apps/roadmap/package.json");
    assert!(removed.is_some(), "the fake holds the manifest");
    let _diff = fake.files.insert(
        crate::tests::diff_since(crate::tests::INTEGRATION_BASE.1.trim()),
        String::new(),
    );
    assert_eq!(
        super::light_selection(&mut fake, &mut Vec::new())
            .map(|_| ())
            .map_err(|failure| failure.summary),
        Err("cannot read apps/roadmap/package.json: missing".to_owned())
    );
}

#[test]
fn reads_the_conformance_exporter_from_the_export_step() {
    assert_eq!(
        super::conformance_exporters(),
        vec!["audio-cli".to_owned(), "visual-cli".to_owned()]
    );
}

/// A manifest at `version`, its workspace's shared package fields and its own package, with
/// `rest` after them.
fn manifest_at(version: &str, rest: &str) -> String {
    format!(
        "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.package]\nversion = \"{version}\"\n\
         edition = \"2024\"\n\n[package]\nname = \"x\"\nversion = \"{version}\"\n{rest}"
    )
}

/// A lock holding `audio-core` at `version`, depending on the registry's `libm` at `libm`.
fn lock_at(version: &str, libm: &str) -> String {
    format!(
        "# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\n\
         version = 4\n\n[[package]]\nname = \"audio-core\"\nversion = \"{version}\"\n\
         dependencies = [\n \"libm\",\n]\n\n[[package]]\nname = \"libm\"\nversion = \"{libm}\"\n\
         source = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"c1\"\n"
    )
}

/// What the light check selects and says when each Cargo file of `files` changed since the
/// merge base with `main` from its first text to its second.
fn selected_cargo(files: &[(&str, String, String)]) -> (BTreeSet<&'static str>, String) {
    let (crates, _packages, said) = selected_files(files);
    (crates, said)
}

/// What the light check selects, crates and the directories of packages, and says when each
/// file of `files` changed since the merge base with `main` from its first text to its second.
fn selected_files(
    files: &[(&str, String, String)],
) -> (BTreeSet<&'static str>, Vec<&'static str>, String) {
    let base = crate::tests::INTEGRATION_BASE.1.trim();
    let mut fake = crate::tests::passing();
    let diff: String = files
        .iter()
        .map(|(path, _, _)| crate::tests::one_line_change(path))
        .collect();
    let _diff = fake.files.insert(crate::tests::diff_since(base), diff);
    for (path, before, now) in files {
        for (key, value) in [
            (
                format!("capture git ls-tree --name-only {base} -- {path}"),
                format!("{path}\n"),
            ),
            (format!("capture git show {base}:{path}"), before.clone()),
            ((*path).to_owned(), now.clone()),
        ] {
            drop(fake.files.insert(key, value));
        }
    }
    let mut out = Vec::new();
    let (crates, packages, _wgsl) = super::light_selection(&mut fake, &mut out).expect("selected");
    (
        crates,
        packages.iter().map(|package| package.dir).collect(),
        String::from_utf8(out).expect("UTF-8"),
    )
}

/// The line the light check says for a Cargo file or a `package.json` changed in versions
/// alone, the default check's mutation testing's words.
fn versions_line(path: &str) -> String {
    format!(
        "  {path} changed in the versions of the workspaces' own crates and packages alone: it \
         widens to no crate or package\n"
    )
}

const SERDE: &str = "\n[dependencies.serde]\nversion = \"1.0.0\"\n";

#[test]
fn reaches_no_crate_through_a_version_commit_and_says_so() {
    let base = crate::tests::INTEGRATION_BASE.1.trim();
    let manifests = (manifest_at("0.15.0", SERDE), manifest_at("0.16.0", SERDE));
    for path in [
        "Cargo.toml",
        "crates/audio-core/Cargo.toml",
        "crates/visual-gpu/Cargo.toml",
    ] {
        let (crates, said) = selected_cargo(&[(path, manifests.0.clone(), manifests.1.clone())]);
        assert_eq!(crates, BTreeSet::new(), "{path}: {said}");
        assert_eq!(
            said,
            format!(
                "  the changes since {base} (merge base with origin/dev)\n{}  no change reaches \
                 a crate or a package: the gates, formatting and lints only\n",
                versions_line(path)
            ),
            "{path}"
        );
    }
    for path in ["Cargo.lock", "crates/visual-gpu/Cargo.lock"] {
        let (crates, said) = selected_cargo(&[(
            path,
            lock_at("0.15.0", "0.2.16"),
            lock_at("0.16.0", "0.2.16"),
        )]);
        assert_eq!(crates, BTreeSet::new(), "{path}: {said}");
        assert!(said.contains(&versions_line(path)), "{path}: {said}");
    }
    let (crates, said) = selected_cargo(&[
        ("Cargo.toml", manifests.0, manifests.1),
        (
            "Cargo.lock",
            lock_at("0.15.0", "0.2.16"),
            lock_at("0.16.0", "0.2.16"),
        ),
    ]);
    assert_eq!(crates, BTreeSet::new(), "a whole version commit: {said}");
}

#[test]
fn reaches_as_before_when_a_version_commit_changes_anything_else() {
    let old = manifest_at("0.15.0", SERDE);
    for (path, now, reached) in [
        (
            "Cargo.toml",
            manifest_at("0.16.0", &SERDE.replace("1.0.0", "1.0.1")),
            "audio-core",
        ),
        (
            "Cargo.toml",
            manifest_at("0.16.0", SERDE).replace("2024", "2021"),
            "audio-core",
        ),
        (
            "Cargo.toml",
            manifest_at("0.16.0", &format!("{SERDE}\n[features]\nx = []\n")),
            "audio-core",
        ),
        (
            "crates/visual-gpu/Cargo.toml",
            manifest_at("0.16.0", &SERDE.replace("1.0.0", "1.0.1")),
            "visual-gpu",
        ),
    ] {
        let (crates, said) = selected_cargo(&[(path, old.clone(), now)]);
        assert!(crates.contains(reached), "{path}: {said}");
        assert!(
            !said.contains("versions of the workspaces"),
            "{path}: {said}"
        );
    }
    for path in ["Cargo.lock", "crates/visual-gpu/Cargo.lock"] {
        let (crates, said) = selected_cargo(&[(
            path,
            lock_at("0.15.0", "0.2.16"),
            lock_at("0.16.0", "0.2.17"),
        )]);
        assert!(
            !crates.is_empty(),
            "{path}: a dependency bumped reaches: {said}"
        );
        assert!(
            !said.contains("versions of the workspaces"),
            "{path}: {said}"
        );
    }
}

/// The `package.json` at `path` at `version`, as every one of the workspace writes it: one key
/// a line, the version the second, named after its directory as the fakes' are, with `test`
/// its script.
fn package_at(path: &str, version: &str, test: &str) -> String {
    let name = path
        .strip_suffix("/package.json")
        .and_then(|dir| dir.rsplit('/').next())
        .unwrap_or("poyetik");
    format!(
        "{{\n  \"name\": \"@poyetik/{name}\",\n  \"version\": \"{version}\",\n  \"scripts\": \
         {{\n    \"test\": \"{test}\"\n  }}\n}}\n"
    )
}

#[test]
fn reaches_no_package_nor_crate_through_a_package_version_commit_and_says_so() {
    let base = crate::tests::INTEGRATION_BASE.1.trim();
    let manifests = |path: &str| {
        (
            package_at(path, "0.15.0", "vitest run"),
            package_at(path, "0.16.0", "vitest run"),
        )
    };
    // The root's, which every package's checks read; an app's; a binding's, whose crate builds
    // its module.
    for path in [
        "package.json",
        "apps/roadmap/package.json",
        "bindings/audio-wasm/package.json",
    ] {
        let (before, now) = manifests(path);
        let (crates, packages, said) = selected_files(&[(path, before, now)]);
        assert_eq!(
            (crates, packages),
            (BTreeSet::new(), vec![]),
            "{path}: {said}"
        );
        assert_eq!(
            said,
            format!(
                "  the changes since {base} (merge base with origin/dev)\n{}  no change reaches \
                 a crate or a package: the gates, formatting and lints only\n",
                versions_line(path)
            ),
            "{path}"
        );
    }
}

#[test]
fn reaches_as_before_when_a_package_version_commit_changes_anything_else() {
    for (path, now, crate_reached, package_reached) in [
        (
            "package.json",
            package_at("package.json", "0.16.0", "vitest run --coverage"),
            None,
            "tooling/config",
        ),
        (
            "apps/roadmap/package.json",
            package_at(
                "apps/roadmap/package.json",
                "0.16.0",
                "vitest run --coverage",
            ),
            None,
            "apps/roadmap",
        ),
        (
            "bindings/audio-wasm/package.json",
            package_at(
                "bindings/audio-wasm/package.json",
                "0.16.0",
                "vitest run --coverage",
            ),
            Some("audio-wasm"),
            "bindings/audio-wasm",
        ),
        // A version not as every package.json writes it is no version commit.
        (
            "apps/roadmap/package.json",
            package_at("apps/roadmap/package.json", "0.16", "vitest run"),
            None,
            "apps/roadmap",
        ),
        (
            "apps/roadmap/package.json",
            package_at("apps/roadmap/package.json", "0.16.0", "vitest run")
                .replace("  \"version\": ", "  \"version\":"),
            None,
            "apps/roadmap",
        ),
    ] {
        let old = package_at(path, "0.15.0", "vitest run");
        let (crates, packages, said) = selected_files(&[(path, old, now)]);
        assert_eq!(
            (
                crate_reached.is_none_or(|name| crates.contains(name)),
                packages.contains(&package_reached)
            ),
            (true, true),
            "{path}: {said}"
        );
        assert!(
            !said.contains("versions of the workspaces"),
            "{path}: {said}"
        );
    }
}

/// Whether `steps` hold the full check's WGSL gate, once.
fn runs_the_wgsl_gate(steps: &[Step]) -> bool {
    let gates = steps
        .iter()
        .filter(|step| step.action == Action::WgslGate)
        .count();
    assert!(gates <= 1, "the WGSL gate run {gates} times");
    gates == 1
}

#[test]
fn runs_the_wgsl_gate_when_a_shader_or_the_wgsl_tools_change_and_only_then() {
    // #24 step 309 (finding C4b-20 of the fourth deep review of the WGSL proof suite): two seeds
    // without a tier passed every gate the light check ran, and only a full check's WGSL gate would
    // have refused them.
    assert!(
        runs_the_wgsl_gate(&light_steps(&BTreeSet::new(), &[], true)),
        "a shader changed"
    );
    assert!(
        !runs_the_wgsl_gate(&light_steps(&BTreeSet::from(["xtask"]), &[], false)),
        "the control: neither"
    );
    let (_crates, _packages, said, wgsl) = selected_wgsl(&["crates/visual-gpu/src/square.wgsl"]);
    assert_eq!(
        (
            wgsl,
            said.contains("  crates/visual-gpu/src/square.wgsl changed: the WGSL gate runs\n")
        ),
        (true, true),
        "a shader changed: {said}"
    );
    // A shader of no crate and no package: the WGSL gate alone runs beyond the gates,
    // formatting and lints, so the light check does not say that nothing is reached.
    let (crates, packages, alone, runs_alone) = selected_wgsl(&["example.wgsl"]);
    assert_eq!(
        (crates.is_empty(), packages.is_empty(), runs_alone),
        (true, true, true),
        "a shader of no crate nor package: {alone}"
    );
    assert!(
        !alone.contains("no change reaches"),
        "the WGSL gate is more than the gates, formatting and lints: {alone}"
    );
    let (tools, _, reader, gate) = selected_wgsl(&["tooling/wgsl/wgsl-test/src/tier.rs"]);
    assert_eq!(
        (tools.contains("wgsl-test"), gate),
        (true, true),
        "the tier reader changed, which can refuse an unchanged shader: {reader}"
    );
    // The gate's own inputs held in xtask (the invalid fixtures and the places naga refuses
    // them, the command, the tier remedy), which xtask's tests read from the constant
    // itself: the targeted review of the fixes of the fourth deep review of the WGSL proof
    // suite found a change there green in the light check and red in the full one.
    let (_, _, module, runs) = selected_wgsl(&["crates/xtask/src/wgsl.rs"]);
    assert_eq!(
        (
            runs,
            module.contains("  crates/xtask/src/wgsl.rs changed: the WGSL gate runs\n")
        ),
        (true, true),
        "the gate's inputs in xtask changed: {module}"
    );
    assert!(!selected_wgsl(&["README.md"]).3, "the control: neither");
}

/// [`selected`], and whether the light check runs the WGSL gate.
fn selected_wgsl(paths: &[&str]) -> (BTreeSet<&'static str>, Vec<&'static str>, String, bool) {
    let mut fake = crate::tests::passing();
    let diff: String = paths
        .iter()
        .map(|path| crate::tests::one_line_change(path))
        .collect();
    let _diff = fake.files.insert(
        crate::tests::diff_since(crate::tests::INTEGRATION_BASE.1.trim()),
        diff,
    );
    let mut out = Vec::new();
    let (crates, packages, wgsl) = super::light_selection(&mut fake, &mut out).expect("selected");
    (
        crates,
        packages.iter().map(|package| package.dir).collect(),
        String::from_utf8(out).expect("UTF-8"),
        wgsl,
    )
}
