//! The pinned tools and the environment the check refuses, checked before any step.

use alloc::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::path::PathBuf;

use crate::{
    changes::{LockEntry, LockKey, lock_dependency, lock_entries},
    dependencies::{CARGO_CONFIG, release_line},
    release::Version,
    runner::CommandFailure,
    steps::{Cmd, Dir, Failure, remedied, verdict},
    supply_chain::ROOT_PACKAGE_JSON,
    vendored::{VENDORED_CRATES, Vendored},
    workflow::{NIGHTLY_COMPONENTS, NODE_VERSION_FILE},
    workspace::{ApartWorkspace, CargoWorkspace, Checked, NIGHTLY_TOOLCHAIN},
};

/// The Cargo configuration file.
pub const CARGO_CONFIG_FILE: &str = ".cargo/config.toml";

/// Checks that the Cargo configuration is exactly [`CARGO_CONFIG`].
///
/// # Errors
///
/// Returns that it differs, with both texts in the details.
pub fn cargo_config_gate(config: &str) -> Result<(), Failure> {
    if config == CARGO_CONFIG {
        Ok(())
    } else {
        Err(Failure {
            summary: format!(
                "{CARGO_CONFIG_FILE} differs from the configuration xtask expects (no build flag, a locked alias)"
            ),
            details: ["expected:", CARGO_CONFIG, "found:", config]
                .map(str::to_owned)
                .to_vec(),
            usage: false,
        })
    }
}

/// The tables of the root manifest every workspace apart's manifest holds exactly.
///
/// Each runs from its header to the header that follows it in the root's: the package
/// fields its crates inherit, then every lint and the development profile, which its tests
/// build with.
pub const SHARED_MANIFEST_TABLES: [(&str, &str); 2] = [
    ("[workspace.package]", "[workspace.dependencies]"),
    ("[workspace.lints.rust]", "[profile.release]"),
];

/// The sections of the GPU workspace's manifest, exactly, in this order: its workspace, the
/// root's tables ([`SHARED_MANIFEST_TABLES`]), its one crate, then the patch that puts each
/// vendored crate ([`VENDORED_CRATES`]) in place of the published one.
pub(crate) const GPU_MANIFEST_SECTIONS: [&str; 11] = [
    "[workspace]",
    "[workspace.package]",
    "[workspace.lints.rust]",
    "[workspace.lints.rustdoc]",
    "[workspace.lints.clippy]",
    "[profile.dev]",
    "[package]",
    "[dependencies]",
    "[dev-dependencies]",
    "[lints]",
    "[patch.crates-io]",
];

/// The sections of the WGSL tools workspace's manifest, exactly, in this order: its
/// workspace, the root's tables ([`SHARED_MANIFEST_TABLES`]), then the patch that puts its
/// vendored crates ([`VENDORED_CRATES`]) in place of the published ones; its crates have
/// their own manifests below it.
pub(crate) const WGSL_MANIFEST_SECTIONS: [&str; 7] = [
    "[workspace]",
    "[workspace.package]",
    "[workspace.lints.rust]",
    "[workspace.lints.rustdoc]",
    "[workspace.lints.clippy]",
    "[profile.dev]",
    "[patch.crates-io]",
];

/// The body of the GPU manifest's `[workspace]` table, exactly: its one crate, the vendored
/// crates below `vendor/` left out of it (each a dependency, not a member).
const GPU_WORKSPACE_TABLE: &str = "resolver = \"3\"\nmembers = [\".\"]\nexclude = [\"vendor\"]\n\n";

/// The body of the WGSL fuzzing manifest's `[workspace]` table, exactly: its one crate.
const FUZZ_WORKSPACE_TABLE: &str = "resolver = \"3\"\nmembers = [\".\"]\n\n";

/// The body of the WGSL tools manifest's `[workspace]` table, exactly: its crates, the
/// vendored crates below `vendor/` left out of it.
const WGSL_WORKSPACE_TABLE: &str =
    "resolver = \"3\"\nmembers = [\"wgsl-test\"]\nexclude = [\"vendor\"]\n\n";

/// The body of the GPU crate's `[lints]` table, exactly: the workspace's.
const GPU_LINTS_TABLE: &str = "workspace = true\n\n";

/// The lines of a manifest's `[patch.crates-io]` table but its comments and blank lines,
/// exactly: one for each of `vendored` below `owner` (a part's directory, ending in `/`),
/// which takes the place of the published crate of its name, at its path from the
/// manifest, `prefix` then its path below `owner`.
fn patch_lines(vendored: &[Vendored], owner: &str, prefix: &str) -> Vec<String> {
    vendored
        .iter()
        .filter_map(|krate| {
            krate
                .dir
                .strip_prefix(owner)
                .map(|path| format!("{} = {{ path = \"{prefix}{path}\" }}", krate.name))
        })
        .collect()
}

/// The sections of the WGSL fuzzing workspace's manifest, exactly, in this order: its
/// workspace, the root's tables ([`SHARED_MANIFEST_TABLES`]), then its one crate and its
/// fuzz targets, the programs cargo-fuzz builds, and the patch that puts the WGSL tools'
/// vendored crates in place of the published ones.
pub(crate) const FUZZ_MANIFEST_SECTIONS: [&str; 13] = [
    "[workspace]",
    "[workspace.package]",
    "[workspace.lints.rust]",
    "[workspace.lints.rustdoc]",
    "[workspace.lints.clippy]",
    "[profile.dev]",
    "[package]",
    "[package.metadata]",
    "[dependencies]",
    "[lints]",
    "[[bin]]",
    "[[bin]]",
    "[patch.crates-io]",
];

/// The body of the fuzzing crate's `[lints]` table, exactly: the workspace's, then the line
/// that parts it from its first fuzz target.
const FUZZ_LINTS_TABLE: &str = "workspace = true\n\n";

/// What the manifest of a workspace apart holds exactly ([`apart_manifest_gate`]).
struct ApartManifest {
    /// Its path.
    path: &'static str,
    /// Its sections, in order.
    sections: &'static [&'static str],
    /// The body of its `[workspace]` table.
    workspace: &'static str,
    /// What its `[workspace]` table holds after `resolver = "3"`, as its refusal names it.
    members: &'static str,
    /// The section after the root's tables: its crate's, or its patch.
    after_lints: &'static str,
    /// The body of its `[lints]` table, when it is a crate too, and the section after it.
    lints: Option<(&'static str, &'static str)>,
    /// What it is called in what the checks say.
    name: &'static str,
    /// The vendored crates its `[patch.crates-io]` table puts in place of the published
    /// ones: those below a part's directory (ending in `/`), at the path prefix its
    /// manifest writes before their path below it.
    patched: (&'static str, &'static str),
}

/// What the manifest of `workspace` holds exactly: nothing for the root's, which the others
/// are held to.
const fn apart_manifest(workspace: Checked) -> Option<ApartManifest> {
    let apart = match workspace {
        Checked::Tested(CargoWorkspace::Root) => return None,
        Checked::Tested(CargoWorkspace::Apart(apart)) => apart,
        Checked::Fuzz => {
            return Some(ApartManifest {
                path: crate::workspace::FUZZ_MANIFEST,
                sections: &FUZZ_MANIFEST_SECTIONS,
                workspace: FUZZ_WORKSPACE_TABLE,
                members: " and `members = [\".\"]`",
                after_lints: "[package]",
                lints: Some((FUZZ_LINTS_TABLE, "[[bin]]")),
                name: "WGSL fuzzing workspace",
                patched: (concat!(crate::workspace::wgsl_workspace!(), "/"), "../"),
            });
        }
    };
    Some(match apart {
        ApartWorkspace::Gpu => ApartManifest {
            path: GPU_MANIFEST,
            sections: &GPU_MANIFEST_SECTIONS,
            workspace: GPU_WORKSPACE_TABLE,
            members: ", `members = [\".\"]` and `exclude = [\"vendor\"]`",
            after_lints: "[package]",
            lints: Some((GPU_LINTS_TABLE, "[patch.crates-io]")),
            name: apart.name(),
            patched: (concat!(crate::workspace::gpu_workspace!(), "/"), ""),
        },
        ApartWorkspace::Wgsl => ApartManifest {
            path: WGSL_MANIFEST,
            sections: &WGSL_MANIFEST_SECTIONS,
            workspace: WGSL_WORKSPACE_TABLE,
            members: ", `members = [\"wgsl-test\"]` and `exclude = [\"vendor\"]`",
            after_lints: "[patch.crates-io]",
            lints: None,
            name: apart.name(),
            patched: (concat!(crate::workspace::wgsl_workspace!(), "/"), ""),
        },
    })
}

/// The text of `manifest` between the line `start` and the line `end`, or its end with no
/// `end`: neither line included, so a table with nothing but its header is empty.
fn table<'text>(manifest: &'text str, start: &str, end: Option<&str>) -> Option<&'text str> {
    let (_, from) = manifest.split_once(&format!("{start}\n"))?;
    let body = match end {
        Some(end) => from.split_once(&format!("{end}\n"))?.0,
        None => from,
    };
    Some(body)
}

/// Checks that the manifest of the workspace apart `apart` (`text`) shares the root's
/// settings and holds nothing else but its crates.
///
/// It holds exactly its sections (`GPU_MANIFEST_SECTIONS`, `WGSL_MANIFEST_SECTIONS`, and
/// `FUZZ_MANIFEST_SECTIONS` for the WGSL fuzzing workspace's), a header being any line whose
/// text starts with `[`, and nothing but comments and blank lines before the first (a key
/// there would be a top-level key, such as a dotted `patch.crates-io.<crate>`); from
/// `[workspace.package]` to `[workspace.lints.rust]`, and from there to the next section or
/// its end, exactly the root's [`SHARED_MANIFEST_TABLES`] (`root`), so that its crates share
/// the root's version, edition, license, lints and development profile (the debug
/// information their tests are built with), with nothing added after them; its `[workspace]`
/// table, and the `[lints]` of the GPU crate and of the fuzzing crate, exactly its crates and
/// the workspace's lints; and its `[patch.crates-io]` table, but comments and blank lines,
/// exactly one line for each vendored copy of its part (`VENDORED_CRATES`), so that no
/// patch brings other code. Its crates' fields and dependencies are their own.
///
/// # Errors
///
/// Returns each table the root does not hold as expected, and each way the manifest
/// departs from that form.
pub fn apart_manifest_gate(root: &str, workspace: Checked, text: &str) -> Result<(), Failure> {
    apart_manifest_gate_of(root, workspace, text, &VENDORED_CRATES)
}

