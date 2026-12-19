//! The dependency register, the pins of bit-defining dependencies and the audio library's isolation.

use alloc::collections::BTreeMap;
use alloc::collections::BTreeSet;

use crate::{
    math_layer::{cargo_packages, dependencies_of, workspace_dependency, workspace_root},
    reviews::{compare_reviews, count},
    steps::{Cmd, Dir, Failure, step_verdict, verdict},
    vendored::VENDORED_CRATES,
    workspace::ApartWorkspace,
    workspace::{CargoWorkspace, Checked, CrateRole, Extent, LIBRARIES, Library, crates_in},
};

/// The exact Cargo configuration of the repository: an alias, nothing else.
///
/// Build flags (`rustflags`) could lift any lint of the workspace in every crate, and an
/// unlocked alias would rewrite a stale `Cargo.lock` before the checks.
pub const CARGO_CONFIG: &str = "[alias]
# The single entry point for project automation: cargo xtask check runs every check.
xtask = \"run --package xtask --locked --quiet --\"
";

/// The reviewed direct dependencies of every part, each with its reason.
pub const DEPENDENCIES_REVIEWED: &str = "dependencies.txt";

/// The fields of a `package.json` that declare dependencies.
pub const NPM_FIELDS: [&str; 4] = [
    "dependencies",
    "devDependencies",
    "peerDependencies",
    "optionalDependencies",
];

/// The scope of the workspace's own packages: a package of the workspace is named under it
/// and linked with a `workspace:` version, both or neither (checked by [`dependency_gate`]).
pub(crate) const WORKSPACE_SCOPE: &str = "@poyetik/";

/// The register of the third-party code that runs at build time: every build script and
/// procedural macro of a crate a Cargo workspace builds, at its exact version, with what it
/// does.
pub const BUILD_TIME_REVIEWED: &str = "build-time-code.txt";

/// The command listing every crate `workspace` builds, its dependencies' included, with
/// their targets.
#[must_use]
pub fn resolved_metadata_command(workspace: impl Into<Checked>) -> Cmd {
    let workspace = workspace.into();
    Cmd::new(
        "cargo",
        &[
            &["metadata", "--format-version", "1", "--locked"],
            workspace.manifest_args(),
        ]
        .concat(),
        Dir::Root,
    )
}

/// What the review of each procedural macro states, one of them ([`build_time_gate`]): that
/// it reads no version of the crate it expands in, or that it expands in no crate of either
/// workspace, only in third-party crates, whose versions a version commit leaves. A
/// procedural macro expands with the environment of the crate it expands in, which rustc
/// does not record, so only its review holds that a version commit changes nothing it
/// generates ([`version_change`](crate::changes::version_change)).
pub(crate) const MACRO_VERSION_CLAUSES: [&str; 2] = [
    "reads no CARGO_PKG_VERSION of the crate it expands in",
    "expands in no crate of either workspace",
];

/// Checks that every third-party build script and procedural macro is reviewed.
///
/// Each crate a workspace builds that runs code at build time, a build script or a
/// procedural macro, is reviewed in `reviewed` ([`BUILD_TIME_REVIEWED`]) at its exact
/// version, and every review is current: `metadata` holds each
/// workspace's resolved metadata ([`resolved_metadata_command`]). A crate several workspaces
/// build is reviewed once; the workspaces' own crates are reviewed as code, but a vendored
/// crate (`VENDORED_CRATES`), a local package of third-party code, is reviewed here as the
/// published crate it copies. The review of
/// each procedural macro states one of `MACRO_VERSION_CLAUSES`: the words are checked,
/// what they say is review.
///
/// # Errors
///
/// Returns every unreviewed one, every stale review, every review without a reason and
/// every review of a procedural macro without one of `MACRO_VERSION_CLAUSES`, or why a
/// workspace's metadata cannot be read.
pub fn build_time_gate(metadata: &[String], reviewed: &str) -> Result<(), Failure> {
    let mut found = BTreeSet::new();
    for listed in metadata {
        let json: serde_json::Value = serde_json::from_str(listed)
            .map_err(|error| Failure::from(format!("invalid cargo metadata: {error}")))?;
        let packages = json
            .get("packages")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter(|package| {
                package
                    .get("source")
                    .is_some_and(|source| !source.is_null())
                    || package
                        .get("manifest_path")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|manifest| {
                            VENDORED_CRATES.iter().any(|vendored| {
                                manifest.ends_with(&format!("/{}/Cargo.toml", vendored.dir))
                            })
                        })
            });
        for package in packages {
            let field = |key: &str| {
                package
                    .get(key)
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
            };
            let kinds = package
                .get("targets")
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|target| target.get("kind").and_then(serde_json::Value::as_array))
                .flatten()
                .filter_map(serde_json::Value::as_str);
            for kind in kinds {
                let what = match kind {
                    "custom-build" => "build script",
                    "proc-macro" => "proc macro",
                    _ => continue,
                };
                let _new = found.insert(format!("{}@{} ({what})", field("name"), field("version")));
            }
        }
    }
    let mut problems = Vec::new();
    compare_reviews(&count(found), Extent::Complete, reviewed, &mut problems);
    for (entry, reason) in reviewed.lines().filter_map(|line| line.split_once(" -- ")) {
        if entry.ends_with(" (proc macro)")
            && !MACRO_VERSION_CLAUSES
                .iter()
                .any(|clause| reason.contains(clause))
        {
            let [reads, expands] = MACRO_VERSION_CLAUSES;
            problems.push(format!(
                "{entry}: its review states neither that it {reads} nor that it {expands}"
            ));
        }
    }
    verdict(
        &format!(
            "code third-party crates run at build time must be reviewed in {BUILD_TIME_REVIEWED}"
        ),
        problems,
    )
}

