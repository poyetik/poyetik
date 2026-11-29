//! The pins more than one file states, each held to its one source: the targets the
//! toolchain installs to [`PORTABILITY_TARGETS`], the Node.js types to [`NODE_FLOOR`], and
//! the install command the README gives to [`PINNED_TOOLS`]. pnpm's own release is held to
//! the root manifest's `packageManager` by the preflight
//! ([`package_manager_release`](crate::package_manager_release)), since it is a fact of the
//! machine, not of the tree.

use crate::{
    preflight::{NODE_FLOOR, PINNED_TOOLS, RUST_TOOLCHAIN_FILE},
    steps::{Failure, verdict},
    supply_chain::PNPM_WORKSPACE,
    workspace::PORTABILITY_TARGETS,
};

/// The README of the repository, which tells how to install the tools.
pub const README: &str = "README.md";

/// The package of the Node.js types, which the catalog pins for every package.
pub const NODE_TYPES: &str = "@types/node";

/// The fields of a manifest that name dependencies, each of which may name
/// [`NODE_TYPES`].
pub const DEPENDENCY_FIELDS: [&str; 4] = [
    "dependencies",
    "devDependencies",
    "optionalDependencies",
    "peerDependencies",
];

/// The one line of [`RUST_TOOLCHAIN_FILE`] that names its targets: exactly
/// [`PORTABILITY_TARGETS`], in their order, the native targets among them.
#[must_use]
pub fn toolchain_targets_line() -> String {
    let targets = PORTABILITY_TARGETS
        .iter()
        .map(|target| format!("\"{target}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!("targets = [{targets}]")
}

/// The one line of the catalog of [`PNPM_WORKSPACE`] that pins [`NODE_TYPES`].
///
/// It names the types of the [`NODE_FLOOR`] release line, any patch of it (`~X.Y.0`), so that no package is
/// typed against an API newer than the oldest Node.js it supports.
#[must_use]
pub fn node_types_line() -> String {
    format!(
        "  \"{NODE_TYPES}\": \"~{}.{}.0\"",
        NODE_FLOOR.0, NODE_FLOOR.1
    )
}

/// The command that installs the Cargo tools at the versions the checks require, as the
/// README gives it: `cargo install --locked` and every pin of [`PINNED_TOOLS`], in order.
#[must_use]
pub fn install_command() -> String {
    let tools = PINNED_TOOLS
        .iter()
        .map(|(name, version)| format!("{name}@{version}"))
        .collect::<Vec<_>>()
        .join(" ");
    format!("cargo install --locked {tools}")
}

/// Checks that each pin more than one file states is the one its source gives.
///
/// `toolchain` is the text of [`RUST_TOOLCHAIN_FILE`], whose one line opening with
/// `targets` must be [`toolchain_targets_line`]; `workspace` the text of
/// [`PNPM_WORKSPACE`], whose every line naming [`NODE_TYPES`] but its comments must be
/// [`node_types_line`], once, in its `catalog:`; `packages` every package manifest with its path, each of which
/// names [`NODE_TYPES`] in its [`DEPENDENCY_FIELDS`] only as `catalog:`; and `readme` the
/// text of [`README`], whose every line naming `cargo install --locked` gives exactly
/// [`install_command`], once at least. Each of these reads one form only: any other
/// spelling of the same pin (a dotted key, a second line, a comment after it) is refused
/// with the form it must take.
///
/// # Errors
///
/// Returns every pin found away from its source, each with the form it must take.
pub fn tied_versions_gate(
    toolchain: &str,
    workspace: &str,
    packages: &[(String, String)],
    readme: &str,
) -> Result<(), Failure> {
    let mut problems = Vec::new();
    let targets = toolchain_targets_line();
    let named: Vec<&str> = toolchain
        .lines()
        .filter(|line| line.trim_start().starts_with("targets"))
        .collect();
    if named != [targets.as_str()] {
        problems.push(format!(
            "{RUST_TOOLCHAIN_FILE} must install exactly PORTABILITY_TARGETS, on one line: {targets}"
        ));
    }
    let types = node_types_line();
    if pins_of_types(workspace) != [(types.as_str(), Some("catalog:"))] {
        problems.push(format!(
            "{PNPM_WORKSPACE} must pin {NODE_TYPES} once, in its catalog, to the types of \
             NODE_FLOOR: {}",
            types.trim_start()
        ));
    }
    for (path, manifest) in packages {
        let json = serde_json::from_str::<serde_json::Value>(manifest).ok();
        for field in DEPENDENCY_FIELDS {
            let range = json
                .as_ref()
                .and_then(|value| value.get(field))
                .and_then(|dependencies| dependencies.get(NODE_TYPES));
            if range.is_some_and(|range| range.as_str() != Some("catalog:")) {
                problems.push(format!(
                    "{path}: {field} names {NODE_TYPES} at another range than the catalog's: \
                     \"{NODE_TYPES}\": \"catalog:\""
                ));
            }
        }
    }
    let command = install_command();
    let installs: Vec<&str> = readme
        .lines()
        .filter(|line| line.contains("cargo install --locked"))
        .collect();
    if installs.is_empty()
        || installs
            .iter()
            .any(|line| !line.contains(&format!("`{command}`")))
    {
        problems.push(format!(
            "{README} must give the Cargo tools at the versions of PINNED_TOOLS, on each line \
             that installs them: `{command}`"
        ));
    }
    verdict("the pins and their sources", problems)
}

/// Each line of `workspace` naming [`NODE_TYPES`], its comments apart, with the top-level
/// key whose block it stands in: the last line above it opening with no space, no `#` and
/// not blank.
fn pins_of_types(workspace: &str) -> Vec<(&str, Option<&str>)> {
    let mut key = None;
    let mut pins = Vec::new();
    for line in workspace.lines() {
        if !line.starts_with([' ', '#']) && !line.is_empty() {
            key = Some(line);
        }
        if line.contains(NODE_TYPES) && !line.trim_start().starts_with('#') {
            pins.push((line, key));
        }
    }
    pins
}

#[cfg(test)]
#[path = "tied_tests.rs"]
mod tests;