/// [`apart_manifest_gate`], the vendored crates being `vendored`.
///
/// # Errors
///
/// As [`apart_manifest_gate`].
pub(crate) fn apart_manifest_gate_of(
    root: &str,
    workspace: Checked,
    text: &str,
    vendored: &[Vendored],
) -> Result<(), Failure> {
    let Some(expected) = apart_manifest(workspace) else {
        return Ok(());
    };
    let path = expected.path;
    let mut problems: Vec<String> = Vec::new();
    let headers: Vec<&str> = text
        .lines()
        .filter(|line| line.trim_start().starts_with('['))
        .collect();
    if headers != expected.sections {
        problems.push(format!(
            "{path} holds other sections than {}, in that order",
            expected.sections.join(", ")
        ));
    }
    // Keys before the first table are top-level keys, which no table above reads: a dotted
    // one there (`patch.crates-io.wgpu = …`, `profile.test.overflow-checks = false`) would
    // patch a dependency or set a profile unseen.
    let opening = text
        .lines()
        .take_while(|line| !line.trim_start().starts_with('['))
        .map(str::trim);
    if opening
        .clone()
        .any(|line| !line.is_empty() && !line.starts_with('#'))
    {
        problems.push(format!(
            "{path} holds more than comments and blank lines before its first table, [workspace]"
        ));
    }
    for (&(start, end), next) in SHARED_MANIFEST_TABLES
        .iter()
        .zip(["[workspace.lints.rust]", expected.after_lints])
    {
        match table(root, start, Some(end)) {
            None => problems.push(format!("Cargo.toml has no {start} table followed by {end}")),
            Some(shared) if table(text, start, Some(next)) == Some(shared) => {}
            Some(_) => problems.push(format!(
                "{path} does not hold exactly the root's Cargo.toml from {start} up to, not \
                 including, {end}"
            )),
        }
    }
    if table(text, "[workspace]", Some("[workspace.package]")) != Some(expected.workspace) {
        problems.push(format!(
            "{path}: its [workspace] table is not exactly `resolver = \"3\"`{}",
            expected.members
        ));
    }
    if let Some((lints, next)) = expected.lints
        && table(text, "[lints]", Some(next)) != Some(lints)
    {
        problems.push(format!(
            "{path}: its [lints] table is not exactly `workspace = true`"
        ));
    }
    {
        let (owner, prefix) = expected.patched;
        let lines = patch_lines(vendored, owner, prefix);
        let patched: Option<Vec<String>> = table(text, "[patch.crates-io]", None).map(|body| {
            body.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .map(str::to_owned)
                .collect()
        });
        if patched.as_ref() != Some(&lines) {
            problems.push(format!(
                "{path}: its [patch.crates-io] table is not exactly one line for each vendored \
                 copy: {}",
                lines.join("; ")
            ));
        }
    }
    verdict(
        &format!(
            "the {} shares the root's package fields and lints",
            expected.name
        ),
        problems,
    )
}

/// The manifest of the GPU workspace.
pub const GPU_MANIFEST: &str = concat!(crate::workspace::gpu_workspace!(), "/Cargo.toml");

/// The manifest of the WGSL tools workspace.
pub const WGSL_MANIFEST: &str = concat!(crate::workspace::wgsl_workspace!(), "/Cargo.toml");

/// The configuration files that Cargo, rustfmt, Clippy and rustup look for from a
/// directory upward, as git pathspecs matching them at any depth.
///
/// A leading `*` matches the dot of a hidden name too (`.clippy.toml`, `.rustfmt.toml`),
/// and the `/` of a directory.
pub const TOOL_CONFIGS: [&str; 6] = [
    "*clippy.toml",
    "*rustfmt.toml",
    "*rust-toolchain",
    "*rust-toolchain.toml",
    "*.cargo/config.toml",
    "*.cargo/config",
];

/// Checks that each of `tracked` (the tracked files [`TOOL_CONFIGS`] match) is at the root.
///
/// Clippy and rustfmt read the nearest of their files going up from the crate or the file
/// they work on, Cargo and rustup the nearest going up from the working directory, which a
/// mutant copy of a workspace apart puts below such a file; so one below the root would
/// replace the root's for every crate beneath it (a workspace apart's, among them):
/// Clippy's determinism bans, rustfmt's style, the pinned toolchain or a build flag, unseen
/// by the gates that read the root's.
///
/// # Errors
///
/// Returns each such file below the root.
pub fn nested_tool_configs_gate(tracked: &[String]) -> Result<(), Failure> {
    let problems = tracked
        .iter()
        .filter(|path| path.trim_start_matches(".cargo/").contains('/'))
        .map(|path| {
            format!(
                "{path} would replace the root's configuration below it: move its settings into \
                 the root's file, then remove it"
            )
        })
        .collect();
    verdict(
        "the tools read their configuration from the root only",
        problems,
    )
}

/// The packages the GPU renderer and the WGSL tools must resolve to the same versions.
///
/// The GPU layer and its shader compiler, so that the shaders the tools accept are those
/// the renderer's compiler accepts, and a crate using both never builds two of them.
pub const SHARED_GPU_PACKAGES: [&str; 2] = ["naga", "wgpu"];

/// Checks that the WGSL tools build the very naga and wgpu the GPU renderer builds, with
/// the very packages beneath them.
///
/// `gpu` and `wgsl` are the texts of their `Cargo.lock` files ([`GPU_LOCK`], [`WGSL_LOCK`]),
/// read as Cargo writes them (the lock parser of the default check's widening). The tools
/// must resolve each of [`SHARED_GPU_PACKAGES`], and every package their lock reaches from
/// each (the package and its dependencies, followed) must be
/// one the renderer's lock resolves, at the same version, from the same source, with the
/// same checksum: a patched or vendored copy, or a dependency of naga at another version
/// (a number parser, a float type), would let the tools accept a shader the renderer's
/// compiler reads otherwise. Only their features may differ: the renderer turns on more
/// of naga's (its backends) than the tools' validation needs.
///
/// # Errors
///
/// Returns each package reached that the renderer does not resolve as the tools do, a
/// naga missing from the tools' lock, and each lock file not in Cargo's shape.
pub fn shared_gpu_versions_gate(gpu: &str, wgsl: &str) -> Result<(), Failure> {
    let summary =
        "the WGSL tools build the GPU renderer's naga and wgpu, and the packages beneath them";
    let parsed = |path: &str, lock: &str| {
        lock_entries(lock).map_err(|why| format!("{path} is not as Cargo writes it: {why}"))
    };
    let (renderer, tools) = match (parsed(GPU_LOCK, gpu), parsed(WGSL_LOCK, wgsl)) {
        (Ok(renderer), Ok(tools)) => (renderer, tools),
        (renderer, tools) => {
            return verdict(
                summary,
                renderer.err().into_iter().chain(tools.err()).collect(),
            );
        }
    };
    let mut problems = Vec::new();
    let mut pending: Vec<(&LockKey, &LockEntry)> = tools
        .iter()
        .filter(|((name, _, _), _)| SHARED_GPU_PACKAGES.contains(&name.as_str()))
        .collect();
    for shared in SHARED_GPU_PACKAGES {
        if !pending.iter().any(|((name, _, _), _)| name == shared) {
            problems.push(format!("{WGSL_LOCK} resolves no {shared}"));
        }
    }
    let mut reached = BTreeSet::new();
    while let Some((key, entry)) = pending.pop() {
        if !reached.insert(key) {
            continue;
        }
        for dependency in entry.dependencies() {
            match lock_dependency(&tools, dependency) {
                Ok(found) => pending.push(found),
                Err(why) => problems.push(format!("{WGSL_LOCK}: {why}")),
            }
        }
        let (name, version, source) = key;
        let named = format!("{name} {version} ({source})");
        match renderer.get(key) {
            Some(same) if same.checksum() == entry.checksum() => {}
            Some(_) => problems.push(format!(
                "{WGSL_LOCK} resolves {named} with another checksum than {GPU_LOCK}"
            )),
            None => problems.push(format!(
                "{WGSL_LOCK} resolves {named}, which {GPU_LOCK} does not: {}{}",
                listed(
                    &renderer
                        .keys()
                        .filter(|(other, _, _)| other == name)
                        .map(|(_, other, from)| format!("{other} ({from})"))
                        .collect::<Vec<_>>()
                ),
                followed(crate::workspace::wgsl_workspace!(), key, &renderer)
            )),
        }
    }
    verdict(summary, problems)
}

/// Checks that the WGSL fuzzing workspace builds the very wgsl-test the WGSL tools workspace
/// tests, with the very packages beneath it, and its own packages at the root's versions.
///
/// `root`, `wgsl` and `fuzz` are the texts of their `Cargo.lock` files (`Cargo.lock`,
/// [`WGSL_LOCK`], [`FUZZ_LOCK`](crate::workspace::FUZZ_LOCK)), read as
/// [`shared_gpu_versions_gate`] reads them: every package the fuzzing lock reaches from
/// `wgsl-test` (followed through its dependencies) is one the tools' lock resolves, at the
/// same version, from the same source, with the same checksum, so that what the fuzzers find
/// is the tested code's; and every other package it resolves (libFuzzer's crate and what it
/// builds with) that the root's lock names too is one the root's resolves exactly, so that a
/// dependency updated in one lock file alone is refused.
///
/// # Errors
///
/// Returns each package the other lock does not resolve as the fuzzing workspace does, a
/// wgsl-test missing from the fuzzing lock, and each lock file not in Cargo's shape.
pub fn fuzz_versions_gate(root: &str, wgsl: &str, fuzz: &str) -> Result<(), Failure> {
    let summary = "the WGSL fuzzing workspace builds the WGSL tools' wgsl-test, and the packages \
                   beneath it";
    let fuzz_lock = crate::workspace::FUZZ_LOCK;
    let parsed = |path: &str, lock: &str| {
        lock_entries(lock).map_err(|why| format!("{path} is not as Cargo writes it: {why}"))
    };
    let (base, tools, fuzzing) = match (
        parsed(crate::changes::LOCK_FILE, root),
        parsed(WGSL_LOCK, wgsl),
        parsed(fuzz_lock, fuzz),
    ) {
        (Ok(base), Ok(tools), Ok(fuzzing)) => (base, tools, fuzzing),
        (base, tools, fuzzing) => {
            return verdict(
                summary,
                base.err()
                    .into_iter()
                    .chain(tools.err())
                    .chain(fuzzing.err())
                    .collect(),
            );
        }
    };
    let mut problems = Vec::new();
    let mut pending: Vec<(&LockKey, &LockEntry)> = fuzzing
        .iter()
        .filter(|((name, _, _), _)| name == "wgsl-test")
        .collect();
    if pending.is_empty() {
        problems.push(format!("{fuzz_lock} resolves no wgsl-test"));
    }
    let mut reached = BTreeSet::new();
    while let Some((key, entry)) = pending.pop() {
        if !reached.insert(key) {
            continue;
        }
        for dependency in entry.dependencies() {
            match lock_dependency(&fuzzing, dependency) {
                Ok(found) => pending.push(found),
                Err(why) => problems.push(format!("{fuzz_lock}: {why}")),
            }
        }
        let (name, version, source) = key;
        match tools.get(key) {
            Some(same) if same.checksum() == entry.checksum() => {}
            Some(_) => problems.push(format!(
                "{fuzz_lock} resolves {name} {version} ({source}) with another checksum than \
                 {WGSL_LOCK}"
            )),
            None => problems.push(format!(
                "{fuzz_lock} resolves {name} {version} ({source}), which {WGSL_LOCK} does not{}",
                followed(crate::workspace::fuzz_workspace!(), key, &tools)
            )),
        }
    }
    for (key, entry) in fuzzing.iter().filter(|(key, _)| !reached.contains(key)) {
        let (name, version, source) = key;
        if !base.keys().any(|(other, _, _)| other == name) {
            continue;
        }
        match base.get(key) {
            Some(same) if same.checksum() == entry.checksum() => {}
            Some(_) => problems.push(format!(
                "{fuzz_lock} resolves {name} {version} ({source}) with another checksum than \
                 {}",
                crate::changes::LOCK_FILE
            )),
            None => problems.push(format!(
                "{fuzz_lock} resolves {name} {version} ({source}), which {} does not{}",
                crate::changes::LOCK_FILE,
                followed(crate::workspace::fuzz_workspace!(), key, &base)
            )),
        }
    }
    verdict(summary, problems)
}