/// The release line of a crate's `version`, as Cargo reads compatibility: its major
/// version, its minor one below 1.0, its patch one below 0.1.
pub(crate) fn release_line(version: &str) -> &str {
    let mut ends = version.match_indices('.').map(|(at, _)| at);
    let (first, second) = (ends.next(), ends.next());
    let end = if !version.starts_with("0.") {
        first
    } else if !version.starts_with("0.0.") {
        second
    } else {
        None
    };
    end.and_then(|end| version.get(..end)).unwrap_or(version)
}

/// The third-party crates of a workspace's resolved metadata
/// ([`resolved_metadata_command`]), each name with every version its lock file resolves.
///
/// # Errors
///
/// Returns why the metadata cannot be read.
fn resolved_versions(metadata: &str) -> Result<BTreeMap<String, BTreeSet<String>>, Failure> {
    let json: serde_json::Value = serde_json::from_str(metadata)
        .map_err(|error| Failure::from(format!("invalid cargo metadata: {error}")))?;
    let mut versions: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for package in json
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|package| {
            package
                .get("source")
                .is_some_and(|source| !source.is_null())
        })
    {
        let field = |key: &str| {
            package
                .get(key)
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let _new = versions
            .entry(field("name"))
            .or_default()
            .insert(field("version"));
    }
    Ok(versions)
}

/// Checks that the crates the workspace `leading` and the workspace apart `workspace` both
/// resolve are at one version in both lock files.
///
/// `leading` comes with its resolved metadata, and `resolved` is `workspace`'s
/// ([`resolved_metadata_command`]); the check runs for every pair of workspaces, the earlier
/// of [`CargoWorkspace::ALL`] leading, so that every lock file is held to every other.
/// Every third-party crate both resolve has a version in common, and the same version in
/// each release line both resolve (`release_line`: `syn` 3 in both and 2 in the workspace
/// apart alone passes), so that a dependency updated in one lock file alone (a proposal of
/// Dependabot's for one directory) is refused: the two workspaces' tests then explore the
/// same cases (`proptest`, `rand`), and a dependency of a bit-defining crate the workspace
/// apart shares stays what the root's checks proved.
///
/// # Errors
///
/// Returns every crate whose versions differ, with both, or why the metadata cannot be
/// read.
pub fn shared_versions_gate(
    (leading, metadata): (CargoWorkspace, &str),
    workspace: ApartWorkspace,
    resolved: &str,
) -> Result<(), Failure> {
    let (root, theirs) = (resolved_versions(metadata)?, resolved_versions(resolved)?);
    let mut problems = Vec::new();
    for (name, held) in &root {
        let Some(other) = theirs.get(name) else {
            continue;
        };
        let lines = |versions: &BTreeSet<String>| -> BTreeMap<String, String> {
            versions
                .iter()
                .map(|version| (release_line(version).to_owned(), version.clone()))
                .collect()
        };
        let (held_lines, other_lines) = (lines(held), lines(other));
        let apart = held.is_disjoint(other)
            || held_lines
                .iter()
                .any(|(line, version)| other_lines.get(line).is_some_and(|of| of != version));
        if apart {
            let joined = |versions: &BTreeSet<String>| {
                versions.iter().cloned().collect::<Vec<_>>().join(" and ")
            };
            problems.push(format!(
                "{name}: {} resolves {}, {} {}: {}",
                leading.lock(),
                joined(held),
                workspace.lock(),
                joined(other),
                alignment_remedy(name, (leading, workspace), (held, &held_lines), other)
            ));
        }
    }
    verdict(
        &format!(
            "the crates the {} and the {} resolve must be at one version in both lock files",
            leading.name(),
            workspace.name()
        ),
        problems,
    )
}

