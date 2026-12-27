//! The light check (`cargo xtask check --light`), which the pre-push hook runs: the checks of
//! what a change reaches, its mutants left to CI.
//!
//! It runs the static gates of the checks ([`gates_steps`]), among them the build of each
//! mutant of the root's and the GPU workspace's lines changed since the merge base, none
//! tested, which refuses an unviable one left unreviewed, and the formatting and lints of each
//! workspace; then, for the Rust crates the changes since their merge base with the
//! integration branch reach ([`reached_crates`]),
//! their builds for the targets the full check builds them for (the libraries' portability, the
//! native code of each architecture), their tests, their doc tests with each `compile_fail`
//! code checked, and their coverage; and, for the TypeScript packages they reach
//! ([`reached_packages`]), every setup they need (the builds they read, the conformance
//! export), their checks, and their coverage with every source measured or reviewed; and the
//! WGSL gate when a shader, the gate's own module or the WGSL tools changed. It tests no
//! mutant, Rust or TypeScript, and runs no Miri, no conformance, no fused build, no GPU time
//! benchmark and no fuzzing of the WGSL tools: a pull request's CI run proves them (every
//! mutant on a pull request into `main`, those of its changes on one into the integration
//! branch). So a green light check proves the changed parts' static checks, builds, tests and
//! coverage, and every unviable mutant of their changed lines in those two workspaces reviewed,
//! but **no mutant killed**.
//!
//! It selects crates by `--package`, so cargo unifies their features over the selection,
//! neither over the workspace (the full check's tests) nor over each crate alone (its
//! coverage). A Cargo file or a `package.json` changed in the versions of the workspaces' own
//! crates and packages alone, as a version commit changes it, reaches no crate or package, for
//! the reason it widens no mutation testing
//! ([`version_change`](crate::changes::version_change)). What a change reaches follows
//! paths, so two changes reach less than they affect, both left to CI: a change of the
//! workspace's lint table reaches no crate (`reach`), and Clippy builds no doc test, so the
//! doc tests of a crate otherwise unchanged do not run under the new lints; and a change of
//! xtask's description of a package (its checks, its setups) reaches xtask alone, so the
//! package's changed checks do not run.
//!
//! Its steps are taken from the full check's ([`full_order`]), never typed apart, so that a
//! step changed there is changed here.

use alloc::collections::{BTreeMap, BTreeSet};

use std::io::Write;

use crate::{
    actions::{crates_metadata, read_file, say},
    changes::{
        Closures, Reach, changed_since, crate_builds, inputs_changed, integration_base, reach,
        say_versions_alone, widening_paths,
    },
    dependencies::{NPM_FIELDS, WORKSPACE_SCOPE},
    parts::{Part, Role, Setup},
    runner::Runner,
    steps::{
        Action, Cmd, Failure, Step, checked_doc_tests, full_order, gates_steps, opening_gates,
        safe_message, tests_step, tree_recorded_step, tree_unchanged_step,
    },
    wgsl::SHADERS,
    workspace::{
        ApartWorkspace, CargoWorkspace, Mode, PACKAGES, Package, RUST_CRATES, WASM_PACKAGES,
        pathspec_matches, ts_sources,
    },
};

/// The files at the root of the repository that every TypeScript package's checks read: the
/// workspace's manifest, its lock file and its settings.
pub(crate) const JAVASCRIPT_ROOT_FILES: [&str; 3] =
    ["package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml"];

/// The directories of the repository's shared data (the specifications and their vectors,
/// the conformance corpus), which TypeScript tests read as Rust tests do: no package declares
/// the files it reads there (#24 step 214), so a change under one reaches every package.
pub(crate) const SHARED_DATA_DIRS: [&str; 2] = ["spec/", "conformance/"];

/// The package whose tests read the repository beyond its own files and the shared data: the
/// shared policy, which lints every tracked TypeScript and JavaScript source with its
/// package's configuration, matches every reviewed message of a runtime against the tests,
/// and reads the titles of [`POLICY_READS`]. A change of one of those reaches it, but not the
/// packages using it, whose code did not change.
pub(crate) const POLICY_PACKAGE: &str = "tooling/config";