/// How to bring the package `key` that the lock of the workspace in `dir` resolves to the
/// version `held` resolves of it: the exact command (`cargo update --precise`) when `held`
/// resolves one version of it from the same source, in the same release line
/// ([`release_line`]), as `shared_versions_gate`'s remedy gives; nothing otherwise, the
/// problem's own line naming the versions `held` resolves (`cargo update --precise` refuses
/// a version outside a requirement's line, and a source or a choice among several versions
/// is the maintainer's).
fn followed(dir: &str, key: &LockKey, held: &BTreeMap<LockKey, LockEntry>) -> String {
    let (name, version, source) = key;
    let mut theirs = held
        .keys()
        .filter(|(other, _, from)| other == name && from == source)
        .map(|(_, other, _)| other);
    match (theirs.next(), theirs.next()) {
        (Some(target), None) if release_line(target) == release_line(version) => format!(
            "; bring it to {target} (see: cargo update --manifest-path \"$(git rev-parse \
             --show-toplevel)/{dir}/Cargo.toml\" -p {name}@{version} --precise {target})"
        ),
        _ => String::new(),
    }
}

/// `versions` as a reader sees them: `none` when empty, else joined by `, `.
fn listed(versions: &[String]) -> String {
    if versions.is_empty() {
        "none".to_owned()
    } else {
        versions.join(", ")
    }
}

/// The lock file of the GPU workspace.
pub const GPU_LOCK: &str = concat!(crate::workspace::gpu_workspace!(), "/Cargo.lock");

/// The lock file of the WGSL tools workspace.
pub const WGSL_LOCK: &str = concat!(crate::workspace::wgsl_workspace!(), "/Cargo.lock");

/// The Cargo tools the checks run, at the exact version they need (as `cargo install`
/// names them): the preflight refuses another version, and the CI workflow installs these.
pub const PINNED_TOOLS: [(&str, &str); 5] = [
    ("cargo-llvm-cov", "0.9.1"),
    ("cargo-mutants", "27.1.0"),
    ("cargo-deny", "0.20.2"),
    ("cargo-nextest", "0.9.152"),
    ("cargo-fuzz", "0.13.2"),
];

/// The tools of [`PINNED_TOOLS`] that CI builds from their sources, `cargo install --locked`
/// as the preflight's hint says, rather than taking a binary from its installing action.
///
/// That action knows no binary of cargo-fuzz, and for a tool it does not know it falls
/// back on downloading one from wherever cargo-binstall finds it, a third party's build
/// included (taiki-e/install-action's README, its `fallback` input, read 2026-11-26): its
/// crate's sources, at the release's lock, are the provenance the other pins have.
pub const BUILT_FROM_SOURCE: [&str; 1] = ["cargo-fuzz"];

/// What the pinned cargo-mutants ([`PINNED_TOOLS`], 27.1.0: `Mutant::mutated_code`) writes
/// after every span it mutates. Another version may write another: [`mutant_left_gate`]
/// reads this one, so a change of the pin checks it again.
pub(crate) const MUTANT_MARKER: &str = "/* ~ changed by cargo-mutants ~ */";

/// The search for [`MUTANT_MARKER`] in the Rust files of every workspace apart whose
/// mutation run mutates it in place ([`ApartWorkspace::mutated_in_place`],
/// [`apart_mutants_command`](crate::apart_mutants_command)): [`mutant_search_in`] their
/// directories.
pub(crate) fn mutant_search_command() -> Cmd {
    let dirs: Vec<&str> = ApartWorkspace::ALL
        .into_iter()
        .filter(|workspace| workspace.mutated_in_place())
        .map(ApartWorkspace::dir)
        .collect();
    mutant_search_in(&dirs)
}

/// The search for [`MUTANT_MARKER`] in the Rust files below `dirs`, tracked or not, their
/// build directories apart: grep's lines `<file>:<line>:<text>`, and its exit code 1 when it
/// finds none. On the files themselves, not through git: cargo-mutants copies no `.git` into
/// the trees where it runs the tests of xtask.
pub(crate) fn mutant_search_in(dirs: &[&str]) -> Cmd {
    let mut args = vec![
        "-rnF",
        "--include=*.rs",
        "--exclude-dir=target",
        "-e",
        MUTANT_MARKER,
        "--",
    ];
    args.extend_from_slice(dirs);
    Cmd::new("grep", &args, Dir::Root)
}

/// Checks that `found`, the lines of [`mutant_search_command`], names no file: a mutation
/// run stopped before it restored its mutant (killed, out of memory, its terminal closed)
/// leaves it in place, where the next check would test it as the code. An honest edit never
/// writes the marker, so an uncommitted change passes.
///
/// # Errors
///
/// Returns every line holding the marker, with its file.
pub(crate) fn mutant_left_gate(found: &str) -> Result<(), Failure> {
    let problems = found
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut fields = line.splitn(3, ':');
            match (fields.next(), fields.next()) {
                (Some(path), Some(number)) => remedied(
                    &format!("{path}:{number} holds cargo-mutants' marker: "),
                    &format!(
                        "restore it when it holds no change of yours (see: git restore \
                         --worktree -- ':/{}')",
                        path.replace('\'', r"'\''")
                    ),
                ),
                _ => format!("{line} holds cargo-mutants' marker"),
            }
        })
        .collect();
    verdict(
        "a mutant left in place by a stopped mutation run (each file named restores from the \
         index, which keeps what you staged, by the hint after it)",
        problems,
    )
}

/// Which version of a tool the checks need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// Any version: the tool only has to answer.
    Present,
    /// Any version, on Linux only, where the mutation tests of the checks and of
    /// `cargo xtask mutants` run it (their memory limit,
    /// [`MUTANT_TEST_RUNNER`](crate::MUTANT_TEST_RUNNER)): elsewhere its answer is not
    /// read. A bless, which mutates nothing, requires it too, as every tool of the
    /// preflight, which every command starting the tools of the checks runs whole.
    PresentOnLinux,
    /// Exactly the version of this pin of [`PINNED_TOOLS`] (name, version): the second
    /// word of its answer, as in `cargo-mutants 27.1.0`.
    Pinned((&'static str, &'static str)),
    /// Node.js, exactly the release of [`NODE_VERSION_FILE`], which CI installs.
    NodeRelease,
    /// pnpm, exactly the release the root manifest's `packageManager` names
    /// ([`package_manager_release`]), which CI installs (`pnpm/action-setup` reads it) and
    /// corepack gives: its answer, as in `10.18.3`.
    PackageManager,
    /// The Rust compiler, exactly the release of [`RUST_TOOLCHAIN_FILE`]: the second word
    /// of its answer, as in `rustc 1.99.1 (…)`.
    Toolchain,
}

/// How to install a tool, rendered from the constants it depends on so that a hint never
/// names another version than the one the checks need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Install {
    /// `cargo install --locked <name>@<version>`, from a pin of [`PINNED_TOOLS`].
    Cargo((&'static str, &'static str)),
    /// Install the [`NIGHTLY_TOOLCHAIN`] with these components.
    Nightly(&'static [&'static str]),
    /// Add these components to the [`NIGHTLY_TOOLCHAIN`].
    NightlyComponents(&'static [&'static str]),
    /// Install the Node.js release of [`NODE_VERSION_FILE`].
    Node,
    /// What to do, in words.
    Text(&'static str),
}

impl core::fmt::Display for Install {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let nightly = NIGHTLY_TOOLCHAIN.trim_start_matches('+');
        match self {
            Self::Cargo((name, version)) => write!(f, "cargo install --locked {name}@{version}"),
            Self::Nightly(components) => {
                write!(f, "rustup toolchain install {nightly}")?;
                components
                    .iter()
                    .try_for_each(|component| write!(f, " --component {component}"))
            }
            Self::NightlyComponents(components) => write!(
                f,
                "rustup component add --toolchain {nightly} {}",
                components.join(" ")
            ),
            Self::Node => write!(
                f,
                "install the Node.js release of {NODE_VERSION_FILE} (fnm, nvm and volta read it)"
            ),
            Self::Text(text) => f.write_str(text),
        }
    }
}

/// A tool the checks run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tool {
    /// Which tool it is, as the steps that run it name it
    /// ([`Action::tools`](crate::Action::tools)).
    pub id: ToolId,
    /// The program.
    pub program: &'static str,
    /// The arguments that make it print its version, proving it is installed.
    pub args: &'static [&'static str],
    /// Which version the checks need.
    pub need: Need,
    /// How to install it.
    pub install: Install,
}

/// A tool of [`TOOLS`], as a step names what it runs ([`Action::tools`](crate::Action::tools)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ToolId {
    /// git.
    Git,
    /// grep.
    Grep,
    /// Cargo, on the pinned toolchain.
    Cargo,
    /// Cargo on the [`NIGHTLY_TOOLCHAIN`].
    Nightly,
    /// Miri, a component of the [`NIGHTLY_TOOLCHAIN`].
    Miri,
    /// cargo-llvm-cov.
    LlvmCov,
    /// cargo-mutants.
    Mutants,
    /// cargo-deny.
    Deny,
    /// cargo-nextest.
    Nextest,
    /// cargo-fuzz.
    Fuzz,
    /// Node.js.
    Node,
    /// pnpm.
    Pnpm,
    /// prlimit, on Linux ([`Need::PresentOnLinux`]).
    Prlimit,
    /// The Rust compiler, the release of [`RUST_TOOLCHAIN_FILE`].
    Rustc,
    /// tar, which unpacks a vendored crate's published release.
    Tar,
}

impl ToolId {
    /// The tools this one needs to run: the Rust compiler for Cargo (whose toolchain the
    /// preflight checks through it), Node.js for pnpm, the nightly toolchain for its
    /// components and for cargo-fuzz, which builds with it.
    #[must_use]
    pub const fn needs(self) -> &'static [Self] {
        match self {
            Self::Cargo => &[Self::Rustc],
            Self::Pnpm => &[Self::Node],
            Self::Miri | Self::LlvmCov | Self::Fuzz => &[Self::Nightly],
            Self::Nightly | Self::Mutants | Self::Deny | Self::Nextest => &[Self::Cargo],
            Self::Git | Self::Grep | Self::Node | Self::Prlimit | Self::Rustc | Self::Tar => &[],
        }
    }
}

/// What a preflight requires: the tools of [`TOOLS`] it checks, a Vulkan driver or not, and
/// whether it accepts Windows.
///
/// Every command's requires every tool ([`Preflight::every`]); a part of the full check's
/// only the tools its steps run, with what they need ([`ToolId::needs`]), derived from them
/// ([`preflighted`](crate::steps::preflighted)), so that a CI job installs only what its
/// part runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preflight {
    /// The tools it checks, each once, in the order of [`TOOLS`].
    tools: Vec<ToolId>,
    /// Whether it requires a Vulkan driver on Linux.
    driver: GpuDriver,
    /// Whether it accepts Windows.
    windows: Windows,
}

impl Preflight {
    /// Every command's: every tool, a Vulkan driver, Windows refused.
    #[must_use]
    pub fn every() -> Self {
        Self {
            tools: TOOLS.iter().map(|tool| tool.id).collect(),
            driver: GpuDriver::Required,
            windows: Windows::Refused,
        }
    }