/// How to bring the versions `other` of the crate `name` the workspace apart `workspace` resolves
/// to those of the leading workspace's, `held` (`held_lines` by release line): one exact command
/// per version apart, the leading one's first. A version of a release line the leading workspace
/// resolves meets its version in it, the newer of the two: the workspace apart's updated when the
/// leading one's is newer, the leading one's when it is older. Each runs `cargo update` with the
/// version it changes and the one it sets, never a placeholder. With no line in common, no command:
/// `cargo update --precise` refuses a version outside a requirement's line, so the workspace
/// resolving the older of the two newest is told to bring it to the newer's line: by raising its
/// requirement on the crate, or, for a crate it resolves only through another, by updating the
/// crate requiring it.
fn alignment_remedy(
    name: &str,
    (leading, workspace): (CargoWorkspace, ApartWorkspace),
    (held, held_lines): (&BTreeSet<String>, &BTreeMap<String, String>),
    other: &BTreeSet<String>,
) -> String {
    let apart: Vec<(&String, &String)> = other
        .difference(held)
        .filter_map(|version| Some((version, held_lines.get(release_line(version))?)))
        .collect();
    if apart.is_empty() {
        let (root, theirs) = (newest(held), newest(other));
        let (older, which, newer) = if version_order(root, theirs).is_lt() {
            (root, leading.name(), theirs)
        } else {
            (theirs, workspace.name(), root)
        };
        return format!(
            "no release line is common to both: bring the {which}'s {older} to \
             {newer}'s release line (raise its requirement on the crate, or update the crate \
             requiring it), or move both workspaces to one line at once"
        );
    }
    let (mut root, mut apart_commands) = (Vec::new(), Vec::new());
    for (version, target) in apart {
        if version_order(version, target).is_gt() {
            root.push(precise_update(leading, name, target, version));
        } else {
            apart_commands.push(precise_update(workspace.into(), name, version, target));
        }
    }
    root.extend(apart_commands);
    format!("bring them to one version {}", root.join(" and "))
}

/// The hint that moves the crate `name` from `from` to `to` in the lock file of `workspace`:
/// the root's from the root, as a cargo command there is run, and another's by its manifest,
/// from any directory of the repository.
fn precise_update(workspace: CargoWorkspace, name: &str, from: &str, to: &str) -> String {
    match workspace {
        CargoWorkspace::Root => format!(
            "(see: cargo update --manifest-path \"$(git rev-parse --show-toplevel)/Cargo.toml\" \
             -p {name}@{from} --precise {to})"
        ),
        CargoWorkspace::Apart(apart) => format!(
            "(see: cargo update --manifest-path \"$(git rev-parse --show-toplevel)/{}/Cargo.toml\" \
             -p {name}@{from} --precise {to})",
            apart.dir()
        ),
    }
}

/// The newest of `versions`, none of which is empty: a crate both workspaces resolve.
fn newest(versions: &BTreeSet<String>) -> &str {
    versions
        .iter()
        .max_by(|first, second| version_order(first, second))
        .map_or("", String::as_str)
}

/// The order of two crate versions, Semantic Versioning's precedence: a pre-release is below its
/// release, its parts compared as numbers below words, and build metadata orders nothing.
fn version_order(one: &str, other: &str) -> core::cmp::Ordering {
    /// The parts of `text` between its dots, in an order.
    fn parts(text: &str) -> Vec<(bool, u64, &str)> {
        text.split('.')
            .map(|part| {
                part.parse()
                    .map_or((true, 0, part), |number| (false, number, ""))
            })
            .collect()
    }
    let precedence = |version| {
        let (version, _) = str::split_once(version, '+').unwrap_or((version, ""));
        let (numbers, pre) = version.split_once('-').unwrap_or((version, ""));
        (parts(numbers), pre.is_empty(), parts(pre))
    };
    precedence(one).cmp(&precedence(other))
}

/// The command listing the crates of `workspace` and their direct dependencies.
#[must_use]
pub fn metadata_command(workspace: impl Into<Checked>) -> Cmd {
    let workspace = workspace.into();
    Cmd::new(
        "cargo",
        &[
            &["metadata", "--format-version", "1", "--no-deps", "--locked"],
            workspace.manifest_args(),
        ]
        .concat(),
        Dir::Root,
    )
}

