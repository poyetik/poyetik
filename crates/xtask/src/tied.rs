//! The pins more than one file states, each held to its one source: the targets the
//! toolchain installs to [`PORTABILITY_TARGETS`] and [`WINDOWS_TARGET`], the Node.js types to [`NODE_FLOOR`], and
//! the install command the README gives to [`PINNED_TOOLS`]. pnpm's own release is held to
//! the root manifest's `packageManager` by the preflight
//! ([`package_manager_release`](crate::package_manager_release)), since it is a fact of the
//! machine, not of the tree.

use crate::{
    preflight::{NODE_FLOOR, PINNED_TOOLS, RUST_TOOLCHAIN_FILE},
    steps::{Failure, verdict},
    supply_chain::PNPM_WORKSPACE,
    workspace::{PORTABILITY_TARGETS, WINDOWS_TARGET},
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

/// The one line of [`RUST_TOOLCHAIN_FILE`] that names its targets.
///
/// Exactly [`PORTABILITY_TARGETS`], in their order, the native targets among them, then
/// [`WINDOWS_TARGET`], which the Windows lints of the workspaces apart check against.
#[must_use]
pub fn toolchain_targets_line() -> String {
    let targets = PORTABILITY_TARGETS
        .iter()
        .chain([&WINDOWS_TARGET])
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
            "{RUST_TOOLCHAIN_FILE} must install exactly PORTABILITY_TARGETS and WINDOWS_TARGET, on \
             one line: {targets}"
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

/// The most characters a part's summary may hold once plain ([`plain_summary`]).
///
/// A choice,
/// not a measurement (decided 2026-11-29), so that every row of a folder's parts table, and
/// the manifest description shown as plain text by crates.io and npm, reads as one summary.
pub const SUMMARY_LIMIT: usize = 300;

/// The row of `name` in a folder's parts table, `readme`: the text of its second cell, on
/// the one line opening with `` | `name` `` or `` | `name/` ``.
#[must_use]
pub fn part_row<'text>(readme: &'text str, name: &str) -> Option<&'text str> {
    let openings = [format!("| `{name}` "), format!("| `{name}/` ")];
    readme.lines().find_map(|line| {
        openings
            .iter()
            .find_map(|opening| line.strip_prefix(opening.as_str()))
            .and_then(|rest| rest.split_once("| "))
            .and_then(|(_, cell)| cell.strip_suffix(" |"))
    })
}

/// A row's summary as a manifest states it.
///
/// It is the row's text without its one trailing
/// parenthetical (`(no_std, no unsafe)`, the commands), the backticks dropped and every run of
/// whitespace one space, as crates.io and npm show a description.
#[must_use]
pub fn plain_summary(row: &str) -> String {
    let row = row.trim_end();
    let mut depth = 0_usize;
    let mut kept = row;
    if row.ends_with(')') {
        for (at, character) in row.char_indices().rev() {
            match character {
                ')' => depth = depth.saturating_add(1),
                '(' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        kept = row.get(..at).unwrap_or(row);
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    kept.replace('`', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The description a manifest states, in its one form: a `Cargo.toml`'s one line
/// `description = "…"` (no escape, no other string form), a `package.json`'s `description`.
fn description(path: &str, manifest: &str) -> Option<String> {
    if path.ends_with("package.json") {
        let value = serde_json::from_str::<serde_json::Value>(manifest).ok()?;
        return value.get("description")?.as_str().map(str::to_owned);
    }
    let lines: Vec<&str> = manifest
        .lines()
        .filter(|line| line.trim_start().starts_with("description"))
        .collect();
    let [line] = lines.as_slice() else {
        return None;
    };
    let text = line.strip_prefix("description = \"")?.strip_suffix('"')?;
    (!text.contains(['"', '\\'])).then(|| text.to_owned())
}

/// Checks that each part's manifest describes it as its folder's parts table does.
///
/// `manifests` are the `Cargo.toml` and `package.json` of every part, with their paths
/// (`crates/audio-core/Cargo.toml`); `readmes` the tracked READMEs. Each part's folder
/// README (one absent is the [`readme_gate`](crate::readme_gate)'s to report) holds a row for it ([`part_row`]), whose summary ([`plain_summary`]) is at most
/// [`SUMMARY_LIMIT`] characters, and each manifest of the part states exactly that summary
/// as its description, in its one form.
///
/// # Errors
///
/// Returns every part without a row, every row too long, and every manifest whose
/// description is absent, in another form, or another text than its row's.
pub fn descriptions_gate(
    manifests: &[(String, String)],
    readmes: &[(String, String)],
) -> Result<(), Failure> {
    let mut problems = Vec::new();
    let mut long = alloc::collections::BTreeSet::new();
    for (path, manifest) in manifests {
        let Some((part, _)) = path.rsplit_once('/') else {
            problems.push(format!("{path}: a manifest outside any part"));
            continue;
        };
        let Some((folder, name)) = part.rsplit_once('/') else {
            problems.push(format!("{path}: a part outside any folder of parts"));
            continue;
        };
        let readme = format!("{folder}/README.md");
        // A folder without a README is the README gate's to say.
        let Some((_, text)) = readmes.iter().find(|(candidate, _)| *candidate == readme) else {
            continue;
        };
        let Some(row) = part_row(text, name) else {
            problems.push(format!(
                "{readme} has no row for {name} in its parts table: | `{name}` | <its summary> |"
            ));
            continue;
        };
        let summary = plain_summary(row);
        let length = summary.chars().count();
        // Said once per row, not once per manifest of its part.
        if length > SUMMARY_LIMIT && long.insert(part) {
            problems.push(format!(
                "{readme}: the row of {name} is {length} characters once plain, more than \
                 SUMMARY_LIMIT ({SUMMARY_LIMIT}): move its detail to the part's own docs"
            ));
        }
        match description(path, manifest) {
            Some(found) if found == summary => {}
            Some(found) => problems.push(format!(
                "{path}: its description is \"{found}\", its row in {readme} says \"{summary}\""
            )),
            None => problems.push(format!(
                "{path}: no description in its one form, which must be its row's in {readme}: \
                 \"{summary}\""
            )),
        }
    }
    verdict("descriptions tied to the parts tables", problems)
}

#[cfg(test)]
#[path = "tied_tests.rs"]
mod tests;