    /// The preflight requiring `used` and what each needs, in the order of [`TOOLS`],
    /// `driver` and `windows`.
    #[must_use]
    pub fn of(used: &[ToolId], driver: GpuDriver, windows: Windows) -> Self {
        let (mut needed, mut pending) = (Vec::new(), used.to_vec());
        while let Some(tool) = pending.pop() {
            if !needed.contains(&tool) {
                needed.push(tool);
                pending.extend_from_slice(tool.needs());
            }
        }
        Self {
            tools: TOOLS
                .iter()
                .map(|tool| tool.id)
                .filter(|id| needed.contains(id))
                .collect(),
            driver,
            windows,
        }
    }

    /// The tools it checks, in the order of [`TOOLS`].
    #[must_use]
    pub fn tools(&self) -> &[ToolId] {
        &self.tools
    }

    /// Whether it requires a Vulkan driver on Linux.
    #[must_use]
    pub const fn driver(&self) -> GpuDriver {
        self.driver
    }

    /// Whether it accepts Windows.
    #[must_use]
    pub const fn windows(&self) -> Windows {
        self.windows
    }
}

/// The tools the checks run.
pub const TOOLS: [Tool; 15] = [
    Tool {
        id: ToolId::Git,
        program: "git",
        args: &["--version"],
        need: Need::Present,
        install: Install::Text("install git"),
    },
    Tool {
        id: ToolId::Grep,
        program: "grep",
        args: &["--version"],
        need: Need::Present,
        install: Install::Text(
            "install grep (its search for a mutant left in place opens every check of the GPU workspace)",
        ),
    },
    Tool {
        id: ToolId::Cargo,
        program: "cargo",
        args: &["--version"],
        need: Need::Present,
        install: Install::Text(
            "install rustup (https://rustup.rs): the pinned toolchain installs itself",
        ),
    },
    Tool {
        id: ToolId::Nightly,
        program: "cargo",
        args: &[NIGHTLY_TOOLCHAIN, "--version"],
        need: Need::Present,
        install: Install::Nightly(&NIGHTLY_COMPONENTS),
    },
    Tool {
        id: ToolId::Miri,
        program: "cargo",
        args: &[NIGHTLY_TOOLCHAIN, "miri", "--version"],
        need: Need::Present,
        install: Install::NightlyComponents(&["miri", "rust-src"]),
    },
    Tool {
        id: ToolId::LlvmCov,
        program: "cargo",
        args: &["llvm-cov", "--version"],
        need: Need::Pinned(PINNED_TOOLS[0]),
        install: Install::Cargo(PINNED_TOOLS[0]),
    },
    Tool {
        id: ToolId::Mutants,
        program: "cargo",
        args: &["mutants", "--version"],
        need: Need::Pinned(PINNED_TOOLS[1]),
        install: Install::Cargo(PINNED_TOOLS[1]),
    },
    Tool {
        id: ToolId::Deny,
        program: "cargo",
        args: &["deny", "--version"],
        need: Need::Pinned(PINNED_TOOLS[2]),
        install: Install::Cargo(PINNED_TOOLS[2]),
    },
    Tool {
        id: ToolId::Nextest,
        program: "cargo",
        args: &["nextest", "--version"],
        need: Need::Pinned(PINNED_TOOLS[3]),
        install: Install::Cargo(PINNED_TOOLS[3]),
    },
    Tool {
        id: ToolId::Fuzz,
        program: "cargo",
        args: &["fuzz", "--version"],
        need: Need::Pinned(PINNED_TOOLS[4]),
        install: Install::Cargo(PINNED_TOOLS[4]),
    },
    Tool {
        id: ToolId::Node,
        program: "node",
        args: &["--version"],
        need: Need::NodeRelease,
        install: Install::Node,
    },
    Tool {
        id: ToolId::Pnpm,
        program: "pnpm",
        args: &["--version"],
        need: Need::PackageManager,
        install: Install::Text(
            "corepack enable (which gives the pnpm release packageManager names in package.json)",
        ),
    },
    Tool {
        id: ToolId::Prlimit,
        program: "prlimit",
        args: &["--version"],
        need: Need::PresentOnLinux,
        install: Install::Text(
            "install util-linux (its prlimit bounds the memory of each test program of the mutation tests)",
        ),
    },
    Tool {
        id: ToolId::Rustc,
        program: "rustc",
        args: &["--version"],
        need: Need::Toolchain,
        install: Install::Text(
            "the release of rust-toolchain.toml, which rustup installs: remove what overrides it (`rustup override unset`)",
        ),
    },
    Tool {
        id: ToolId::Tar,
        program: "tar",
        args: &["--version"],
        need: Need::Present,
        install: Install::Text(
            "install tar, the system package (it unpacks a vendored crate's published release)",
        ),
    },
];

/// The file pinning the Rust toolchain, which rustup reads.
pub const RUST_TOOLCHAIN_FILE: &str = "rust-toolchain.toml";

/// The variables that change what cargo builds or how it lints, refused by the preflight.
///
/// Set outside the repository, they would make a local check differ from CI (lints lifted,
/// another target, profile or compiler wrapper, another `clippy.toml`, a compiler acting as
/// a nightly one, which changes what a dependency's build script enables). The variable of
/// Rust's standard library at run time is among [`REFUSED_RUNTIME_VARIABLES`]. The doc tests
/// whose error codes are checked set [`BOOTSTRAP_VARIABLE`](crate::steps::BOOTSTRAP_VARIABLE)
/// for themselves alone.
pub const REFUSED_VARIABLES: [&str; 10] = [
    "RUSTFLAGS",
    "RUSTDOCFLAGS",
    "CARGO_ENCODED_RUSTFLAGS",
    "CARGO_ENCODED_RUSTDOCFLAGS",
    "RUSTC",
    "RUSTC_WRAPPER",
    "RUSTC_WORKSPACE_WRAPPER",
    "RUSTDOC",
    "CLIPPY_CONF_DIR",
    crate::steps::BOOTSTRAP_VARIABLE,
];

/// The prefixes of the variables the preflight refuses.
///
/// Those of Cargo's `build`, `target`, `profile` and `unstable` configuration
/// (`CARGO_TARGET_DIR` apart, which only moves the build, but under cargo-mutants, whose
/// preflight refuses it: [`MutationRun`]), and nextest's own settings.
/// Nextest, the test runner of every mutant run, reads its profile, retries, threads,
/// handling of a run with no test and the form of its output from `NEXTEST_` variables:
/// set outside the repository, one would retry a flaky test until it passes, run another
/// profile than the repository's, or change the log the test order is read from.
pub const REFUSED_VARIABLE_PREFIXES: [&str; 5] = [
    "CARGO_BUILD_",
    "CARGO_TARGET_",
    "CARGO_PROFILE_",
    "CARGO_UNSTABLE_",
    "NEXTEST_",
];

/// The variables of the runtimes the checks run on besides cargo's, refused by the
/// preflight, each with its runtime.
///
/// Each reaches every TypeScript check and every process their tests start, so that a
/// local check would differ from CI: Node.js's options (a preloaded module, an inspector, a
/// flag), its mode (`NODE_ENV`) and where and how it finds modules (`NODE_PATH`,
/// `NODE_PRESERVE_SYMLINKS`); what moves npm's global configuration file (`PREFIX`,
/// `DESTDIR`); and the stack Rust's standard library gives every thread spawned without a
/// size (`RUST_MIN_STACK`), which decides whether a test overflows, where
/// `RUST_TEST_THREADS` (a width variable) only changes how many run at once; each with its
/// runtime and what it changes. Node.js's other variables are
/// refused by their prefix, `NODE_`, but the reviewed `NODE_VARIABLE_EXCEPTIONS`. The
/// runtimes covered: Node.js, npm, pnpm and wgpu ([`REFUSED_RUNTIME_PREFIXES`]), and Rust's
/// standard library at run time; the Rust toolchain's variables are [`REFUSED_VARIABLES`]
/// and [`REFUSED_VARIABLE_PREFIXES`]. Rust's other run-time variables are accepted, none
/// deciding a pass or a fail under the checks' commands: the standard library's
/// `RUST_BACKTRACE` and `RUST_LIB_BACKTRACE` change only what a panic prints, libtest's
/// `RUST_TEST_NOCAPTURE` only what a test shows, and its `RUST_TEST_SHUFFLE`,
/// `RUST_TEST_SHUFFLE_SEED` and `RUST_TEST_TIME_*` take effect only under
/// `-Zunstable-options` or `--ensure-time`, which no check passes.
pub const REFUSED_RUNTIME_VARIABLES: [(&str, &str, &str); 7] = [
    (
        "NODE_OPTIONS",
        "Node.js",
        "a preloaded module, an inspector, another flag",
    ),
    (
        "NODE_ENV",
        "Node.js",
        "the mode tools and packages pick, production or development",
    ),
    (
        "NODE_PATH",
        "Node.js",
        "modules found outside the workspace's own",
    ),
    (
        "NODE_PRESERVE_SYMLINKS",
        "Node.js",
        "how the workspace's linked modules resolve",
    ),
    (
        "PREFIX",
        "npm",
        "the prefix below which its global configuration file is",
    ),
    (
        "DESTDIR",
        "npm",
        "the staging root above its prefix, where its global configuration file is",
    ),
    (
        "RUST_MIN_STACK",
        STD_RUNTIME,
        "the stack of every thread spawned without a size, libtest's test threads included",
    ),
];

/// The runtime of the Rust programs the checks build and run, whose variable changes how the
/// Rust tests run rather than how a TypeScript check runs.
const STD_RUNTIME: &str = "Rust's standard library";

/// The prefixes of the variables npm, pnpm and wgpu read their settings from.
///
/// Refused by the preflight in any case, as npm reads them (`npm_config_registry`, `NPM_CONFIG_REGISTRY`),
/// each with its runtime and what it changes: the workspace's settings are its own
/// (`pnpm-workspace.yaml`, checked by the supply-chain gate). wgpu's family (`WGPU_BACKEND`,
/// which `wgsl_test::Gpu::shared` reads, and the adapter, power and compiler choices its
/// other helpers read) would make a check prove another adapter than CI's, or none, with no
/// record of it (findings A17-1, A2-3 and D11-n2 of the second deep review of WGSL block 1).
pub const REFUSED_RUNTIME_PREFIXES: [(&str, &str, &str); 3] = [
    (
        "npm_config_",
        "npm",
        "a setting of every npm and pnpm command, read in any case",
    ),
    (
        "pnpm_config_",
        "pnpm",
        "a setting of every pnpm command, read in any case",
    ),
    (
        "WGPU_",
        GPU_RUNTIME,
        "the graphics APIs, the adapter and the backend options a GPU test opens",
    ),
];

/// The variables of the checks' other tools, refused by the preflight, each with its tool and
/// what it changes.
///
/// Set outside the repository, each would change how its tool runs its part of the checks,
/// so that a local check would differ from CI: Miri's flags, which can turn its checks off;
/// Playwright's switch of how it drives the frames of macOS 14's `WebKit` (read for its
/// revisions 2245 to 2255 alone, which Playwright 1.65.0 installs on macOS 14 only: refused
/// on every machine, though another `WebKit` ignores it); Vitest's update of its
/// snapshots, which makes a failing comparison pass (no test of the repository compares a
/// snapshot yet: refused before one does). Each read from the tool's installed code, as its
/// families are ([`REFUSED_TOOL_PREFIXES`]).
pub const REFUSED_TOOL_VARIABLES: [(&str, &str, &str); 3] = [
    (
        "MIRIFLAGS",
        "Miri",
        "the flags of every program it runs, which can turn its checks off",
    ),
    (
        "WK_DISABLE_FRAME_SESSIONS",
        "Playwright",
        "how it drives the frames of macOS 14's WebKit",
    ),
    (
        "UPDATE_SNAPSHOT",
        "Vitest",
        "whether it rewrites the snapshots a test compares with, which makes a failing \
         comparison pass",
    ),
];