/// The metadata of every workspace as one.
///
/// The root's ([`metadata_command`] of [`CargoWorkspace::Root`]), its packages followed by
/// those of each other workspace, so that every gate reading the crates sees them all,
/// paths relative to the root's. The
/// root's text unchanged when the others add no package, or when it holds no list of
/// packages, which the gates reading it then refuse in their own words.
///
/// # Errors
///
/// Returns why a text is not the metadata cargo writes: not JSON, or another workspace's
/// without its list of packages.
pub fn merged_metadata(root: &str, others: &[String]) -> Result<String, Failure> {
    let parse = |text: &str| -> Result<serde_json::Value, Failure> {
        serde_json::from_str(text)
            .map_err(|error| Failure::from(format!("invalid cargo metadata: {error}")))
    };
    let mut added = Vec::new();
    for other in others {
        added.extend(
            parse(other)?
                .get("packages")
                .and_then(serde_json::Value::as_array)
                .cloned()
                .ok_or_else(|| Failure::from("cargo metadata without its packages".to_owned()))?,
        );
    }
    if added.is_empty() {
        return Ok(root.to_owned());
    }
    let mut merged = parse(root)?;
    match merged
        .get_mut("packages")
        .and_then(serde_json::Value::as_array_mut)
    {
        Some(packages) => packages.extend(added),
        None => return Ok(root.to_owned()),
    }
    Ok(merged.to_string())
}

/// Checks that every direct third-party dependency is reviewed, and every review current.
///
/// `metadata` is the output of [`metadata_command`]: each crate's dependencies, those on
/// another crate of the workspace (a `path`) apart; `packages` the `package.json` files
/// (path and text), each declaring dependencies in its [`NPM_FIELDS`], those on another
/// package of the workspace apart, named under `@poyetik/` and linked with a
/// `workspace:` version, both or neither. `reviewed` ([`DEPENDENCIES_REVIEWED`])
/// holds one `<crate or package directory>: <dependency> (<kind>) -- <reason>` line per
/// dependency. No crate renames a dependency, a crate of the workspace included (`package =`
/// in its manifest, `rename` in the metadata): a crate named `core` or `std` that is
/// another would change what `::core` names, and the reviews name packages.
///
/// # Errors
///
/// Returns every renamed dependency, unreviewed dependency, stale review and review without
/// a reason, or why the metadata or a manifest cannot be read.
pub fn dependency_gate(
    metadata: &str,
    packages: &[(String, String)],
    reviewed: &str,
) -> Result<(), Failure> {
    let mut keys = Vec::new();
    let mut problems = Vec::new();
    for (name, krate) in cargo_packages(metadata)? {
        for dependency in dependencies_of(&krate) {
            let text = |key: &str| dependency.get(key).and_then(serde_json::Value::as_str);
            let package = text("name").unwrap_or_default();
            if let Some(rename) = text("rename") {
                problems.push(format!(
                    "{name} depends on {package} renamed `{rename}`: a dependency keeps its \
                     package's name, so that no name (`core`, `std` …) can stand for another \
                     crate"
                ));
            }
            if dependency.get("path").is_none() {
                let kind = text("kind").unwrap_or("normal");
                keys.push(format!("{name}: {package} ({kind})"));
            }
        }
    }
    for (path, manifest) in packages {
        let fields: serde_json::Value = serde_json::from_str(manifest)
            .map_err(|error| Failure::from(format!("{path}: invalid package.json: {error}")))?;
        let part = path.strip_suffix("/package.json").unwrap_or(".");
        for field in NPM_FIELDS {
            let declared = fields
                .get(field)
                .and_then(serde_json::Value::as_object)
                .into_iter()
                .flatten();
            for (dependency, version) in declared {
                let linked = version
                    .as_str()
                    .is_some_and(|version| version.starts_with("workspace:"));
                if linked != dependency.starts_with(WORKSPACE_SCOPE) {
                    problems.push(format!(
                        "{part}: {dependency} ({field}) is named under {WORKSPACE_SCOPE} or \
                         linked with workspace:, not both: a package of the workspace is both"
                    ));
                } else if !linked {
                    keys.push(format!("{part}: {dependency} ({field})"));
                }
            }
        }
    }
    compare_reviews(&count(keys), Extent::Complete, reviewed, &mut problems);
    verdict(
        &format!(
            "direct dependencies must be reviewed in {DEPENDENCIES_REVIEWED} and keep their names"
        ),
        problems,
    )
}

/// The start of the reason of a bit-defining dependency's review ([`DEPENDENCIES_REVIEWED`]).
///
/// Its code computes output samples, images or hashes, or the values they are computed from
/// (`spec/engine-design.md`, decision 29).
pub const BIT_DEFINING: &str = "bit-defining: ";

/// Whether `req`, a version requirement as cargo metadata writes it, names exactly one
/// version: `=X.Y.Z`.
pub(crate) fn exact_version(req: &str) -> bool {
    req.strip_prefix('=').is_some_and(|version| {
        let parts: Vec<&str> = version.split('.').collect();
        parts.len() == 3
            && parts
                .iter()
                .all(|part| !part.is_empty() && part.chars().all(|digit| digit.is_ascii_digit()))
    })
}

