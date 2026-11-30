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
        .map(|(package, _why)| package.dir)
        .collect()
}

#[test]
fn reaches_a_package_by_its_files_its_crate_its_export_or_a_package_it_uses() {
    assert_eq!(
        packages(&["apps/roadmap/board.json"], &[]),
        vec!["apps/roadmap"]
    );
    // A directory whose name merely starts like a package's is not in it.
    assert_eq!(packages(&["apps/roadmapper/x.ts"], &[]), Vec::<&str>::new());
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
            "bindings/visual-wasm",
            "bindings/web-page",
            "apps/playground"
        ]
    );
    assert_eq!(
        packages(&["tooling/wasm-build/src/x.ts"], &[]),
        vec![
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
fn runs_the_gates_formatting_and_lints_alone_when_nothing_is_reached() {
    let steps = light_steps(&BTreeSet::new(), &[]);
    let gates: Vec<Step> = crate::gates_steps().into_iter().skip(2).collect();
    for gate in &gates {
        assert!(steps.contains(gate), "{}", gate.name);
    }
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
    let steps = light_steps(&reached, &[]);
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
    let steps = light_steps(&every, &PACKAGES);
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
    let ran = pnpm(&light_steps(&BTreeSet::new(), &playground));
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
    let roadmap = pnpm(&light_steps(&BTreeSet::new(), &only("apps/roadmap")));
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
        crate::tests::diff_since(crate::tests::MAIN_BASE.1.trim()),
        diff,
    );
    let mut out = Vec::new();
    let (crates, packages) = super::light_selection(&mut fake, &mut out).expect("selected");
    (
        crates,
        packages.iter().map(|package| package.dir).collect(),
        String::from_utf8(out).expect("UTF-8"),
    )
}

#[test]
fn says_what_each_change_reaches_or_that_none_reaches_anything() {
    let base = crate::tests::MAIN_BASE.1.trim();
    assert_eq!(
        selected(&["README.md"]),
        (
            BTreeSet::new(),
            vec![],
            format!(
                "  the changes since {base} (merge base with origin/main)\n  no change reaches a crate or a package: the gates, formatting and lints only\n"
            )
        )
    );
    assert_eq!(
        selected(&["apps/roadmap/board.json"]),
        (
            BTreeSet::new(),
            vec!["apps/roadmap"],
            format!(
                "  the changes since {base} (merge base with origin/main)\n  apps/roadmap: apps/roadmap/board.json changed\n"
            )
        )
    );
}

#[test]
fn says_each_crate_a_change_reaches_with_the_path_that_reaches_it() {
    let base = crate::tests::MAIN_BASE.1.trim();
    let core = "crates/audio-core/src/lib.rs";
    let (crates, _packages, said) = selected(&[core]);
    assert_eq!(crates, BTreeSet::from(["audio-battery", "audio-core"]));
    assert!(
        said.starts_with(&format!(
            "  the changes since {base} (merge base with origin/main)\n  {core} changed: audio-battery reached\n  {core} changed: audio-core reached\n"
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
        crate::tests::diff_since(crate::tests::MAIN_BASE.1.trim()),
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