/// The prefixes of the variables the checks' other tools read their settings from, refused
/// by the preflight, each with its tool and what it changes.
///
/// Refused by family, as Node.js's are, so that a setting a new release adds is refused before
/// anyone has heard of it, but the [`WIDTH_VARIABLES`](crate::WIDTH_VARIABLES), which change
/// only how many units of a tool run at once (Vitest's workers). Each family is read from the
/// tool's release the checks pin or install (the names its `--help` gives, or the variables
/// its installed code reads): cargo-mutants' options (`CARGO_MUTANTS_JOBS`,
/// `CARGO_MUTANTS_OUTPUT` and the like, from `cargo mutants --help` at its pinned release,
/// [`PINNED_TOOLS`]); Miri's settings (`MIRI_SYSROOT`, `MIRI_LIB_SRC`);
/// cargo-llvm-cov's own settings (`CARGO_LLVM_COV_TARGET_DIR`, `CARGO_LLVM_PROFDATA_FLAGS`),
/// the programs it reports and merges the coverage with and their flags (`LLVM_COV`,
/// `LLVM_PROFDATA` and their `_FLAGS`), and the profiles' file name (`LLVM_PROFILE_FILE`,
/// `LLVM_PROFILE_FILE_NAME`); Playwright's settings (`PLAYWRIGHT_BROWSERS_PATH`), its runner's
/// (`PW_TEST_REUSE_CONTEXT`, `PW_TEST_CONNECT_WS_ENDPOINT`), its own tests' (`PWTEST_`) and
/// its inspector's (`PWDEBUG`, `PWDEBUGIMPL`) and the remote Selenium hub its Chromium
/// launches go to (`SELENIUM_REMOTE_URL` and its capabilities and headers; its other
/// browsers' launches fail under it), read from its
/// installed code (1.65.0); and Vitest's (`VITEST_MODULE_DIRECTORIES`, `VITEST_VM_POOL`),
/// read the same way (5.1.0). None was observed on a run.
///
/// Knowingly not refused, though these tools read them: the variables they share with other
/// programs (`CI`, which CI sets and a local run does not by design, and which also decides
/// whether Vitest writes a missing snapshot; `GITHUB_ACTIONS`, `NODE_ENV`, `BABEL_ENV`,
/// `SSR`, `DEBUG`, the colors, the display, the XDG and browser profile directories,
/// Browserslist's settings), those a tool sets for its own workers (`VITEST`, `TEST`,
/// `TEST_WORKER_INDEX`), and those that change only a tool's logs, help or inspector
/// (`MAX_LOG_LENGTH`, `TEST_INSPECTOR_LANGUAGE`, `CLAUDECODE`): an open set, each name read
/// alone, none changing a verdict as far as the tools' code was read, which a cleared
/// environment for the tools' commands would reach where a list cannot.
pub const REFUSED_TOOL_PREFIXES: [(&str, &str, &str); 12] = [
    (
        "CARGO_MUTANTS_",
        "cargo-mutants",
        "its options read from variables: its jobs, its timeouts, where it writes its results",
    ),
    (
        "MIRI_",
        "Miri",
        "its sysroot, the library source it builds and its other settings",
    ),
    (
        "CARGO_LLVM_",
        "cargo-llvm-cov",
        "its own settings, its target directory and its flags among them",
    ),
    (
        "LLVM_COV",
        "cargo-llvm-cov",
        "the llvm-cov program that reports the coverage, and its flags",
    ),
    (
        "LLVM_PROFDATA",
        "cargo-llvm-cov",
        "the llvm-profdata program that merges the profiles, and its flags",
    ),
    (
        "LLVM_PROFILE_FILE",
        "cargo-llvm-cov",
        "where the instrumented programs write their profiles, which a pattern of its own can \
         make them overwrite",
    ),
    (
        "PLAYWRIGHT_",
        "Playwright",
        "its settings: the browsers it runs and where it finds them, its reports",
    ),
    (
        "PW_",
        "Playwright",
        "its runner's settings: tests sharing a browser context, a remote browser, a \
         transform of the sources",
    ),
    (
        "PWTEST_",
        "Playwright",
        "its own tests' settings, read by the runner too: headed browsers among them",
    ),
    (
        "PWDEBUG",
        "Playwright",
        "its inspector, which runs the browsers headed and pauses each test",
    ),
    (
        "SELENIUM_REMOTE_",
        "Playwright",
        "a remote Selenium hub its Chromium launches go to, with that hub's capabilities and \
         headers",
    ),
    (
        "VITEST_",
        "Vitest",
        "its settings: how modules resolve, its pool, its mode; its workers, a width \
         variable, apart",
    ),
];

/// The tool of `name` among [`REFUSED_TOOL_VARIABLES`] and [`REFUSED_TOOL_PREFIXES`], with
/// what it changes: none for any other name, and none for a width variable
/// ([`WIDTH_VARIABLES`](crate::WIDTH_VARIABLES)) in a family of these prefixes.
fn refused_tool(name: &str) -> Option<(&'static str, &'static str)> {
    REFUSED_TOOL_VARIABLES
        .iter()
        .find(|(variable, ..)| *variable == name)
        .or_else(|| {
            REFUSED_TOOL_PREFIXES
                .iter()
                .filter(|_| !crate::WIDTH_VARIABLES.contains(&name))
                .find(|(prefix, ..)| name.starts_with(prefix))
        })
        .map(|(_, tool, what)| (*tool, *what))
}

/// The prefixes of the GPU drivers' families, refused by the preflight.
///
/// Each with what its variables change: the Vulkan loader; Mesa, its software renderer
/// (llvmpipe, lavapipe, gallivm, Gallium), its shader compiler, its DRI drivers and the Vulkan
/// drivers of its own prefixes (RADV and its compiler ACO, ANV and Intel's, Turnip, Venus, NVK,
/// `PowerVR`, `V3DV`, `PanVK`, Zink); AMD's driver switch; NVIDIA's and GLVND's switches; and Metal.
/// Refused by default within each family, as Node.js's are: a member a new release of the
/// loader or of a driver adds is refused before anyone has heard of it, and a name the machine
/// needs is reviewed in the GPU exceptions (`GPU_VARIABLE_EXCEPTIONS`). One list on every
/// system: Vulkan is not built on macOS, but a Mac's shell reaches Linux checks too (a
/// container, a virtual machine).
///
/// Out of their reach, and of any list: a driver whose variables share no prefix of these, the
/// switches a layer installed on the machine reads (its own enable variable, named in its
/// manifest), the directories the loader searches for drivers and layers, which `HOME` and
/// the XDG variables choose, and the libraries in dyld's default fallback directories
/// (`/usr/local/lib`, where Homebrew on an Intel Mac puts a Vulkan loader, among them), which
/// dyld searches with no variable set: an open set, which a cleared environment for the GPU
/// commands, planned on the roadmap, will reach where a variable chooses it.
pub const REFUSED_GPU_PREFIXES: [(&str, &str); 27] = [
    ("VK_", "the Vulkan loader's drivers, devices and layers"),
    ("MESA_", "Mesa's drivers and their settings"),
    ("LP_", "the settings of llvmpipe, Mesa's software renderer"),
    (
        "GALLIVM_",
        "the code gallivm, the software renderer's compiler, generates",
    ),
    (
        "GALLIUM_",
        "the CPU features and drivers of Mesa's Gallium layer",
    ),
    (
        "LVP_",
        "the settings of lavapipe, Mesa's software Vulkan driver",
    ),
    ("NIR_", "the passes of NIR, Mesa's shader compiler"),
    ("DRI_", "the GPU Mesa's DRI drivers pick"),
    ("DRIRC_", "where Mesa's drivers read their configuration"),
    (
        "RADV_",
        "the settings of RADV, Mesa's Vulkan driver for AMD GPUs",
    ),
    ("ACO_", "the code ACO, RADV's shader compiler, generates"),
    (
        "ANV_",
        "the settings of ANV, Mesa's Vulkan driver for Intel GPUs",
    ),
    (
        "INTEL_",
        "the settings of Mesa's Intel drivers and their compiler",
    ),
    (
        "TU_",
        "the settings of Turnip, Mesa's Vulkan driver for Adreno GPUs",
    ),
    (
        "VN_",
        "the settings of Venus, Mesa's Vulkan driver of virtual machines",
    ),
    (
        "NVK_",
        "the settings of NVK, Mesa's Vulkan driver for NVIDIA GPUs",
    ),
    (
        "PVR_",
        "the settings of Mesa's Vulkan driver for PowerVR GPUs",
    ),
    (
        "V3DV_",
        "the settings of V3DV, Mesa's Vulkan driver for Broadcom GPUs",
    ),
    (
        "PANVK_",
        "the settings of PanVK, Mesa's Vulkan driver for Mali GPUs",
    ),
    ("ZINK_", "the settings of Zink, Mesa's OpenGL on Vulkan"),
    ("AMD_", "which AMD Vulkan driver runs, and its settings"),
    ("__NV_", "NVIDIA's driver, and which GPU renders"),
    ("__VK_", "the device filters of NVIDIA's Vulkan layers"),
    ("__GL_", "the settings of NVIDIA's driver"),
    ("__GLX_", "which vendor's library GLVND loads"),
    ("MTL_", "Metal's validation and debug layers"),
    ("METAL_", "Metal's device and what wraps it"),
];

/// The GPU drivers' variables no prefix of [`REFUSED_GPU_PREFIXES`] holds, refused by the
/// preflight, each with what it changes.
pub const REFUSED_GPU_VARIABLES: [(&str, &str); 1] = [(
    "NODEVICE_SELECT",
    "whether Mesa's device selection layer runs",
)];

/// The variables of the GPU families the preflight accepts, each with the reason it may be
/// set: a reviewed list, where a contributor whose machine needs one asks for it. The two that
/// name the machine's one Vulkan driver, where the loader's directories hold none (the remedy
/// the preflight gives when no driver is declared), accepted only so: one manifest file, and
/// no driver in the loader's directories ([`vulkan_override`]), so that they never replace the
/// system's driver nor add a second; and the loader's log, which changes nothing the tests
/// see. `VK_ADD_DRIVER_FILES` is none of them: it adds a second device beside the system's,
/// which the tests may then open.
pub(crate) const GPU_VARIABLE_EXCEPTIONS: [(&str, &str); 3] = [
    (
        "VK_DRIVER_FILES",
        "names the machine's one Vulkan driver, where the loader's directories hold none",
    ),
    (
        "VK_ICD_FILENAMES",
        "the older name the loader reads in place of VK_DRIVER_FILES",
    ),
    (
        "VK_LOADER_DEBUG",
        "makes the loader log what it does, and nothing else",
    ),
];