/// The crates whose code reads conformance cases: each [`CrateRole::CaseReader`], and every
/// crate of the project it reaches, however indirectly, through normal or build dependencies
/// (a dependency with a `path`, of no kind or `build`), as `packages` (cargo metadata's) list
/// them; a dependency the metadata does not list is not followed (the library gate refuses
/// it).
fn case_read(packages: &[(String, serde_json::Value)]) -> BTreeSet<String> {
    let mut read: BTreeSet<String> = crates_in(CrateRole::CaseReader)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut todo: Vec<String> = read.iter().cloned().collect();
    while let Some(name) = todo.pop() {
        let reached = packages
            .iter()
            .filter(|(listed, _)| *listed == name)
            .filter_map(|(_, krate)| {
                krate
                    .get("dependencies")
                    .and_then(serde_json::Value::as_array)
            })
            .flatten()
            .filter(|dependency| dependency.get("path").is_some())
            .filter(|dependency| {
                matches!(
                    dependency.get("kind").and_then(serde_json::Value::as_str),
                    None | Some("build")
                )
            })
            .filter_map(|dependency| dependency.get("name").and_then(serde_json::Value::as_str));
        for dependency in reached {
            if read.insert(dependency.to_owned()) {
                todo.push(dependency.to_owned());
            }
        }
    }
    read
}

/// A feature of a dependency a crate's code relies on, which its manifest must request
/// itself, never leave to another crate of the build that happens to unify it in: built alone,
/// or once that other crate drops it, the crate would read other values.
pub(crate) struct ReliedFeature {
    /// The crate.
    pub(crate) krate: &'static str,
    /// The kind of its dependency that relies on the feature: its code's, or its tests'.
    pub(crate) kind: DependencyKind,
    /// Its dependency.
    pub(crate) dependency: &'static str,
    /// The feature of it the crate relies on.
    pub(crate) feature: &'static str,
}

/// The kind of a dependency, as cargo's metadata tells it.
#[derive(Clone, Copy)]
pub(crate) enum DependencyKind {
    /// A dependency of the crate's code (`[dependencies]`).
    Normal,
    /// A dependency of its tests only (`[dev-dependencies]`).
    Dev,
}

impl DependencyKind {
    /// Its `kind` in cargo's metadata, where a normal dependency has none.
    const fn metadata(self) -> Option<&'static str> {
        match self {
            Self::Normal => None,
            Self::Dev => Some("dev"),
        }
    }

    /// How a problem names it.
    const fn word(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Dev => "development",
        }
    }
}

/// The features crates rely on, each requested in the crate's own manifest
/// ([`features_gate`]): `serde_json`'s `float_roundtrip`, which reads a decimal as the nearest
/// value (correctly rounded), as the oracle and the browsers read it, in the case reader
/// `audio-cli` (a case's numbers), the patch reader `audio-patch` (a parameter's value) and
/// the tests of `audio-host`, which read the conformance cases and the live vector's settings
/// they render. `visual-cli`, the other case reader, reads only integers (a rate, a size, a
/// count), so it relies on no feature of a number's reading; it requests this one with every
/// crate depending on `serde_json` ([`EVERY_DEPENDENT_FEATURES`]).
pub(crate) const RELIED_FEATURES: [ReliedFeature; 3] = [
    ReliedFeature {
        krate: "audio-cli",
        kind: DependencyKind::Normal,
        dependency: "serde_json",
        feature: "float_roundtrip",
    },
    ReliedFeature {
        krate: "audio-patch",
        kind: DependencyKind::Normal,
        dependency: "serde_json",
        feature: "float_roundtrip",
    },
    ReliedFeature {
        krate: "audio-host",
        kind: DependencyKind::Dev,
        dependency: "serde_json",
        feature: "float_roundtrip",
    },
];

/// The features every crate depending on a dependency requests itself, of every kind of
/// dependency ([`features_gate`]): `serde_json`'s `float_roundtrip`, since every reader of the
/// shared files reads their decimals, and its default parser is not correctly rounded (it
/// read `1.942890293094024e-14` an ulp off): a crate built alone (`cargo test -p`), where no
/// other crate unifies the feature in, would read other values than the workspace's build,
/// the oracle and the browsers.
pub(crate) const EVERY_DEPENDENT_FEATURES: [(&str, &str); 1] = [("serde_json", "float_roundtrip")];