/// The files outside the TypeScript and JavaScript sources that [`POLICY_PACKAGE`]'s tests
/// read: the rules its lint messages cite by title.
pub(crate) const POLICY_READS: [&str; 1] = ["CLAUDE.md"];

/// The crates the conformance export runs ([`Setup::ConformanceExport`]): each crate its
/// steps name after `--package`, once, in order of their names, read from the full check's
/// steps, so that a package needing
/// the export is reached when one of them is.
pub(crate) fn conformance_exporters() -> Vec<String> {
    full_order(Mode::Full {
        jobs: core::num::NonZeroUsize::MIN,
    })
    .into_iter()
    .filter(|(role, _)| *role == Role::Setup(Setup::ConformanceExport))
    .filter_map(|(_, step)| {
        if let Action::Run(cmd) = step.action {
            Some(cmd.args)
        } else {
            None
        }
    })
    .flat_map(|args| {
        args.windows(2)
            .filter_map(|pair| match pair {
                [flag, name] if flag == "--package" => Some(name.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    })
    .collect::<BTreeSet<_>>()
    .into_iter()
    .collect()
}

/// The crates of [`RUST_CRATES`] the changed paths `changed` reach, each with the first path
/// that reaches it: every crate when `reach` widens to everything; else each crate `reach`
/// widens to (a manifest, a lock entry or shared test code it builds), and each crate one of
/// whose test inputs changed ([`inputs_changed`]: a file of a crate it builds, itself
/// included, or of its declared test data), so that every crate depending on a changed one is
/// reached with it.
pub(crate) fn reached_crates(
    changed: &[String],
    reach: &Reach,
    closures: &Closures,
) -> BTreeMap<&'static str, String> {
    let widened = match reach {
        Reach::Everything { path, .. } => {
            return RUST_CRATES
                .iter()
                .map(|krate| (krate.name, path.clone()))
                .collect();
        }
        Reach::Crates(widened) => widened,
    };
    RUST_CRATES
        .iter()
        .filter_map(|krate| {
            widened
                .get(krate.name)
                .cloned()
                .or_else(|| {
                    changed
                        .iter()
                        .find(|path| inputs_changed(krate, path, closures))
                        .cloned()
                })
                .map(|path| (krate.name, path))
        })
        .collect()
}

/// The packages of [`PACKAGES`] the changes reach, each with the first reason that holds, in
/// their order: every package when a file of [`JAVASCRIPT_ROOT_FILES`] or under
/// [`SHARED_DATA_DIRS`] changed; a package one of whose files changed; a package built from
/// a reached Rust crate of its name ([`WASM_PACKAGES`]); a package needing the conformance
/// export when a crate of [`conformance_exporters`] is reached; a package using one reached
/// by any of these reasons (`uses`: the directories of the workspace packages each
/// package's manifest depends on, which [`PACKAGES`] lists before it); and, when none of
/// these holds, [`POLICY_PACKAGE`] when a file its tests read changed, which reaches no
/// package using it.
pub(crate) fn reached_packages(
    changed: &[String],
    crates: &BTreeMap<&'static str, String>,
    uses: &BTreeMap<&'static str, Vec<&'static str>>,
) -> Vec<(Package, String)> {
    let exporters = conformance_exporters();
    let shared = changed.iter().find(|path| {
        JAVASCRIPT_ROOT_FILES.contains(&path.as_str())
            || SHARED_DATA_DIRS.iter().any(|dir| path.starts_with(dir))
    });
    let mut reached: Vec<(Package, String)> = Vec::new();
    // The packages reached by a change of their code or of what they build on, which reach in
    // turn every package using them; the shared policy reached only by what it reads is not.
    let mut changed_code: Vec<&str> = Vec::new();
    let policy_read = changed.iter().find(|path| {
        POLICY_READS.contains(&path.as_str())
            || ts_sources()
                .iter()
                .any(|pattern| pathspec_matches(pattern, path))
    });
    for package in PACKAGES {
        let crate_name = package
            .dir
            .rsplit_once('/')
            .map_or(package.dir, |(_, name)| name);
        let why = shared
            .map(|path| format!("{path} changed"))
            .or_else(|| {
                changed
                    .iter()
                    .find(|path| {
                        path.strip_prefix(package.dir)
                            .is_some_and(|rest| rest.starts_with('/'))
                    })
                    .map(|path| format!("{path} changed"))
            })
            .or_else(|| {
                WASM_PACKAGES
                    .contains(&crate_name)
                    .then(|| crates.get(crate_name))
                    .flatten()
                    .map(|path| format!("its module's crate {crate_name} is reached by {path}"))
            })
            .or_else(|| {
                package
                    .needs
                    .contains(&Setup::ConformanceExport)
                    .then(|| {
                        crates
                            .iter()
                            .find(|(name, _)| exporters.iter().any(|exporter| exporter == *name))
                    })
                    .flatten()
                    .map(|(name, path)| {
                        format!("the conformance export's crate {name} is reached by {path}")
                    })
            })
            .or_else(|| {
                uses.get(package.dir)
                    .into_iter()
                    .flatten()
                    .find_map(|used| {
                        changed_code
                            .contains(used)
                            .then(|| format!("it uses {used}, reached"))
                    })
            });
        if let Some(why) = why {
            changed_code.push(package.dir);
            reached.push((package, why));
        } else if let Some(path) = policy_read.filter(|_| package.dir == POLICY_PACKAGE) {
            reached.push((package, format!("its tests read {path}, changed")));
        }
    }
    reached
}

/// The workspace packages each package of `manifests` uses: the directories of the packages
/// of [`PACKAGES`] its manifest (`package.json`, given with its package) depends on in any
/// section of dependencies ([`NPM_FIELDS`]), by their names ([`WORKSPACE_SCOPE`]).
///
/// # Errors
///
/// Returns a manifest that is not JSON or has no `name`, or a dependency of the workspace's
/// scope that no package of `manifests` is.
pub(crate) fn package_uses(
    manifests: &[(Package, String)],
) -> Result<BTreeMap<&'static str, Vec<&'static str>>, Failure> {
    let mut named: Vec<(String, &'static str, Vec<String>)> = Vec::new();
    for (package, manifest) in manifests {
        let path = format!("{}/package.json", package.dir);
        let json: serde_json::Value = serde_json::from_str(manifest)
            .map_err(|error| Failure::from(format!("{path}: invalid manifest: {error}")))?;
        let name = json
            .get("name")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| Failure::from(format!("{path}: no `name`")))?;
        let used = NPM_FIELDS
            .iter()
            .filter_map(|section| json.get(section).and_then(serde_json::Value::as_object))
            .flat_map(serde_json::Map::keys)
            .filter(|dependency| dependency.starts_with(WORKSPACE_SCOPE))
            .cloned()
            .collect();
        named.push((name.to_owned(), package.dir, used));
    }
    named
        .iter()
        .map(|(_, dir, used)| {
            let dirs = used
                .iter()
                .map(|dependency| {
                    named
                        .iter()
                        .find(|(name, _, _)| name == dependency)
                        .map(|(_, used_dir, _)| *used_dir)
                        .ok_or_else(|| {
                            Failure::from(format!(
                                "{dir}/package.json: depends on {dependency}, which is no package of the checks"
                            ))
                        })
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok((*dir, dirs))
        })
        .collect()
}

/// The crates and packages the changes since the merge base with the integration branch
/// ([`integration_base`]) reach ([`reached_crates`],
/// [`reached_packages`]), each said on `out` with the path that reaches it, or that none is; and
/// whether the WGSL gate runs: a tracked `.wgsl` file or the gate's own module
/// ([`GATE_SOURCE`](crate::wgsl::GATE_SOURCE)) changed, each said, or a crate of the WGSL tools
/// workspace is reached, whose reader can refuse a shader unchanged. The changes are those of the
/// working tree against the base, committed or not, of tracked files (`changes::changed_since`):
/// the pre-push hook checks committed work only, refusing anything else first.
///
/// # Errors
///
/// Returns why the base, the changes, the crates or the manifests cannot be read, or stdout
/// cannot be written.
pub(crate) fn light_selection(
    runner: &mut dyn Runner,
    out: &mut dyn Write,
) -> Result<(BTreeSet<&'static str>, Vec<Package>, bool), Failure> {
    let (base, against) = integration_base(runner, "the changes of the light check")?;
    let changed = changed_since(runner, &base)?;
    let builds = crate_builds(&crates_metadata(runner)?)?;
    // A Cargo file or a `package.json` changed in the versions of the workspaces' own crates
    // and packages alone reaches no crate or package, as it widens no mutation testing: no
    // code a test runs reads the version (`version_change`).
    let (reaching, versions) = widening_paths(runner, &base, changed.iter().map(String::as_str));
    let reach = reach(runner, &base, reaching.iter().copied(), &builds);
    say(
        out,
        &format!("  the changes since {base} (merge base with {against})"),
    )?;
    say_versions_alone(out, &versions)?;
    let reaching: Vec<String> = reaching.into_iter().map(str::to_owned).collect();
    let crates = reached_crates(&reaching, &reach, &builds.closures);
    for (name, path) in &crates {
        say(
            out,
            &safe_message(&format!("  {path} changed: {name} reached")),
        )?;
    }
    let manifests = PACKAGES
        .iter()
        .map(|package| {
            read_file(runner, &format!("{}/package.json", package.dir)).map(|text| (*package, text))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let packages = reached_packages(&reaching, &crates, &package_uses(&manifests)?);
    for (package, why) in &packages {
        say(out, &safe_message(&format!("  {}: {why}", package.dir)))?;
    }
    // A shader changed, the gate's own inputs held in xtask, or the tools that read a shader,
    // which can refuse one unchanged (a tier reader made stricter): the WGSL gate runs.
    let shaders: Vec<&String> = changed
        .iter()
        .filter(|path| pathspec_matches(SHADERS, path) || *path == crate::wgsl::GATE_SOURCE)
        .collect();
    for path in &shaders {
        say(
            out,
            &safe_message(&format!("  {path} changed: the WGSL gate runs")),
        )?;
    }
    let wgsl = !shaders.is_empty()
        || RUST_CRATES.iter().any(|krate| {
            krate.workspace == CargoWorkspace::Apart(ApartWorkspace::Wgsl)
                && crates.contains_key(krate.name)
        });
    if crates.is_empty() && packages.is_empty() && !wgsl {
        say(
            out,
            "  no change reaches a crate or a package: the gates, formatting and lints only",
        )?;
    }
    Ok((
        crates.into_keys().collect(),
        packages.into_iter().map(|(package, _)| package).collect(),
        wgsl,
    ))
}

/// The steps of the light check for `crates` and `packages`, after its opening gates: the
/// tree recorded; the static gates ([`gates_steps`], but the opening gates, which the light
/// check ran first); the formatting and lints of each workspace; the builds of the full
/// check's Rust part that build a crate of `crates` (the libraries for each portability
/// target, the native code for each architecture); the WGSL gate when `wgsl`
/// ([`Action::WgslGate`]); for the crates of each workspace in
/// `crates`, their tests ([`tests_step`] narrowed to them), then, after the proof
/// that rustdoc checks the error codes ([`Action::DocCodesChecked`]), their doc tests with
/// each `compile_fail` code checked; the coverage of `crates`; the JavaScript setup and every
/// setup `packages` need (the builds they read, the conformance export), then their checks
/// and their coverage, every source measured or reviewed ([`Action::TypeScriptCoverageGate`]);
/// the tree unchanged.
#[must_use]
pub(crate) fn light_steps(crates: &BTreeSet<&str>, packages: &[Package], wgsl: bool) -> Vec<Step> {
    let full = full_order(Mode::Full {
        jobs: core::num::NonZeroUsize::MIN,
    });
    let mut steps = vec![tree_recorded_step()];
    let opening = opening_gates();
    steps.extend(
        gates_steps()
            .into_iter()
            .filter(|step| !opening.contains(step)),
    );
    // Formatting, lints and the builds of the reached crates: the commands of the full
    // check's Rust part that format, lint, or build a crate of `crates`; its tests, its
    // documentation (a gate) and the GPU's time benchmark (a measure) apart.
    steps.extend(
        full.iter()
            .filter(|(role, step)| {
                *role == Role::Proof(Part::Rust)
                    && matches!(&step.action, Action::Run(cmd) if match cmd.args.first().map(String::as_str) {
                        Some("fmt" | "clippy") => true,
                        Some("build") => builds_a_crate_of(cmd, crates),
                        _ => false,
                    })
            })
            .map(|(_, step)| step.clone()),
    );
    // The WGSL gate, which builds and runs wgsl-test, so that no static gate holds it: the
    // full check's step.
    if wgsl {
        steps.extend(
            full.iter()
                .filter(|(_, step)| step.action == Action::WgslGate)
                .map(|(_, step)| step.clone()),
        );
    }
    let mut codes_checked = false;
    for workspace in CargoWorkspace::ALL {
        let names: Vec<&str> = RUST_CRATES
            .iter()
            .filter(|krate| krate.workspace == workspace && crates.contains(krate.name))
            .map(|krate| krate.name)
            .collect();
        if names.is_empty() {
            continue;
        }
        let mut selection: Vec<&str> = workspace.manifest_args().to_vec();
        for name in &names {
            selection.extend(["--package", name]);
        }
        steps.push(narrowed_tests(workspace, &names));
        if !codes_checked {
            codes_checked = true;
            steps.push(Step {
                name: "rustdoc checks the error code of each compile_fail doc test".to_owned(),
                action: Action::DocCodesChecked,
            });
        }
        steps.push(Step {
            name: format!(
                "Rust doc tests of the crates reached, the error code of each compile_fail checked: {}",
                names.join(", ")
            ),
            action: Action::Run(checked_doc_tests(workspace, &selection, &[])),
        });
    }
    // Coverage: the full check's, its crates' steps for the reached crates only.
    steps.extend(
        full.iter()
            .filter(|(role, step)| {
                *role == Role::Proof(Part::Coverage)
                    && !matches!(&step.action, Action::Coverage(coverage) if !crates.contains(coverage.krate.name))
            })
            .map(|(_, step)| step.clone()),
    );
    if !packages.is_empty() {
        let needs: Vec<Setup> = packages
            .iter()
            .flat_map(|package| package.needs.iter().copied())
            .chain([Setup::JavaScript])
            .collect();
        // A setup step already run (the frozen install, a static gate) is not run again.
        let setup_and_checks: Vec<Step> = full
            .iter()
            .filter(|(role, step)| {
                matches!(role, Role::Setup(setup) if needs.contains(setup) && !steps.contains(step))
                    || matches!(role, Role::Proof(Part::Package(package))
                        if packages.contains(package) && package_check(package, step))
            })
            .map(|(_, step)| step.clone())
            .collect();
        steps.extend(setup_and_checks);
        steps.extend(packages.iter().map(|package| Step {
            name: format!(
                "TypeScript coverage of {}, every source measured or reviewed",
                package.dir
            ),
            action: Action::TypeScriptCoverageGate(*package),
        }));
    }
    steps.push(tree_unchanged_step());
    steps
}

/// The full check's tests of `workspace` ([`tests_step`]), of the crates `names` only: its
/// `--workspace` replaced by a `--package` of each.
fn narrowed_tests(workspace: CargoWorkspace, names: &[&str]) -> Step {
    let selection: Vec<&str> = names.iter().flat_map(|name| ["--package", name]).collect();
    let mut step = tests_step(workspace, &selection);
    step.name = format!("{}, of the crates reached: {}", step.name, names.join(", "));
    step
}

/// Whether `cmd` names a crate of `crates` after a `--package`.
fn builds_a_crate_of(cmd: &Cmd, crates: &BTreeSet<&str>) -> bool {
    cmd.args
        .windows(2)
        .any(|pair| matches!(pair, [flag, name] if flag == "--package" && crates.contains(name.as_str())))
}

/// Whether `step` of `package`'s steps runs one of its checks' scripts, as
/// `pnpm run <script>`: every command of a package's steps runs pnpm, and only its checks
/// with these arguments, never its mutation testing (`pnpm exec stryker run`); its gates
/// over its reports, which read a mutation report the light check does not write, run no
/// command.
fn package_check(package: &Package, step: &Step) -> bool {
    matches!(&step.action, Action::Run(cmd)
        if package.checks.iter().any(|script| cmd.args == ["run", script]))
}

#[cfg(test)]
#[path = "light_tests.rs"]
mod tests;