/// The prefixes of the dynamic linkers' variables, refused by the preflight.
///
/// Each with what its variables change: what loads a library into every program of the checks before its own,
/// where every program finds its libraries first, which variant of a library loads, and how.
/// Refused by default, but the library paths cargo itself sets (`LIBRARY_PATH_VARIABLES`),
/// checked by their value instead.
pub const REFUSED_LOADER_PREFIXES: [(&str, &str); 2] = [
    (
        "LD_",
        "the preloads, library paths and settings of the GNU dynamic linker",
    ),
    (
        "DYLD_",
        "the insertions, library paths and variants of macOS's dynamic linker",
    ),
];

/// The dynamic linker's variables no prefix of [`REFUSED_LOADER_PREFIXES`] holds, refused by
/// the preflight, each with what it changes.
pub const REFUSED_LOADER_VARIABLES: [(&str, &str); 1] = [(
    "GLIBC_TUNABLES",
    "the C library's tunables, which choose the variant of a library that loads",
)];

/// The library paths cargo sets for every program it runs.
///
/// They are `LD_LIBRARY_PATH` on Linux and `DYLD_FALLBACK_LIBRARY_PATH` on macOS, measured in
/// a program cargo 1.99.1 runs: the target directory's, the toolchain's, then what was
/// inherited, or, on macOS where nothing (or an empty value) was, the fallback entries cargo
/// appends (`$HOME/lib` while `HOME` is set and not empty, `/usr/local/lib`, `/usr/lib`).
/// Accepted by name and checked by value: each entry must be absolute and resolve, symlinks and
/// `..` included, into the target directory or the toolchain, or, in
/// `DYLD_FALLBACK_LIBRARY_PATH`, be one of cargo's fallback entries (`foreign_library_dirs`),
/// so that an inherited entry never moves a library, the Vulkan loader's included, ahead of
/// the system's. Public for the tests that run
/// xtask's binary, which remove them: under `cargo xtask mutants` they hold the entries of the
/// xtask that started the run, outside the copy the tests run in.
pub const LIBRARY_PATH_VARIABLES: [&str; 2] = ["LD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH"];

/// What the GPU variable `name` changes: one of [`REFUSED_GPU_VARIABLES`] or a name opening with
/// one of [`REFUSED_GPU_PREFIXES`], but the reviewed [`GPU_VARIABLE_EXCEPTIONS`]; none for any
/// other name.
fn refused_gpu(name: &str) -> Option<&'static str> {
    if GPU_VARIABLE_EXCEPTIONS
        .iter()
        .any(|(accepted, _)| *accepted == name)
    {
        return None;
    }
    REFUSED_GPU_VARIABLES
        .iter()
        .find(|(variable, _)| *variable == name)
        .or_else(|| {
            REFUSED_GPU_PREFIXES
                .iter()
                .find(|(prefix, _)| name.starts_with(prefix))
        })
        .map(|(_, what)| *what)
}

/// What the dynamic linker's variable `name` changes: one of [`REFUSED_LOADER_VARIABLES`] or a
/// name opening with one of [`REFUSED_LOADER_PREFIXES`], but [`LIBRARY_PATH_VARIABLES`]; none
/// for any other name.
fn refused_loader(name: &str) -> Option<&'static str> {
    if LIBRARY_PATH_VARIABLES.contains(&name) {
        return None;
    }
    REFUSED_LOADER_VARIABLES
        .iter()
        .find(|(variable, _)| *variable == name)
        .or_else(|| {
            REFUSED_LOADER_PREFIXES
                .iter()
                .find(|(prefix, _)| name.starts_with(prefix))
        })
        .map(|(_, what)| *what)
}

/// Where a library path may lead: the directories cargo's own entries resolve into, and the
/// fallback entries cargo appends on macOS.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryRoots {
    /// The target directory and the toolchain's sysroot, resolved: an entry is accepted when
    /// it resolves into one of them.
    pub under: Vec<PathBuf>,
    /// The fallback entries cargo appends to `DYLD_FALLBACK_LIBRARY_PATH`, as written
    /// (`$HOME/lib`, `/usr/local/lib`, `/usr/lib`): accepted there as they are, resolved or
    /// not, a reviewed exception, since cargo sets them for xtask itself. A fallback entry is
    /// searched only for a library not found where it was installed, and each of the three
    /// widens that search: dyld's own default, which a variable set by cargo replaces, holds
    /// `/usr/local/lib` and `/usr/lib` only for binaries built before fall 2023 (`man dyld`),
    /// and `/usr/local/lib` is where an SDK may install its libraries, the Vulkan loader among
    /// them; their content is out of the preflight's reach ([`REFUSED_GPU_PREFIXES`]). `HOME`
    /// is read from the environment, and only an absolute one counts: unset or empty, cargo
    /// appends no `$HOME/lib` either (measured), and relative, it would be an entry each
    /// program resolves in its own working directory.
    pub cargo_fallbacks: Vec<PathBuf>,
}

/// The entries of [`LIBRARY_PATH_VARIABLES`] that lead elsewhere than `roots` allow, each as
/// `(variable, entry)`, in order: one that is not absolute (an empty one, the current directory
/// to the GNU linker, among them: relative to each program's working directory, not xtask's,
/// a fallback entry included), one
/// that does not resolve (`canonical`, symlinks and `..` resolved, fails), or one resolving
/// outside every directory of `roots.under`, but one of `roots.cargo_fallbacks` in
/// `DYLD_FALLBACK_LIBRARY_PATH`; `variable` reads the environment.
pub(crate) fn foreign_library_dirs(
    variable: &dyn Fn(&str) -> Option<OsString>,
    roots: &LibraryRoots,
    canonical: &dyn Fn(&Path) -> Option<PathBuf>,
) -> Vec<(String, String)> {
    LIBRARY_PATH_VARIABLES
        .iter()
        .filter_map(|name| variable(name).map(|value| (*name, value)))
        .flat_map(|(name, value)| {
            let dyld = name == "DYLD_FALLBACK_LIBRARY_PATH";
            std::env::split_paths(&value)
                .filter(|entry| {
                    let default =
                        dyld && entry.is_absolute() && roots.cargo_fallbacks.contains(entry);
                    let inside = entry.is_absolute()
                        && canonical(entry).is_some_and(|resolved| {
                            roots.under.iter().any(|root| resolved.starts_with(root))
                        });
                    !default && !inside
                })
                .map(|entry| (name.to_owned(), entry.display().to_string()))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The runtime of the GPU tests, wgpu, whose variables change which GPU they prove rather
/// than how a TypeScript check runs.
const GPU_RUNTIME: &str = "wgpu";

/// What the preflight says of the variable `name`, already escaped and bounded
/// ([`safe_message`](crate::safe_message)), which `runtime` reads to change `what`:
/// how a TypeScript check runs, for wgpu which GPU the tests of the workspaces apart open,
/// and for Rust's standard library how the Rust tests run.
fn runtime_refusal(name: &str, runtime: &str, what: &str) -> String {
    if runtime == GPU_RUNTIME {
        format!(
            "{name} is set, which changes the GPU the tests of the workspaces apart open \
             through {runtime} ({what}): unset it"
        )
    } else if runtime == STD_RUNTIME {
        format!(
            "{name} is set, which changes how {runtime} runs the Rust tests and the programs \
             they start ({what}): unset it"
        )
    } else {
        format!(
            "{name} is set, which changes how {runtime} runs the TypeScript checks and the \
             processes their tests start ({what}): unset it"
        )
    }
}

/// The variables named `NODE_*` the preflight accepts, each with the reason it may be set: a
/// reviewed list, where a contributor whose machine needs one asks for it.
pub(crate) const NODE_VARIABLE_EXCEPTIONS: [(&str, &str); 0] = [];

/// The runtime of `name` among [`REFUSED_RUNTIME_VARIABLES`] and
/// [`REFUSED_RUNTIME_PREFIXES`], or Node.js for any other name starting with `NODE_`, the
/// case Node.js reads, with what it changes; none for a `NODE_` name of `exceptions`.
fn refused_runtime(
    name: &str,
    exceptions: &[(&str, &str)],
) -> Option<(&'static str, &'static str)> {
    let node = name.starts_with("NODE_");
    if node && exceptions.iter().any(|(accepted, _)| *accepted == name) {
        return None;
    }
    REFUSED_RUNTIME_VARIABLES
        .iter()
        .find(|(variable, ..)| *variable == name)
        .or_else(|| {
            REFUSED_RUNTIME_PREFIXES.iter().find(|(prefix, ..)| {
                name.get(..prefix.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
            })
        })
        .map(|(_, runtime, what)| (*runtime, *what))
        .or_else(|| {
            node.then_some((
                "Node.js",
                "one of its settings, refused unless reviewed in NODE_VARIABLE_EXCEPTIONS",
            ))
        })
}

/// Whether the variable `name` is one the preflight refuses.
///
/// It refuses one of [`REFUSED_VARIABLES`] or [`REFUSED_RUNTIME_VARIABLES`], a name opening
/// with one of [`REFUSED_RUNTIME_PREFIXES`] in any case, or with `NODE_` in that case but the
/// reviewed `NODE_VARIABLE_EXCEPTIONS`, a variable a crate reads at build time
/// (`BUILD_VARIABLES`: the engine block a build names, where the checks build every engine
/// block), a setting of another tool of the checks ([`REFUSED_TOOL_VARIABLES`],
/// [`REFUSED_TOOL_PREFIXES`]), a name starting with one of [`REFUSED_VARIABLE_PREFIXES`] other than
/// `CARGO_TARGET_DIR`, a GPU variable ([`REFUSED_GPU_PREFIXES`], [`REFUSED_GPU_VARIABLES`],
/// but the reviewed `GPU_VARIABLE_EXCEPTIONS`), or a dynamic linker's
/// ([`REFUSED_LOADER_PREFIXES`], [`REFUSED_LOADER_VARIABLES`], but the library paths cargo sets,
/// `LIBRARY_PATH_VARIABLES`, checked by their value).
#[must_use]
pub fn refused_variable(name: &str) -> bool {
    REFUSED_VARIABLES.contains(&name)
        || refused_gpu(name).is_some()
        || refused_loader(name).is_some()
        || refused_runtime(name, &NODE_VARIABLE_EXCEPTIONS).is_some()
        || refused_tool(name).is_some()
        || crate::test_code::BUILD_VARIABLES.contains(&name)
        || (name != "CARGO_TARGET_DIR"
            && REFUSED_VARIABLE_PREFIXES
                .iter()
                .any(|prefix| name.starts_with(prefix)))
}

/// What the environment of the checks holds that could change cargo from outside the
/// repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Environment {
    /// The operating system the checks run on, as Rust names it (`std::env::consts::OS`:
    /// `macos`, `linux`): a field of the environment, so that a test sets the host whose
    /// needs it checks, whatever machine runs it.
    pub os: &'static str,
    /// The names of the environment variables.
    pub variables: Vec<String>,
    /// The Cargo configuration files that exist outside the repository's own
    /// [`CARGO_CONFIG_FILE`] (see [`cargo_config_candidates`]).
    pub cargo_configs: Vec<String>,
    /// The npm and pnpm configuration files of the user and the machine that exist (see
    /// [`node_config_candidates`]).
    pub node_configs: Vec<String>,
    /// The directories the Vulkan loader searches for a driver, when none holds one and no
    /// variable names one (`vulkan_searched`): none when a driver is declared.
    pub vulkan_searched: Option<Vec<String>>,
    /// Why a variable naming the Vulkan driver is refused, one line each
    /// (`vulkan_override`): it names other than one manifest, or the loader's directories
    /// already hold a driver, which it would replace.
    pub vulkan_overrides: Vec<String>,
    /// The entries of the library paths that lead outside the target directory and the
    /// toolchain, as `(variable, entry)` (`foreign_library_dirs`).
    pub foreign_library_dirs: Vec<(String, String)>,
}

/// Whether a preflight requires a Vulkan driver on Linux.
///
/// Every command's does, but a part of the full check's, derived from its steps
/// ([`preflighted`](crate::steps::preflighted)), so that a part that runs no code on a GPU
/// starts in a CI job that installs no driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuDriver {
    /// One of its steps runs code on a GPU, which renders through Vulkan on Linux
    /// ([`Action::runs_gpu_code`](crate::Action::runs_gpu_code)).
    Required,
    /// None of its steps does.
    Unneeded,
}

/// Whether a preflight's command starts cargo-mutants to test mutants.
///
/// Derived from the command's steps ([`mutation_preflighted`](crate::mutation_preflighted)):
/// only such a command refuses `CARGO_TARGET_DIR`, which moves every other build harmlessly
/// but makes cargo-mutants' jobs, each in its own copy of the tree, build into one shared
/// target, so that a job can test another's build ([`TARGET_DIR_UNDER_MUTANTS`]). The
/// preflight refuses it before any work, for the steps of its own run; every step that
/// starts cargo-mutants refuses it again where it would start them, so that a command that
/// reads its steps in a later run (`check --native`, which refuses it once its parts are
/// read, before any of them runs) or runs every step whatever fails (`check --full`) starts
/// no mutant under it either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MutationRun {
    /// One of its steps starts cargo-mutants
    /// ([`Action::starts_cargo_mutants`](crate::Action::starts_cargo_mutants)).
    Starts,
    /// None of its steps does.
    Absent,
}

/// What a mutation run's preflight says of `CARGO_TARGET_DIR` when it is set.
pub const TARGET_DIR_UNDER_MUTANTS: &str = "CARGO_TARGET_DIR is set, which makes the jobs of \
     cargo-mutants, each in its own copy of the tree, build into one shared target, so that a \
     job can test another job's build and report a mutant missed or caught wrongly: unset it";

/// [`TARGET_DIR_UNDER_MUTANTS`] when `mutation` starts cargo-mutants in an `environment`
/// that sets `CARGO_TARGET_DIR`: none otherwise.
///
/// Read by its name alone, an empty value refused too: the environment holds the names of
/// the variables, not their values, and a refusal costs only an `unset`.
pub(crate) fn shared_target(environment: &Environment, mutation: MutationRun) -> Option<String> {
    (mutation == MutationRun::Starts
        && environment
            .variables
            .iter()
            .any(|name| name == "CARGO_TARGET_DIR"))
    .then(|| TARGET_DIR_UNDER_MUTANTS.to_owned())
}

/// Whether a preflight accepts Windows, where the checks need a Unix system (a POSIX shell,
/// `/dev/null`, the tools' Unix builds) and run in WSL2.
///
/// Only the Windows part's ([`Part::Windows`](crate::Part::Windows)) does: the tests of the
/// workspaces apart, on Direct3D 12, which no other part runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Windows {
    /// Every command's and every other part's.
    Refused,
    /// The Windows part's.
    Accepted,
}