/// Checks that each crate requests the features it relies on (`RELIED_FEATURES`) itself, and
/// that every crate depending on one of `EVERY_DEPENDENT_FEATURES` requests its feature.
///
/// In `metadata` (the output of [`metadata_command`]), the crate's dependency of the kind it
/// relies on the feature through lists the feature among those its manifest requests; and
/// every dependency of every crate on a dependency of `EVERY_DEPENDENT_FEATURES`, of any
/// kind, lists its feature (one a row of `RELIED_FEATURES` holds is reported by it alone).
///
/// # Errors
///
/// Returns every crate missing from the metadata, every dependency it does not have of the
/// kind it relies on, and every feature its manifest does not request, or why the metadata
/// cannot be read.
pub fn features_gate(metadata: &str) -> Result<(), Failure> {
    let packages = cargo_packages(metadata)?;
    let mut problems = Vec::new();
    for relied in RELIED_FEATURES {
        let Some((_, krate)) = packages.iter().find(|(name, _)| name == relied.krate) else {
            problems.push(format!(
                "{}: not in the cargo metadata, so its features cannot be checked",
                relied.krate
            ));
            continue;
        };
        let requested = krate
            .get("dependencies")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .find(|dependency| {
                dependency.get("name").and_then(serde_json::Value::as_str)
                    == Some(relied.dependency)
                    && dependency.get("kind").and_then(serde_json::Value::as_str)
                        == relied.kind.metadata()
            })
            .map(|dependency| {
                dependency
                    .get("features")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                    .any(|feature| feature.as_str() == Some(relied.feature))
            });
        match requested {
            None => problems.push(format!(
                "{}: no {} dependency on {}, whose `{}` it relies on (RELIED_FEATURES)",
                relied.krate,
                relied.kind.word(),
                relied.dependency,
                relied.feature
            )),
            Some(false) => problems.push(format!(
                "{}: its dependency on {} does not request `{}`, which it relies on: add \
                 `features = [\"{}\"]` to it in its Cargo.toml",
                relied.krate, relied.dependency, relied.feature, relied.feature
            )),
            Some(true) => {}
        }
    }
    for (name, krate) in &packages {
        let dependencies = krate
            .get("dependencies")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten();
        for dependency in dependencies {
            let text = |key: &str| dependency.get(key).and_then(serde_json::Value::as_str);
            let Some((wanted, feature)) = EVERY_DEPENDENT_FEATURES
                .into_iter()
                .find(|&(wanted, _)| text("name") == Some(wanted))
            else {
                continue;
            };
            // One row reviewing this crate's dependency of this kind on it, for this feature.
            let held = RELIED_FEATURES.iter().any(|relied| {
                (
                    relied.krate,
                    relied.dependency,
                    relied.feature,
                    relied.kind.metadata(),
                ) == (name.as_str(), wanted, feature, text("kind"))
            });
            let requested = dependency
                .get("features")
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .any(|requested| requested.as_str() == Some(feature));
            if !held && !requested {
                problems.push(format!(
                    "{name}: its {} dependency on {wanted} does not request `{feature}`, which \
                     every crate depending on {wanted} requests itself \
                     (EVERY_DEPENDENT_FEATURES): add `features = [\"{feature}\"]` to it in \
                     its Cargo.toml",
                    text("kind").unwrap_or("normal")
                ));
            }
        }
    }
    verdict(
        "each crate requests the features it relies on in its own manifest",
        problems,
    )
}

/// Checks that every bit-defining dependency is pinned to one exact version.
///
/// A dependency is bit-defining when its review in `reviewed` ([`DEPENDENCIES_REVIEWED`])
/// gives a reason starting with [`BIT_DEFINING`]; every normal or build dependency of one
/// of the [`LIBRARIES`] must be reviewed so, since its code runs in the library's, and so
/// must every one of a conformance case reader ([`CrateRole::CaseReader`]) and of every
/// crate of the project it reaches through normal or build dependencies (`case_read`),
/// since their code reads the values rendered and hashed. Each
/// must be required as `=X.Y.Z` in its crate's manifest (as `metadata`, the output of
/// [`metadata_command`], gives it), so that an update, which can move bits, is a decision
/// of its own and never a side effect of another.
///
/// # Errors
///
/// Returns every dependency of a library or of a case reader not reviewed as bit-defining
/// and every bit-defining dependency not pinned, or why the metadata cannot be read.
pub fn pin_gate(metadata: &str, reviewed: &str) -> Result<(), Failure> {
    let marked: BTreeSet<&str> = reviewed
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once(" -- "))
        .filter(|(_, reason)| reason.starts_with(BIT_DEFINING))
        .map(|(key, _)| key.trim())
        .collect();
    let mut problems = Vec::new();
    let packages = cargo_packages(metadata)?;
    let read = case_read(&packages);
    for (name, krate) in packages {
        let dependencies = krate
            .get("dependencies")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter(|dependency| dependency.get("path").is_none());
        for dependency in dependencies {
            let text = |key: &str| dependency.get(key).and_then(serde_json::Value::as_str);
            let kind = text("kind").unwrap_or("normal");
            let key = format!("{name}: {} ({kind})", text("name").unwrap_or_default());
            let library = LIBRARIES
                .iter()
                .find(|library| crates_in(library.crates).contains(&name.as_str()))
                .map(|library| library.name)
                .or_else(|| {
                    read.contains(name.as_str())
                        .then_some("conformance case reader")
                })
                .filter(|_| kind != "dev");
            let bits = marked.contains(key.as_str());
            if let Some(what) = library.filter(|_| !bits) {
                problems.push(format!(
                    "{key}: its code runs in the {what}'s: review it in \
                     {DEPENDENCIES_REVIEWED} with a reason starting `{BIT_DEFINING}`"
                ));
            }
            let req = text("req").unwrap_or_default();
            if (library.is_some() || bits) && !exact_version(req) {
                problems.push(format!(
                    "{key} is required as `{req}`: pin it to one version, `=X.Y.Z`, in its \
                     Cargo.toml, so that an update, which can move bits, is decided alone \
                     (spec/engine-design.md, decision 29)"
                ));
            }
        }
    }
    step_verdict(problems)
}

