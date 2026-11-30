//! The light check (`cargo xtask check --light`), which the pre-push hook runs: what a change
//! reaches, proven fast enough for every push, its mutants left to CI.
//!
//! It runs the static gates of the checks ([`gates_steps`]), the formatting and lints of each
//! workspace, then, for the Rust crates the changes since `main` reach ([`reached_crates`]),
//! their tests, their doc tests with each `compile_fail` code checked and their coverage, and
//! for the TypeScript packages they reach ([`reached_packages`]) their checks, the builds they
//! read first. It runs no mutation testing, Rust or TypeScript, no Miri, no conformance and
//! no fused build: a pull request's full CI run proves them before `main`. So a green light
//! check proves the changed parts' static checks, tests and coverage, and **no mutant**.
//!
//! Its steps are taken from the full check's ([`full_order`]), never typed apart, so that a
//! step changed there is changed here.

use alloc::collections::{BTreeMap, BTreeSet};

use std::io::Write;

use crate::{
    actions::{crates_metadata, read_file, say},
    changes::{Closures, Reach, changed_since, crate_builds, inputs_changed, main_base, reach},
    dependencies::{NPM_FIELDS, WORKSPACE_SCOPE},
    parts::{Part, Role, Setup},
    runner::Runner,
    steps::{
        Action, Cmd, Dir, Failure, INCLUDE_IGNORED, Step, checked_doc_tests, full_order,
        gates_steps, opening_gates, safe_message, tree_recorded_step, tree_unchanged_step,
    },
    workspace::{CargoWorkspace, Mode, PACKAGES, Package, RUST_CRATES, WASM_PACKAGES},
};

/// The files at the root of the repository that every TypeScript package's checks read: the
/// workspace's manifest, its lock file and its settings.
pub(crate) const JAVASCRIPT_ROOT_FILES: [&str; 3] =
    ["package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml"];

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

/// The packages of [`PACKAGES`] the changes reach, each with why, in their order: a package
/// one of whose files changed, every package when a file of [`JAVASCRIPT_ROOT_FILES`]
/// changed, a package built from a reached Rust crate of its name ([`WASM_PACKAGES`]), a
/// package needing the conformance export when a crate of [`conformance_exporters`]
/// is reached, and a
/// package using a reached one (`uses`: the directories of the workspace packages each
/// package's manifest depends on, which [`PACKAGES`] lists before it).
pub(crate) fn reached_packages(
    changed: &[String],
    crates: &BTreeMap<&'static str, String>,
    uses: &BTreeMap<&'static str, Vec<&'static str>>,
) -> Vec<(Package, String)> {
    let exporters = conformance_exporters();
    let shared = changed
        .iter()
        .find(|path| JAVASCRIPT_ROOT_FILES.contains(&path.as_str()));
    let mut reached: Vec<(Package, String)> = Vec::new();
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
                        reached
                            .iter()
                            .any(|(known, _)| known.dir == *used)
                            .then(|| format!("it uses {used}, reached"))
                    })
            });
        if let Some(why) = why {
            reached.push((package, why));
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

/// The crates and packages the changes since the merge base with `main` reach
/// ([`reached_crates`], [`reached_packages`]), each said on `out` with the path that reaches
/// it, or that none is. The changes are those of the working tree against the base,
/// committed or not, of tracked files (`changes::changed_since`): the pre-push hook checks
/// committed work only, refusing anything else first.
///
/// # Errors
///
/// Returns why the base, the changes, the crates or the manifests cannot be read, or stdout
/// cannot be written.
pub(crate) fn light_selection(
    runner: &mut dyn Runner,
    out: &mut dyn Write,
) -> Result<(BTreeSet<&'static str>, Vec<Package>), Failure> {
    let (base, against) = main_base(runner, "the changes of the light check")?;
    let changed = changed_since(runner, &base)?;
    let builds = crate_builds(&crates_metadata(runner)?)?;
    let reach = reach(runner, &base, changed.iter().map(String::as_str), &builds);
    say(
        out,
        &format!("  the changes since {base} (merge base with {against})"),
    )?;
    let crates = reached_crates(&changed, &reach, &builds.closures);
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
    let packages = reached_packages(&changed, &crates, &package_uses(&manifests)?);
    for (package, why) in &packages {
        say(out, &safe_message(&format!("  {}: {why}", package.dir)))?;
    }
    if crates.is_empty() && packages.is_empty() {
        say(
            out,
            "  no change reaches a crate or a package: the gates, formatting and lints only",
        )?;
    }
    Ok((
        crates.into_keys().collect(),
        packages.into_iter().map(|(package, _)| package).collect(),
    ))
}

/// The steps of the light check for `crates` and `packages`, after its opening gates: the
/// tree recorded; the static gates ([`gates_steps`], but the opening gates, which the light
/// check ran first); the formatting and lints of each workspace; for the crates of each workspace in
/// `crates`, their tests and their doc tests with each `compile_fail` code checked; the
/// coverage of `crates`; the JavaScript setup and the builds `packages` read, then their
/// checks; the tree unchanged.
#[must_use]
pub(crate) fn light_steps(crates: &BTreeSet<&str>, packages: &[Package]) -> Vec<Step> {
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
    // Formatting and lints: the commands of the full check's static steps that are no gate,
    // its tests and the GPU's time apart.
    steps.extend(
        full.iter()
            .filter(|(role, step)| {
                *role == Role::Proof(Part::Rust)
                    && matches!(&step.action, Action::Run(cmd)
                        if matches!(cmd.args.first().map(String::as_str), Some("fmt" | "clippy")))
            })
            .map(|(_, step)| step.clone()),
    );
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
        let mut tests: Vec<&str> = vec!["test"];
        tests.extend(&selection);
        tests.extend(["--locked", "--", INCLUDE_IGNORED]);
        steps.push(Step {
            name: format!("Rust tests of the crates reached: {}", names.join(", ")),
            action: Action::Run(Cmd::new("cargo", &tests, Dir::Root)),
        });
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
        let built: Vec<&str> = packages
            .iter()
            .flat_map(|package| package.needs)
            .filter_map(|need| {
                if let Setup::Build(dir) = need {
                    Some(*dir)
                } else {
                    None
                }
            })
            .collect();
        steps.extend(
            full.iter()
                .filter(|(role, step)| {
                    *role == Role::Setup(Setup::JavaScript)
                        || matches!(role, Role::Setup(Setup::Build(dir)) if built.contains(dir))
                        || matches!(role, Role::Proof(Part::Package(package))
                            if packages.contains(package) && package_check(package, step))
                })
                .map(|(_, step)| step.clone()),
        );
    }
    steps.push(tree_unchanged_step());
    steps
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