/// The variables that name the Vulkan driver manifests to the loader directly, in place of its
/// directories: a driver they name is declared. Not `VK_ADD_DRIVER_FILES`, which adds a driver
/// beside the system's and is refused (it would hide that the system declares none).
pub(crate) const VULKAN_DRIVER_VARIABLES: [&str; 2] = ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"];

/// What the tests of the workspaces apart need on Linux, where they render through Vulkan.
const VULKAN_INSTALL: &str = "install a Vulkan driver, which the tests of the workspaces \
                              apart render on (on Ubuntu, mesa-vulkan-drivers: lavapipe \
                              renders on the CPU), or name its manifest with \
                              VK_DRIVER_FILES if your loader searches other system \
                              directories than these";

/// The directories the Vulkan loader searches for driver manifests on Linux, in its order,
/// each `vulkan/icd.d` below: the XDG configuration home (`XDG_CONFIG_HOME`, else
/// `$HOME/.config`), the XDG configuration directories (`XDG_CONFIG_DIRS`, else
/// `/etc/xdg`), the system's (`/usr/local/etc`, `/etc`), the XDG data home
/// (`XDG_DATA_HOME`, else `$HOME/.local/share`) and the XDG data directories
/// (`XDG_DATA_DIRS`, else `/usr/local/share:/usr/share`); `variable` reads the
/// environment, an empty variable, a home or a list, being unset as XDG says.
///
/// The system directories are those of the upstream loader as Debian and Ubuntu build it:
/// a loader built with others (`SYSCONFDIR`, a distribution's own) is told its driver
/// through `VK_DRIVER_FILES`, which the refusal names.
pub(crate) fn vulkan_driver_dirs(variable: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let home = variable("HOME").map(PathBuf::from);
    let one = |name: &str, below_home: &str| {
        variable(name)
            .filter(|set| !set.is_empty())
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|home| home.join(below_home)))
    };
    let many = |name: &str, default: &str| -> Vec<PathBuf> {
        let listed = variable(name)
            .filter(|listed| !listed.is_empty())
            .unwrap_or_else(|| OsString::from(default));
        std::env::split_paths(&listed).collect()
    };
    one("XDG_CONFIG_HOME", ".config")
        .into_iter()
        .chain(many("XDG_CONFIG_DIRS", "/etc/xdg"))
        .chain(["/usr/local/etc", "/etc"].map(PathBuf::from))
        .chain(one("XDG_DATA_HOME", ".local/share"))
        .chain(many("XDG_DATA_DIRS", "/usr/local/share:/usr/share"))
        .map(|dir| dir.join("vulkan/icd.d"))
        .collect()
}

/// Whether `dir` holds a driver manifest, a `.json` file: a link to one too, which the
/// loader follows as it opens each by its path, but neither a dangling link nor a
/// directory.
pub(crate) fn holds_a_manifest(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .is_ok_and(|entries| entries.flatten().any(|entry| is_a_manifest(&entry.path())))
}

/// The directories the Vulkan loader searches ([`vulkan_driver_dirs`]), as text, when none
/// holds a manifest (`holds`, [`holds_a_manifest`] on the machine) and none of
/// [`VULKAN_DRIVER_VARIABLES`] names one; none when a driver is declared.
pub(crate) fn vulkan_searched(
    variable: &dyn Fn(&str) -> Option<OsString>,
    holds: &dyn Fn(&Path) -> bool,
) -> Option<Vec<String>> {
    let named = VULKAN_DRIVER_VARIABLES
        .iter()
        .any(|name| variable(name).is_some_and(|value| !value.is_empty()));
    let dirs = vulkan_driver_dirs(variable);
    (!named && !dirs.iter().any(|dir| holds(dir)))
        .then(|| dirs.iter().map(|dir| dir.display().to_string()).collect())
}

/// Why each of [`VULKAN_DRIVER_VARIABLES`] that is set is refused, in their order: it must name
/// exactly one manifest, a `.json` file (`is_manifest`, a file on the machine), and only where
/// the loader's directories ([`vulkan_driver_dirs`]) hold none (`holds`, [`holds_a_manifest`]
/// on the machine), the one case it is reviewed for; otherwise it would declare several
/// devices, or replace the system's driver by another. Empty when none is set (an empty
/// variable being unset, as the loader reads it), or each names the machine's one driver.
pub(crate) fn vulkan_override(
    variable: &dyn Fn(&str) -> Option<OsString>,
    holds: &dyn Fn(&Path) -> bool,
    is_manifest: &dyn Fn(&Path) -> bool,
) -> Vec<String> {
    let system = vulkan_driver_dirs(variable)
        .into_iter()
        .find(|dir| holds(dir));
    VULKAN_DRIVER_VARIABLES
        .iter()
        .filter_map(|name| {
            let value = variable(name).filter(|value| !value.is_empty())?;
            let entries: Vec<PathBuf> = std::env::split_paths(&value).collect();
            let one = match entries.as_slice() {
                [entry] => is_manifest(entry).then_some(entry),
                _ => None,
            };
            match (one, &system) {
                (None, _) => Some(format!(
                    "{name} names {}, not one driver manifest (a .json file): it may declare \
                     several devices, which the tests may then open; name the machine's one \
                     driver's manifest, or unset it",
                    value.display()
                )),
                (Some(_), Some(dir)) => Some(format!(
                    "{name} is set while {} holds a driver, which it would replace by another: \
                     unset it (it is for a loader whose directories hold none)",
                    dir.display()
                )),
                (Some(_), None) => None,
            }
        })
        .collect()
}

/// Whether `path` is a Vulkan driver manifest: a `.json` file, or a link to one.
pub(crate) fn is_a_manifest(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "json")
        && path.is_file()
}

/// Every Cargo configuration file that cargo would read for a command run at `root`, other
/// than the repository's own [`CARGO_CONFIG_FILE`], sorted.
///
/// `config` and `config.toml` in the Cargo home (`cargo_home`, else `.cargo` in `home`),
/// and in the `.cargo` folder of `root` and of every directory above it.
#[must_use]
pub fn cargo_config_candidates(
    root: &Path,
    cargo_home: Option<OsString>,
    home: Option<OsString>,
) -> Vec<PathBuf> {
    let cargo_home = cargo_home
        .map(PathBuf::from)
        .or_else(|| home.map(|home| PathBuf::from(home).join(".cargo")));
    let own = root.join(CARGO_CONFIG_FILE);
    cargo_home
        .into_iter()
        .chain(root.ancestors().map(|dir| dir.join(".cargo")))
        .flat_map(|dir| [dir.join("config"), dir.join("config.toml")])
        .filter(|path| *path != own)
        .collect::<BTreeSet<PathBuf>>()
        .into_iter()
        .collect()
}

/// Every npm or pnpm configuration file of the user or the machine that npm or pnpm could
/// read for a command of the checks, but npm's builtin file, in npm's own directory, sorted.
///
/// The repository's own settings are
/// `pnpm-workspace.yaml`: a tracked `.npmrc` in it is refused by the supply-chain gate, and an
/// untracked one by the gates over the work tree (`untracked_read`).
///
/// The user's `.npmrc` in `home`; pnpm's `rc` below `xdg_config_home` (else, or when it is
/// empty, `.config` in `home`) and in `Library/Preferences` of `home` (pnpm's on macOS); and
/// npm's global `etc/npmrc` beside the directory of `node`, the program of the Node.js that
/// runs (npm's prefix is the directory above the one holding it, unless `PREFIX` or `DESTDIR`
/// move it, which are refused: [`REFUSED_RUNTIME_VARIABLES`]), and beside each directory of
/// programs of `path`, a shim's included: on the safe side, since npm reads one of them.
#[must_use]
pub fn node_config_candidates(
    home: Option<OsString>,
    xdg_config_home: Option<OsString>,
    path: Option<&OsStr>,
    node: Option<&Path>,
) -> Vec<PathBuf> {
    let home = home.map(PathBuf::from);
    let pnpm_config = xdg_config_home
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|home| home.join(".config")));
    let user = home.iter().flat_map(|home| {
        [
            home.join(".npmrc"),
            home.join("Library/Preferences/pnpm/rc"),
        ]
    });
    let global = path
        .iter()
        .flat_map(std::env::split_paths)
        .chain(node.and_then(Path::parent).map(Path::to_path_buf))
        .filter_map(|dir| dir.parent().map(|prefix| prefix.join("etc/npmrc")))
        .collect::<Vec<_>>();
    user.chain(pnpm_config.map(|dir| dir.join("pnpm/rc")))
        .chain(global)
        .collect::<BTreeSet<PathBuf>>()
        .into_iter()
        .collect()
}