/// Checks that each of the [`LIBRARIES`] stands alone, with its tests and its tools.
///
/// Among the crates of the project, each crate of a library depends only on the library's
/// own crates, and its tests also on the crates of its tests' role ([`CrateRole::LibraryTests`]
/// for the audio library, [`CrateRole::VisualLibraryTests`] for the visual one); a tool of
/// the library ([`CrateRole::VisualTool`]) depends on the same; and a crate of its tests'
/// role depends only on the library's crates and its other test crates, of any kind. Since
/// every crate it reaches is held to the same rule, nothing the library or its tests reach,
/// however indirectly, is outside them: a crate held by both libraries' tests (the counting
/// allocator) can then depend on nothing of either.
///
/// `metadata` is the output of [`metadata_command`]; a dependency of the project is one
/// with a `path`, and it is allowed only as a crate of [`RUST_CRATES`](crate::workspace::RUST_CRATES) it names and places
/// (`workspace_dependency`). A third-party dependency
/// is reviewed by [`dependency_gate`], and pinned by [`pin_gate`] when it is the library's.
///
/// # Errors
///
/// Returns every other dependency on the project of a crate of a library, of its tests or
/// of its tools, every such crate the metadata does not list, or why the metadata cannot be
/// read.
pub fn library_gate(metadata: &str) -> Result<(), Failure> {
    let packages = cargo_packages(metadata)?;
    let root = workspace_root(metadata)?;
    let mut problems = Vec::new();
    for Library {
        crates,
        tests,
        tools,
        name: what,
    } in LIBRARIES
    {
        let (library_crates, test_crates) = (crates_in(crates), crates_in(tests));
        let tool_crates = tools.map(crates_in).unwrap_or_default();
        let checked = library_crates
            .iter()
            .chain(&tool_crates)
            .chain(&test_crates);
        for library in checked.copied() {
            let Some((_, krate)) = packages.iter().find(|(name, _)| name == library) else {
                problems.push(format!(
                    "{library}: not in the cargo metadata, so its dependencies cannot be checked"
                ));
                continue;
            };
            let a_test = test_crates.contains(&library);
            for dependency in dependencies_of(krate) {
                let known = workspace_dependency(dependency, &root)?;
                let text = |key: &str| dependency.get(key).and_then(serde_json::Value::as_str);
                let Some(path) = text("path") else {
                    continue;
                };
                let name = text("name").unwrap_or_default();
                let kind = text("kind").unwrap_or("normal");
                let allowed =
                    |among: &[&str]| known.is_some_and(|known| among.contains(&known.name));
                let tests_allowed = kind == "dev" || a_test;
                if allowed(&library_crates) || (tests_allowed && allowed(&test_crates)) {
                    continue;
                }
                let (own, tests_too) = (library_crates.join(", "), test_crates.join(", "));
                problems.push(if a_test {
                    format!(
                        "{library}, a crate of the {what}'s tests, depends on {name} ({kind}, \
                         {path}): it depends, within the project, only on the {what}'s crates \
                         ({own}) and its other test crates ({tests_too}); move what it needs \
                         into them, or the dependency out of it"
                    )
                } else if tool_crates.contains(&library) {
                    format!(
                        "{library}, a tool of the {what}, depends on {name} ({kind}, {path}): it \
                         depends, within the project, only on the {what}'s crates ({own}), its \
                         tests also on {tests_too}; move what it needs into the library, or the \
                         dependency out of it"
                    )
                } else {
                    format!(
                        "{library} depends on {name} ({kind}, {path}): the {what} depends \
                         only on its own crates ({own}), its tests also on {tests_too}; move \
                         what it needs into the library, or the dependency out of it"
                    )
                });
            }
        }
    }
    step_verdict(problems)
}