/// The release a toolchain file pins: its line `channel = "<release>"`.
#[must_use]
pub fn toolchain_channel(toolchain: &str) -> Option<&str> {
    toolchain.lines().find_map(|line| {
        line.trim()
            .strip_prefix("channel")?
            .trim_start()
            .strip_prefix('=')?
            .trim()
            .strip_prefix('"')?
            .strip_suffix('"')
            .filter(|channel| !channel.is_empty())
    })
}

/// Reads a Node.js release as `node --version` and `.node-version` write it: `X.Y.Z`, with
/// or without a leading `v`, nothing else (no pre-release, no partial version).
#[must_use]
pub fn node_release(text: &str) -> Option<Version> {
    let text = text.trim();
    Version::parse(text.strip_prefix('v').unwrap_or(text))
}

/// The pnpm release the root manifest's `packageManager` names.
///
/// It is read in the one form corepack writes and `pnpm/action-setup` reads:
/// `pnpm@X.Y.Z+sha512.<hash>`, the hash 128 lowercase hexadecimal digits; anything else (another package manager, no hash, another hash, a
/// range, a manifest that is no JSON object) is no release.
#[must_use]
pub fn package_manager_release(manifest: &str) -> Option<Version> {
    let value = serde_json::from_str::<serde_json::Value>(manifest).ok()?;
    let field = value.get("packageManager")?.as_str()?;
    let (release, hash) = field.strip_prefix("pnpm@")?.split_once("+sha512.")?;
    let hexadecimal = hash
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if hash.len() == PACKAGE_MANAGER_HASH_DIGITS && hexadecimal {
        Version::parse(release)
    } else {
        None
    }
}

/// The hexadecimal digits of the SHA-512 hash `packageManager` carries: 512 bits, four
/// per digit.
pub const PACKAGE_MANAGER_HASH_DIGITS: usize = 128;

/// What is wrong with pnpm answering `version` when the root manifest is `manifest`: a
/// manifest naming no release, or another release than its; nothing when it is that one.
///
/// Corepack's pnpm runs the release `packageManager` names, so a mismatch means another pnpm
/// comes first on `PATH`, or corepack is off: the remedy names both, in prose, since enabling
/// corepack cures only the second, and its hint waits for #24 step 275.
fn pnpm_problem(version: &str, manifest: &str) -> Option<String> {
    package_manager_release(manifest).map_or_else(
        || {
            Some(format!(
                "{ROOT_PACKAGE_JSON} must name the pnpm release the checks run as its \
                 packageManager: \"pnpm@X.Y.Z+sha512.<hash>\", as corepack writes it"
            ))
        },
        |release| {
            (Version::parse(version) != Some(release)).then(|| {
                format!(
                    "pnpm {version} is installed, the checks need {release} of packageManager \
                     in {ROOT_PACKAGE_JSON}: another pnpm comes first on PATH, or corepack is \
                     off: remove that pnpm, or put first on PATH the directory of the \
                     corepack PATH finds, then enable corepack if it is off, which writes \
                     there the pnpm that runs the release packageManager names"
                )
            })
        },
    )
}

/// Whether a Node.js release is at [`NODE_FLOOR`] or later.
pub(crate) fn supported(release: Version) -> bool {
    (release.major, release.minor) >= NODE_FLOOR
}

/// The oldest Node.js release the packages support, major and minor: the `engines` of
/// every `package.json` is exactly `>=` this release (checked by [`release_gate`](crate::release::release_gate)).
pub const NODE_FLOOR: (u64, u64) = (22, 18);

/// Why the refused variable `name` stops the checks, and that it is to be unset: what it
/// changes, by the kind of variable it is (a GPU one, a loader's, another tool's, a
/// runtime's, else cargo's), the name escaped and bounded ([`safe_message`](crate::safe_message)),
/// since the environment may give it any byte but `=` and NUL.
fn refusal(name: &str) -> String {
    let shown = crate::safe_message(name);
    if let Some(what) = refused_gpu(name) {
        return format!(
            "{shown} is set, which changes the GPU driver the tests of the workspaces apart run \
             on or how it runs ({what}): unset it"
        );
    }
    if let Some(what) = refused_loader(name) {
        return format!(
            "{shown} is set, which changes the code every program of the checks loads ({what}): \
             unset it"
        );
    }
    if let Some((tool, what)) = refused_tool(name) {
        return format!(
            "{shown} is set, which changes how {tool} runs its part of the checks ({what}): \
             unset it"
        );
    }
    refused_runtime(name, &NODE_VARIABLE_EXCEPTIONS).map_or_else(
        || format!("{shown} is set, which changes what cargo builds or how it lints: unset it"),
        |(runtime, what)| runtime_refusal(&shown, runtime, what),
    )
}

/// The refusal of a command whose preflight refuses Windows, run there: every command but
/// the Windows part, which runs natively ([`Windows`]).
const OFF_PLATFORM: &str = "this command runs on macOS and Linux: on Windows, run it in WSL2";

/// Checks the platform and the tools the checks need.
///
/// `ask` asks one tool of [`TOOLS`] for its version, and the gate asks each tool `preflight`
/// requires ([`Preflight::tools`]), in that order, and no other, so that no answer can be missing
/// or another tool's: it answers the version line, or why asking failed (a missing program, a
/// missing cargo subcommand or toolchain, a broken install). Every one must answer (`prlimit` on
/// Linux only, [`Need::PresentOnLinux`]), the Cargo tools at their pinned version and Node.js at
/// exactly the release of `node_version` (the text of [`NODE_VERSION_FILE`], which CI installs, so
/// that the local Node.js is CI's), and the Rust compiler at exactly the release of `toolchain`
/// (the text of [`RUST_TOOLCHAIN_FILE`]: an override, a `+toolchain` or `RUSTUP_TOOLCHAIN` would
/// replace it), pnpm at exactly the release `manifest` (the text of [`ROOT_PACKAGE_JSON`]) names
/// ([`package_manager_release`]), on a platform the checks support (`environment.os`: macOS or
/// Linux; Windows through WSL2, or natively when `preflight` accepts it, [`Preflight::windows`]),
/// in an `environment` that sets none of the variables of [`refused_variable`] and has no Cargo
/// configuration outside the repository's own, nor an npm or pnpm configuration file of the user's
/// or the machine's ([`node_config_candidates`]); on Linux when `preflight` requires it
/// ([`Preflight::driver`]), with a Vulkan driver declared to the loader; and, when `mutation` is
/// [`MutationRun::Starts`], with no `CARGO_TARGET_DIR`, which only that refuses
/// ([`TARGET_DIR_UNDER_MUTANTS`]).
///
/// # Errors
///
/// Returns one failure listing every problem found, each with how to fix it: an
/// unsupported platform, a tool that did not answer (with its own reason), or a tool at a
/// version the checks do not accept (Node.js included, which must be `node_version`, and
/// the Rust compiler, which must be the channel of `toolchain`, and pnpm, which must be the
/// release of `manifest`, a manifest naming none refused too), a refused variable, a
/// Cargo configuration file outside the repository, an npm or pnpm configuration file of the
/// user's or the machine's, a Vulkan driver required and not found, or `CARGO_TARGET_DIR`
/// set for a command that starts cargo-mutants.
pub fn preflight_gate(
    ask: &mut dyn FnMut(&Tool) -> Result<String, CommandFailure>,
    node_version: &str,
    toolchain: &str,
    manifest: &str,
    environment: &Environment,
    preflight: &Preflight,
    mutation: MutationRun,
) -> Result<(), Failure> {
    let os = environment.os;
    let mut problems = Vec::new();
    if os == "windows" && preflight.windows == Windows::Refused {
        problems.push(OFF_PLATFORM.to_owned());
    }
    let required = TOOLS
        .iter()
        .filter(|tool| preflight.tools.contains(&tool.id));
    for tool in required {
        let answer = ask(tool);
        if tool.need == Need::PresentOnLinux && os != "linux" {
            continue;
        }
        let install = tool.install;
        let version = match &answer {
            Err(failure) => {
                problems.push(format!("{failure}; to install: {install}"));
                continue;
            }
            Ok(version) => version.trim(),
        };
        match tool.need {
            Need::Present | Need::PresentOnLinux => {}
            Need::NodeRelease => {
                let expected = node_release(node_version);
                if expected.is_none() || node_release(version) != expected {
                    problems.push(format!(
                        "Node.js {version} is installed, the checks need {}: {install}",
                        node_version.trim()
                    ));
                }
            }
            Need::PackageManager => problems.extend(pnpm_problem(version, manifest)),
            Need::Toolchain => match toolchain_channel(toolchain) {
                None => problems.push(format!(
                    "{RUST_TOOLCHAIN_FILE} must pin one release: channel = \"X.Y.Z\""
                )),
                Some(channel) => {
                    if version.split_whitespace().nth(1) != Some(channel) {
                        problems.push(format!(
                            "{version} is installed, the checks need {channel} of {RUST_TOOLCHAIN_FILE}: {install}"
                        ));
                    }
                }
            },
            Need::Pinned((name, needed)) => {
                if version.split_whitespace().nth(1) != Some(needed) {
                    problems.push(format!(
                        "{version} is installed, the checks need {name} {needed}: {install}"
                    ));
                }
            }
        }
    }
    problems.extend(
        environment
            .variables
            .iter()
            .filter(|name| refused_variable(name))
            .map(|name| refusal(name)),
    );
    problems.extend(shared_target(environment, mutation));
    problems.extend(environment.vulkan_overrides.iter().cloned());
    problems.extend(environment.foreign_library_dirs.iter().map(|(variable, entry)| {
        let loads = if variable == "LD_LIBRARY_PATH" {
            "would load its libraries, the Vulkan loader included, from there first"
        } else {
            "would load from there any library, the Vulkan loader included, not found where it \
             was installed"
        };
        format!(
            "{variable} names {entry}, which is not an absolute path leading into the target \
             directory or the toolchain once resolved (symlinks and `..` included): every \
             program of the checks {loads}; remove it from {variable}"
        )
    }));
    if os == "linux"
        && preflight.driver == GpuDriver::Required
        && let Some(searched) = &environment.vulkan_searched
    {
        problems.push(format!(
            "no Vulkan driver declared to the loader (searched {}; {} unset); to install: \
             {VULKAN_INSTALL}",
            searched.join(", "),
            VULKAN_DRIVER_VARIABLES.join(" and ")
        ));
    }
    problems.extend(environment.node_configs.iter().map(|path| {
        format!(
            "{path} may configure every npm or pnpm command here (each file npm or pnpm could \
             read is refused): move it away (the configuration of the repository is \
             pnpm-workspace.yaml)"
        )
    }));
    problems.extend(environment.cargo_configs.iter().map(|path| {
        format!(
            "{path} configures every cargo command here: move it away (the configuration of the repository is {CARGO_CONFIG_FILE})"
        )
    }));
    verdict("the checks cannot run here", problems)
}

#[cfg(test)]
#[path = "preflight_tests.rs"]
mod tests;