/// Checks that the WGSL tools depend on no other part of the project.
///
/// Every package of `metadata` (the output of [`metadata_command`]) whose manifest lies
/// below [`WGSL_WORKSPACE`](crate::WGSL_WORKSPACE), its fuzzing workspace's included,
/// depends by `path` only on a package below that directory too, whatever the kind of the
/// dependency: so that each crate of the suite can be published alone, and its mutants are
/// tested in copies of its workspace alone, which a path out of it would not build
/// ([`ApartWorkspace::mutated_in_place`]). A path written with a `.` or `..` component,
/// which cargo does not write, is refused as unread rather than compared. A dependency from
/// a registry or a repository is reviewed by [`dependency_gate`].
///
/// # Errors
///
/// Returns every dependency of a WGSL tool by a path outside the suite, every path that is
/// not in cargo's shape, or why the metadata cannot be read.
pub fn wgsl_standalone_gate(metadata: &str) -> Result<(), Failure> {
    let root = workspace_root(metadata)?;
    let suite = format!("{root}/{}/", crate::WGSL_WORKSPACE);
    let mut problems = Vec::new();
    for (name, package) in cargo_packages(metadata)? {
        let manifest = package
            .get("manifest_path")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                Failure::from(format!("cargo metadata lists {name} without a manifest"))
            })?;
        if !manifest.starts_with(&suite) {
            continue;
        }
        for dependency in dependencies_of(&package) {
            let text = |key: &str| dependency.get(key).and_then(serde_json::Value::as_str);
            let Some(path) = text("path") else {
                continue;
            };
            let named = text("name").unwrap_or_default();
            let kind = text("kind").unwrap_or("normal");
            let unread = std::path::Path::new(path).components().any(|component| {
                matches!(
                    component,
                    std::path::Component::CurDir | std::path::Component::ParentDir
                )
            });
            if unread {
                problems.push(format!(
                    "{name} depends on {named} ({kind}) by a path that is not as cargo writes it: \
                     {path}"
                ));
            } else if !format!("{path}/").starts_with(&suite) {
                problems.push(format!(
                    "{name} depends on {named} ({kind}, {path}): the WGSL tools depend on no \
                     other part of the project, so that each can be published alone and its \
                     mutants tested in copies of its workspace; move what it needs into {}, or \
                     the dependency out of it",
                    crate::WGSL_WORKSPACE
                ));
            }
        }
    }
    step_verdict(problems)
}

/// Checks that every crate only tests use holds [`CrateRole::SharedTests`].
///
/// Such a crate is one of the workspace that some package of `metadata` (the output of
/// [`metadata_command`]) depends on, only as a development dependency or from such a crate
/// (the largest such set): a change to it can weaken the tests of every crate using it, so
/// the default check widens to them, and a crate left without the role would be left out
/// of that widening. A crate may hold the role though code depends on it too (the
/// fingerprint battery, whose test matrix the tests read and which `audio-cli` runs): it
/// then widens more, never less.
///
/// # Errors
///
/// Returns every crate only tests use that does not hold the role, or why the metadata
/// cannot be read.
pub fn shared_tests_gate(metadata: &str) -> Result<(), Failure> {
    let packages = cargo_packages(metadata)?;
    let root = workspace_root(metadata)?;
    // Each dependency on a crate of the workspace: (dependent, dependency, kind).
    let mut edges: Vec<(String, &'static str, String)> = Vec::new();
    for (name, package) in &packages {
        for dependency in dependencies_of(package) {
            let Some(krate) = workspace_dependency(dependency, &root)? else {
                continue;
            };
            let kind = dependency.get("kind").and_then(serde_json::Value::as_str);
            edges.push((
                name.clone(),
                krate.name,
                kind.unwrap_or("normal").to_owned(),
            ));
        }
    }
    let mut shared: BTreeSet<&'static str> = edges.iter().map(|(_, krate, _)| *krate).collect();
    // Each round drops the crates code outside the set depends on, until none is left to
    // drop: at most one round per crate.
    loop {
        let leaving: Vec<&'static str> = shared
            .iter()
            .copied()
            .filter(|krate| {
                edges.iter().any(|(user, used, kind)| {
                    used == krate && kind != "dev" && !shared.contains(user.as_str())
                })
            })
            .collect();
        if leaving.is_empty() {
            break;
        }
        for krate in leaving {
            let _removed = shared.remove(krate);
        }
    }
    let flagged = crates_in(CrateRole::SharedTests);
    let problems = shared
        .into_iter()
        .filter(|name| !flagged.contains(name))
        .map(|name| {
            format!(
                "{name}: only tests reach it, so a change to it can weaken the tests of every \
                 crate using it: give it CrateRole::SharedTests"
            )
        })
        .collect();
    step_verdict(problems)
}

#[cfg(test)]
#[path = "dependencies_tests.rs"]
mod tests;
