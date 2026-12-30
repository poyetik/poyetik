//! The supply-chain configuration xtask owns, and its gate.

use crate::{
    steps::{Cmd, Dir, Failure, verdict},
    workspace::{CargoWorkspace, package_args},
};

/// The Dependabot configuration.
pub const DEPENDABOT: &str = ".github/dependabot.yml";

/// The pnpm workspace configuration.
pub const PNPM_WORKSPACE: &str = "pnpm-workspace.yaml";

/// The cargo-deny configuration.
pub const DENY_TOML: &str = "deny.toml";

/// The root manifest of the pnpm workspace.
pub const ROOT_PACKAGE_JSON: &str = "package.json";

/// The files outside [`PNPM_WORKSPACE`] from which pnpm reads settings or runs code.
///
/// As git pathspecs: npm configuration files, and pnpm's hooks files in either module form,
/// each refused wherever it is tracked ([`supply_chain_gate`]).
pub const PNPM_SETTINGS_FILES: [&str; 3] = ["*.npmrc", "*.pnpmfile.cjs", "*.pnpmfile.mjs"];

/// The files [`supply_chain_gate`] reads, in the order it takes their texts.
pub const SUPPLY_CHAIN_FILES: [&str; 7] = [
    DENY_TOML,
    DEPENDABOT,
    PNPM_WORKSPACE,
    ROOT_PACKAGE_JSON,
    GPU_DENY_TOML,
    WGSL_DENY_TOML,
    FUZZ_DENY_TOML,
];

/// The cargo-deny configuration of the GPU workspace
/// ([`GPU_WORKSPACE`](crate::workspace::GPU_WORKSPACE)), exactly [`gpu_deny_config`].
pub const GPU_DENY_TOML: &str = concat!(crate::workspace::gpu_workspace!(), "/deny.toml");

/// The first lines of [`gpu_deny_config`], in place of [`DENY_CONFIG`]'s two.
pub const GPU_DENY_HEADER: &str = r"# Supply-chain policy of the GPU workspace (cargo-deny): the root's (deny.toml), without its
# libm feature ban (wgpu's tree turns them on; xtask proves none reaches the CPU reference this
# workspace builds, `cpu_reference_gate`), with the exceptions of wgpu's tree.
# Exactly what xtask builds from the root's (`gpu_deny_config`).
";

/// What the GPU workspace's policy adds to the root's.
///
/// The licenses and duplicates of wgpu's tree, each allowed for its crate only, each duplicate at its exact version (the
/// maintainer's decision, 2026-11-16).
pub const GPU_DENY_EXCEPTIONS: &str = r#"# wgpu's tree: libloading (loads the Vulkan and DirectX libraries) is ISC, foldhash
# (hashbrown's hasher) Zlib, both permissive; allowed for those crates only.
[[licenses.exceptions]]
crate = "libloading"
allow = ["ISC"]

[[licenses.exceptions]]
crate = "foldhash"
allow = ["Zlib"]

# wgpu's tree holds two versions of each, which this workspace cannot choose: gpu-allocator's
# hashbrown beside naga's, zerocopy-derive's syn beside bytemuck_derive's. The older of each
# pair is skipped, at its exact version.
[[bans.skip]]
crate = "hashbrown@0.16.1"

[[bans.skip]]
crate = "syn@2.0.119"
"#;

/// The cargo-deny configuration of the WGSL tools workspace
/// ([`WGSL_WORKSPACE`](crate::workspace::WGSL_WORKSPACE)), exactly [`wgsl_deny_config`].
pub const WGSL_DENY_TOML: &str = concat!(crate::workspace::wgsl_workspace!(), "/deny.toml");

/// The first lines of [`wgsl_deny_config`], in place of [`DENY_CONFIG`]'s two.
pub const WGSL_DENY_HEADER: &str = r"# Supply-chain policy of the WGSL tools workspace (cargo-deny): the root's (deny.toml), without
# its libm feature ban (no engine crate is built here), with the exceptions of wgpu's tree.
# Exactly what xtask builds from the root's (`wgsl_deny_config`).
";

/// What the WGSL tools workspace's policy adds to the root's.
///
/// Exactly the GPU workspace's ([`GPU_DENY_EXCEPTIONS`]): the WGSL tools build the GPU
/// renderer's wgpu and the packages beneath it, at the same versions
/// (`shared_gpu_versions_gate`).
pub const WGSL_DENY_EXCEPTIONS: &str = GPU_DENY_EXCEPTIONS;

/// The cargo-deny configuration of the WGSL fuzzing workspace
/// ([`FUZZ_WORKSPACE`](crate::workspace::FUZZ_WORKSPACE)), exactly [`fuzz_deny_config`].
pub const FUZZ_DENY_TOML: &str = concat!(crate::workspace::fuzz_workspace!(), "/deny.toml");

/// The first lines of [`fuzz_deny_config`], in place of [`DENY_CONFIG`]'s two.
pub const FUZZ_DENY_HEADER: &str = r"# Supply-chain policy of the WGSL fuzzing workspace (cargo-deny): the root's (deny.toml),
# without its libm feature ban (no engine crate is built here), with the exceptions of wgpu's
# tree and of libFuzzer's crate. Exactly what xtask builds from the root's (`fuzz_deny_config`).
";

/// What the WGSL fuzzing workspace's policy adds to the root's.
///
/// The WGSL tools workspace's ([`WGSL_DENY_EXCEPTIONS`]), since its targets build wgsl-test,
/// then NCSA for `libfuzzer-sys` alone (the maintainer's decision, 2026-11-26).
pub const FUZZ_DENY_EXCEPTIONS: &str = r#"
# libFuzzer's crate states `(MIT OR Apache-2.0) AND NCSA`, its vendored libFuzzer's license
# before LLVM's relicensing; the vendored files' own headers say `Apache-2.0 WITH
# LLVM-exception`, and libfuzzer-sys's issue 130 proposes that string. Allowed for that crate
# only, until a release states the new one.
[[licenses.exceptions]]
crate = "libfuzzer-sys"
allow = ["NCSA"]
"#;

/// The ban of `libm`'s features in [`DENY_CONFIG`], from its comment to the section after
/// it: the one part of the root's policy the workspaces apart do without, building no crate
/// of the engine.
const LIBM_BAN: (&str, &str) = ("# libm without any feature", "[sources]");

/// The cargo-deny configuration of the GPU workspace: `apart_deny_config` of
/// [`GPU_DENY_HEADER`] and [`GPU_DENY_EXCEPTIONS`].
#[must_use]
pub fn gpu_deny_config() -> String {
    apart_deny_config(GPU_DENY_HEADER, GPU_DENY_EXCEPTIONS)
}

/// The cargo-deny configuration of the WGSL tools workspace: `apart_deny_config` of
/// [`WGSL_DENY_HEADER`] and [`WGSL_DENY_EXCEPTIONS`].
#[must_use]
pub fn wgsl_deny_config() -> String {
    apart_deny_config(WGSL_DENY_HEADER, WGSL_DENY_EXCEPTIONS)
}

/// The cargo-deny configuration of the WGSL fuzzing workspace: `apart_deny_config` of
/// [`FUZZ_DENY_HEADER`], then [`WGSL_DENY_EXCEPTIONS`] and [`FUZZ_DENY_EXCEPTIONS`].
#[must_use]
pub fn fuzz_deny_config() -> String {
    apart_deny_config(
        FUZZ_DENY_HEADER,
        &format!("{WGSL_DENY_EXCEPTIONS}{FUZZ_DENY_EXCEPTIONS}"),
    )
}

/// The cargo-deny configuration of a workspace apart.
///
/// [`DENY_CONFIG`] with `header` for its first two lines and without its ban of `libm`'s
/// features (`LIBM_BAN`), then `exceptions` after an empty line. Derived, so that a change
/// of the root's policy is every workspace's too.
fn apart_deny_config(header: &str, exceptions: &str) -> String {
    let body = DENY_CONFIG.splitn(3, '\n').nth(2).unwrap_or_default();
    let (before, rest) = body.split_once(LIBM_BAN.0).unwrap_or((body, ""));
    let after = rest
        .find(LIBM_BAN.1)
        .and_then(|at| rest.get(at..))
        .unwrap_or_default();
    format!("{header}{before}{after}\n{exceptions}")
}

/// The cargo-deny configuration, exactly.
///
/// Licenses, advisories (no advisory ignored), bans (no duplicate crate skipped, `libm`
/// with no feature, as the engine uses it) and sources. Only developers edit [`DENY_TOML`],
/// so its whole text is xtask's: an exception (an advisory ignored, a crate skipped, a
/// license allowed) is a change of xtask. An allowance no crate uses fails the check, in each
/// section where cargo-deny has a level for it: measured on 2026-11-27 with cargo-deny
/// 0.20.2, every workspace's policy passes so, and a license allowed that no crate uses
/// fails (`license-not-encountered`); a skip matching no crate it only warns of.
pub const DENY_CONFIG: &str = r#"# Supply-chain policy (cargo-deny). Exactly xtask's `DENY_CONFIG`: a change, an exception
# included, is made in both.
[graph]
all-features = true

[licenses]
allow = [
  "MIT",
  "Apache-2.0",
  # unicode-ident (the Unicode identifier tables of the Rust tokenizers and, in the
  # workspaces apart, of the WGSL ones, at build time and at run time): the permissive
  # license of the Unicode data tables.
  "Unicode-3.0",
]
confidence-threshold = 0.93
private = { ignore = true }
# An allowance no crate uses is refused, in each section with a level for it (cargo-deny 0.20.2
# has none for a `bans.skip` matching no crate: it only warns of one).
unused-allowed-license = "deny"
unused-license-exception = "deny"

[advisories]
yanked = "deny"
unused-ignored-advisory = "deny"

[bans]
multiple-versions = "deny"
wildcards = "deny"
allow-wildcard-paths = true

# libm without any feature, as the engine depends on it: a dependency enabling one (num-traits'
# `libm`, through proptest's `no_std`, turns on its `arch` paths) would make the tests run
# other code than the shipped engine.
[[bans.features]]
crate = "libm"
exact = true
allow = []

[sources]
unknown-registry = "deny"
unknown-git = "deny"
allow-registry = ["https://github.com/rust-lang/crates.io-index"]
unused-allowed-source = "deny"
"#;

/// The Dependabot configuration, exactly.
///
/// Every proposal runs the full Quality workflow, so each ecosystem keeps at most three open
/// at once (`open-pull-requests-limit`), and npm's and the actions' updates of a week come
/// as one proposal each (`groups`; GitHub's Dependabot options reference, read 2026-12-22).
/// Each ecosystem waits a week before it proposes a release (`cooldown`), so that a
/// hijacked one is likely found and yanked first; Cargo's proposes each crate both
/// workspaces declare directly for both at once (`group-by: dependency-name`), which the
/// shared versions gate ([`shared_versions_gate`](crate::dependencies::shared_versions_gate))
/// requires. A crate one workspace resolves only through another crate is proposed for the
/// other alone (version updates propose the crates a manifest declares, GitHub's Dependabot
/// options reference, `allow`), and the gate refuses that proposal until both lock files
/// agree: it is the safety net, the grouping a convenience. Security updates are never grouped
/// by name (`group-by` is for version updates only, the same reference) and are off for the
/// repository (`gh api repos/<owner>/<repository>/automated-security-fixes`, read 2026-11-23:
/// not enabled; vulnerability alerts on): a patched release of a crate a manifest declares
/// comes by a version update, after its week; any other, by hand, in both lock files. No grouped proposal has been observed yet. Only
/// developers edit [`DEPENDABOT`], so its whole text is xtask's.
pub const DEPENDABOT_CONFIG: &str = concat!(
    r"# Proposes dependency updates. Every proposal runs the full Quality workflow, so the
# proposals are grouped and at most three of each ecosystem are open at once.
# Exactly xtask's `DEPENDABOT_CONFIG`: a change is made in both.
version: 2
updates:
  - package-ecosystem: cargo
    directories:
      - /
      - /",
    crate::workspace::gpu_workspace!(),
    r"
      - /",
    crate::workspace::wgsl_workspace!(),
    r"
      - /",
    crate::workspace::fuzz_workspace!(),
    r#"
    schedule:
      interval: weekly
    # Proposals go to the dev branch, and a train carries them to main with the rest of
    # its work (GitHub's Dependabot options reference, `target-branch`, read 2026-12-24).
    # Only that branch's manifests are then checked, and these settings no longer apply to
    # security updates, which go to the default branch (the same reference); they are off
    # for the repository (see the cargo entry's groups).
    target-branch: dev
    # At most three proposals of this ecosystem open at once (`open-pull-requests-limit`,
    # GitHub's Dependabot options reference, read 2026-12-22; security updates keep their own).
    open-pull-requests-limit: 3
    # A release is proposed only once it is a week old, so that a hijacked one is likely
    # found and yanked first.
    cooldown:
      default-days: 7
    commit-message:
      prefix: build
    # One proposal per crate for every workspace, for a crate they declare directly, so
    # that their lock files move together: the check refuses a crate they share at two
    # versions. Version updates propose only the crates a manifest declares (GitHub's
    # Dependabot options reference, `allow`); a crate one workspace resolves only through
    # another crate moves in the other's lock file alone, refused until both agree. Grouping
    # by name is for version updates only (the same reference, `group-by`): a security
    # update, off for the repository (its settings, read 2026-11-23; alerts are on), would
    # move one lock file alone, refused alike. No grouped proposal has been observed yet.
    groups:
      every-workspace:
        patterns:
          - "*"
        group-by: dependency-name
    # wgpu and naga move together: every workspace pins both at the versions wgpu's tree
    # agrees on, and grouping by name makes one proposal per crate, never one for two
    # names (GitHub's Dependabot options reference, `group-by`, read 2026-11-29). So naga
    # alone is never proposed, a proposal of it alone being always refused; wgpu still is,
    # every release of it, and its proposal, refused while naga lags, is where naga is
    # bumped by hand to the version the new wgpu requires. A vulnerability of either is
    # refused by cargo-deny's advisory check at every check, whatever Dependabot proposes.
    ignore:
      - dependency-name: "naga"
  - package-ecosystem: npm
    directory: /
    schedule:
      interval: weekly
    # Proposals go to the dev branch, as the cargo entry says.
    target-branch: dev
    # At most three proposals of this ecosystem open at once (`open-pull-requests-limit`,
    # GitHub's Dependabot options reference, read 2026-12-22; security updates keep their own).
    open-pull-requests-limit: 3
    # A release is proposed only once it is a week old, so that a hijacked one is likely
    # found and yanked first.
    cooldown:
      default-days: 7
    commit-message:
      prefix: build
    # One proposal for every package update of a week (GitHub's Dependabot options reference,
    # `groups`, read 2026-12-22), since each proposal runs the full Quality workflow.
    groups:
      every-package:
        patterns:
          - "*"
    # No major version of two tools whose majors are decisions, not updates: TypeScript's
    # next major is a migration of its own (a roadmap card), and @types/node follows the
    # Node version the packages require (pnpm-workspace.yaml's catalog), moved with it.
    ignore:
      - dependency-name: typescript
        update-types:
          - version-update:semver-major
      - dependency-name: "@types/node"
        update-types:
          - version-update:semver-major
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
    # Proposals go to the dev branch, as the cargo entry says.
    target-branch: dev
    # At most three proposals of this ecosystem open at once (`open-pull-requests-limit`,
    # GitHub's Dependabot options reference, read 2026-12-22; security updates keep their own).
    open-pull-requests-limit: 3
    # A release is proposed only once it is a week old, so that a hijacked one is likely
    # found and yanked first.
    cooldown:
      default-days: 7
    commit-message:
      prefix: ci
    # One proposal for every action update of a week (GitHub's Dependabot options reference,
    # `groups`, read 2026-12-22), since each proposal runs the full Quality workflow.
    groups:
      every-action:
        patterns:
          - "*"
"#,
);

/// The top-level keys of [`PNPM_WORKSPACE`], each exactly once.
///
/// Dependabot edits the values of `overrides` and `catalog`, so the file is read by its
/// keys, not compared whole; any other key (`onlyBuiltDependencies` …) but [`AUDIT_CONFIG`]
/// and [`RELEASE_AGE_EXCLUSIONS`] is a setting xtask has not reviewed.
pub const PNPM_WORKSPACE_KEYS: [&str; 5] = [
    "packages",
    "minimumReleaseAge",
    "overrides",
    "catalog",
    "nodeLinker",
];

/// The layout of `node_modules` the workspace pins, pnpm's default, so that a user's
/// setting cannot give the checks another.
pub const NODE_LINKER: &str = "nodeLinker: isolated";

/// The one optional top-level key of [`PNPM_WORKSPACE`]: the register of the advisories
/// `pnpm audit` ignores, at most once.
///
/// Accepted only as `auditConfig:` alone on its line, then `  ignoreGhsas:` and one
/// `    - <id>` line per advisory, each id a GitHub advisory id as GitHub writes it, with its
/// reason on a comment line `# <id> (<package>): <reason>` at column 0, naming the package
/// the advisory is about, continued on the comment lines right under it that open with `#  `,
/// citing the roadmap step that removes it (`#N step M`); absent when the register is empty.
/// The license step refuses an advisory ignored in a package an app ships
/// (`shipped_exceptions_gate`, the license step's): an exception
/// covers development tools only. Any other audit setting (`ignoreCves`, an
/// advisory without its reason) is a setting xtask has not reviewed.
pub const AUDIT_CONFIG: &str = "auditConfig";

/// The other optional top-level key of [`PNPM_WORKSPACE`]: the register of the packages
/// installed although younger than [`MINIMUM_RELEASE_AGE`], at most once.
///
/// Accepted only as `minimumReleaseAgeExclude:` alone on its line, then one `  - <package>`
/// line per package, as npm names it, `  - "@<scope>/<name>"` when it is scoped, since YAML
/// reads no plain value opening with `@`, each once ([`release_age_exclusions_gate`]); absent
/// when the register is empty. A package is excluded only to install a release that fixes a
/// published advisory (decided by the maintainer on 2026-12-05: a security fix is never held
/// back a week), and stays excluded as long as its override pins it. Each package has:
/// - its reason on a comment line `# <package> fixes GHSA-xxxx-xxxx-xxxx: <reason>` at
///   column 0, naming the advisory the release fixes, continued on the comment lines right
///   under it that open with `#  `;
/// - an override `"<package>": "<x.y.z>"` under `overrides`, pinning it to one version, since
///   pnpm 10.18.3 reads an entry only by the package's name (measured 2026-12-01: an entry
///   `cross-spawn@7.1.2` still refused that version for its age), so that no other version
///   enters through the exclusion;
/// - in [`PNPM_LOCK`], every resolution of the package (its keys under `packages` and
///   `snapshots`) at that version, and at least one.
///
/// So the exclusion is a traced exception of the maintainer, like an advisory of
/// [`AUDIT_CONFIG`], and anything else (a range, a version selector, a package without its
/// reason) is a setting xtask has not reviewed.
pub const RELEASE_AGE_EXCLUSIONS: &str = "minimumReleaseAgeExclude";

/// The pnpm lock file, whose resolutions of the packages of [`RELEASE_AGE_EXCLUSIONS`]
/// [`release_age_exclusions_gate`] reads.
pub const PNPM_LOCK: &str = "pnpm-lock.yaml";

/// The opening of a line of the list of [`RELEASE_AGE_EXCLUSIONS`], before the package.
const EXCLUDED_PACKAGE: &str = "  - ";

/// The words between a package and the advisory in the reason of its exclusion.
const EXCLUDED_FIXES: &str = " fixes ";

/// The line under [`AUDIT_CONFIG`] that opens its list of advisories.
const IGNORED_ADVISORIES: &str = "  ignoreGhsas:";

/// The opening of a line of the list of [`IGNORED_ADVISORIES`], before the advisory's id.
const IGNORED_ADVISORY: &str = "    - ";

/// The opening of a comment line of the file.
const COMMENT_OPENING: &str = "# ";

/// The opening of a GitHub advisory id ([`advisory_id`]).
const ADVISORY_OPENING: &str = "GHSA-";

/// The opening of a comment line that continues the reason above it (a hanging indent).
const REASON_CONTINUED: &str = "#  ";

/// The characters of the groups of a GitHub advisory id.
const ADVISORY_ALPHABET: &str = "23456789cfghjmpqrvwx";

/// Whether `text` is a GitHub advisory id as GitHub writes it: `GHSA-`, then three groups of
/// four characters of [`ADVISORY_ALPHABET`], joined by dashes.
fn advisory_id(text: &str) -> bool {
    text.strip_prefix(ADVISORY_OPENING).is_some_and(|groups| {
        let groups: Vec<&str> = groups.split('-').collect();
        groups.len() == 3
            && groups.iter().all(|group| {
                group.len() == 4 && group.chars().all(|found| ADVISORY_ALPHABET.contains(found))
            })
    })
}

/// A reason of an ignored advisory ([`written_reasons`]).
struct Reason<'text> {
    /// The line it opens on, from 1.
    at: usize,
    /// The advisory's id.
    id: &'text str,
    /// The package the advisory is about, as npm names it.
    package: &'text str,
    /// Its text, continuation lines joined.
    text: String,
    /// The comment line right under it that is not read as its continuation, with its
    /// number, if any: one that opens neither with [`REASON_CONTINUED`] nor another reason.
    unread: Option<(usize, &'text str)>,
}

/// The packages of the advisories `text`, the pnpm workspace configuration, gives a reason
/// for, each (line of its reason, advisory id, package), in the order of the file: those of
/// the reasons in their one form, which the supply-chain gate requires of every advisory
/// `pnpm audit` ignores ([`supply_chain_gate`]); a reason in another form, which that gate
/// refuses, names none.
pub(crate) fn ignored_packages(text: &str) -> Vec<(usize, &str, &str)> {
    written_reasons(text)
        .0
        .into_iter()
        .map(|reason| (reason.at, reason.id, reason.package))
        .collect()
}

/// Whether `text` is a package's name as npm writes it: lower-case letters, digits and
/// `-._~`, scoped or not (`@scope/name`).
fn package_name(text: &str) -> bool {
    let name = |part: &str| {
        !part.is_empty()
            && part.chars().all(|character| {
                character.is_ascii_lowercase()
                    || character.is_ascii_digit()
                    || "-._~".contains(character)
            })
    };
    text.strip_prefix('@').map_or_else(
        || name(text),
        |scoped| {
            scoped
                .split_once('/')
                .is_some_and(|(scope, rest)| name(scope) && name(rest))
        },
    )
}

/// The package a line of [`RELEASE_AGE_EXCLUSIONS`] names, `entry` being what follows its
/// [`EXCLUDED_PACKAGE`]: a package of an npm name, written bare, or in double quotes when it
/// is scoped, since YAML reads no plain value opening with `@` (pnpm refuses the bare form,
/// measured on 2026-12-30), and in no other form (a bare name quoted, single quotes, a quote
/// left open).
fn excluded_name(entry: &str) -> Option<&str> {
    let name = if entry.starts_with('@') {
        None
    } else {
        entry
            .strip_prefix('"')
            .and_then(|quoted| quoted.strip_suffix('"'))
            .filter(|quoted| quoted.starts_with('@'))
            .or_else(|| (!entry.starts_with('"')).then_some(entry))
    };
    name.filter(|name| package_name(name))
}

/// What follows the [`COMMENT_OPENING`] of `line` when it is a comment that opens with an
/// advisory id ([`ADVISORY_OPENING`]): a line that opens a reason, well written or not.
fn reason_comment(line: &str) -> Option<&str> {
    let comment = line.strip_prefix(COMMENT_OPENING)?;
    comment.starts_with(ADVISORY_OPENING).then_some(comment)
}

/// The reasons of the ignored advisories `text` gives ([`Reason`]), and the problems of the
/// lines that open one ([`reason_comment`]) and are not one.
///
/// A reason is the comment line `# <id> (<package>): <reason>`, at column 0 anywhere in the
/// file, the package as npm names it ([`package_name`]), the reason not empty, continued on
/// the comment lines right under it that open with [`REASON_CONTINUED`]; each advisory has
/// one.
fn written_reasons(text: &str) -> (Vec<Reason<'_>>, Vec<String>) {
    let lines: Vec<&str> = text.lines().collect();
    let mut reasons: Vec<Reason<'_>> = Vec::new();
    let mut problems = Vec::new();
    for (at, line) in (1_usize..).zip(&lines) {
        let Some(comment) = reason_comment(line) else {
            continue;
        };
        let entry = comment
            .split_once(": ")
            .and_then(|(head, reason)| {
                let (id, package) = head.split_once(" (")?;
                Some((id, package.strip_suffix(')')?, reason.trim()))
            })
            .filter(|(id, package, reason)| {
                advisory_id(id) && package_name(package) && !reason.is_empty()
            });
        match entry {
            None => problems.push(format!(
                "{PNPM_WORKSPACE}:{at}: `{line}`, where xtask reads a reason as `# GHSA-… \
                 (<package>): <reason>`, continued on lines opening with `{REASON_CONTINUED}`"
            )),
            Some((id, ..)) if reasons.iter().any(|reason| reason.id == id) => problems.push(
                format!("{PNPM_WORKSPACE}:{at}: the reason of `{id}` a second time"),
            ),
            Some((id, package, first)) => {
                let continued: Vec<&str> = lines
                    .iter()
                    .skip(at)
                    .map_while(|next| next.strip_prefix(REASON_CONTINUED))
                    .map(str::trim)
                    .collect();
                let after = at.saturating_add(continued.len());
                let unread = lines
                    .get(after)
                    .filter(|next| next.starts_with('#') && reason_comment(next).is_none())
                    .map(|next| (after.saturating_add(1), *next));
                let joined: Vec<&str> = core::iter::once(first).chain(continued).collect();
                reasons.push(Reason {
                    at,
                    id,
                    package,
                    text: joined.join(" "),
                    unread,
                });
            }
        }
    }
    (reasons, problems)
}

/// The problems of the advisories [`AUDIT_CONFIG`] ignores against their `reasons`
/// ([`written_reasons`]): a reason that cites no roadmap step, an advisory without its
/// reason, a reason of no advisory ignored, and, when the key is `present`, an empty list.
fn audit_problems(ignored: &[(usize, &str)], reasons: &[Reason<'_>], present: bool) -> Vec<String> {
    let mut problems: Vec<String> = reasons
        .iter()
        .filter(|reason| {
            crate::citations::line_citations(&reason.text, false)
                .0
                .is_empty()
        })
        .map(|reason| {
            let unread = reason.unread.map_or_else(String::new, |(line, text)| {
                format!("; line {line}, `{text}`, is not read as its continuation")
            });
            format!(
                "{PNPM_WORKSPACE}:{}: the reason of `{}` cites no roadmap step (`#N step M`) \
                 that removes the exception (a reason is continued on the lines right under \
                 it opening with `{REASON_CONTINUED}`){unread}",
                reason.at, reason.id
            )
        })
        .collect();
    problems.extend(
        ignored
            .iter()
            .filter(|(_, id)| !reasons.iter().any(|reason| reason.id == *id))
            .map(|(at, id)| {
                format!(
                    "{PNPM_WORKSPACE}:{at}: `{id}` ignored by pnpm audit without its reason: \
                     write `# {id} (<package>): <reason>, removed by #N step M` at column 0"
                )
            }),
    );
    problems.extend(
        reasons
            .iter()
            .filter(|reason| !ignored.iter().any(|(_, known)| *known == reason.id))
            .map(|reason| {
                format!(
                    "{PNPM_WORKSPACE}:{}: the reason of `{}`, which `{AUDIT_CONFIG}` does not \
                     ignore: an exception's reason goes with it",
                    reason.at, reason.id
                )
            }),
    );
    if present && ignored.is_empty() {
        problems.push(format!(
            "{PNPM_WORKSPACE}: `{AUDIT_CONFIG}` ignores no advisory: remove the key, absent \
             while the register of exceptions is empty"
        ));
    }
    problems
}

/// The line of [`PNPM_WORKSPACE`] that sets how old a release must be before pnpm installs
/// it: a week, in minutes.
pub const MINIMUM_RELEASE_AGE: &str = "minimumReleaseAge: 10080";

/// The first line where `found` and `expected` differ, numbered from 1, with both lines
/// (`None` past the end of a text), or `None` when they are equal.
pub(crate) fn first_difference<'text>(
    found: &'text str,
    expected: &'text str,
) -> Option<(usize, Option<&'text str>, Option<&'text str>)> {
    let found: Vec<&str> = found.split('\n').collect();
    let expected: Vec<&str> = expected.split('\n').collect();
    (0..found.len().max(expected.len()))
        .map(|at| {
            (
                at.saturating_add(1),
                found.get(at).copied(),
                expected.get(at).copied(),
            )
        })
        .find(|(_, found, expected)| found != expected)
}

/// The problem of `line`, line `at` under [`AUDIT_CONFIG`], if any: it is accepted as
/// [`IGNORED_ADVISORIES`] once, which sets `listing`, then as an [`IGNORED_ADVISORY`] of an
/// id not yet in `ignored`, which it joins. Any other line is refused, its kind said: a
/// comment (indented, or after an advisory: a reason is written at column 0), a line of
/// spaces, an advisory whose id is not as GitHub writes it, or a setting.
fn audit_line_problem<'text>(
    at: usize,
    line: &'text str,
    listing: &mut bool,
    ignored: &mut Vec<(usize, &'text str)>,
) -> Option<String> {
    if line == IGNORED_ADVISORIES && !*listing {
        *listing = true;
        None
    } else if let Some(id) = line
        .strip_prefix(IGNORED_ADVISORY)
        .filter(|id| *listing && advisory_id(id))
    {
        if ignored.iter().any(|(_, known)| *known == id) {
            Some(format!(
                "{PNPM_WORKSPACE}:{at}: `{id}` ignored a second time"
            ))
        } else {
            ignored.push((at, id));
            None
        }
    } else if line.trim_start().starts_with('#')
        || line.starts_with(IGNORED_ADVISORY) && line.contains(" #")
    {
        Some(format!(
            "{PNPM_WORKSPACE}:{at}: `{line}`, a comment under `{AUDIT_CONFIG}`: a reason is \
             written at column 0, `# <id> (<package>): <reason>`, continued on lines opening \
             with `{REASON_CONTINUED}`"
        ))
    } else if line.trim().is_empty() {
        Some(format!(
            "{PNPM_WORKSPACE}:{at}: a line of spaces under `{AUDIT_CONFIG}`: leave it empty"
        ))
    } else if *listing && line.starts_with(IGNORED_ADVISORY) {
        Some(format!(
            "{PNPM_WORKSPACE}:{at}: `{line}`, an advisory id not as GitHub writes it: `GHSA-` \
             then three groups of four characters of `{ADVISORY_ALPHABET}`, lower case, \
             joined by `-`"
        ))
    } else {
        Some(format!(
            "{PNPM_WORKSPACE}:{at}: `{line}`, not a line xtask accepts under `{AUDIT_CONFIG}` \
             (`{IGNORED_ADVISORIES}`, then one `{IGNORED_ADVISORY}GHSA-…` per advisory): a \
             setting of pnpm is a change of xtask"
        ))
    }
}

/// The problems of `text`, the pnpm workspace configuration: a top-level line (one starting
/// at column 0, comments apart) that is not a key of [`PNPM_WORKSPACE_KEYS`],
/// [`AUDIT_CONFIG`] or [`RELEASE_AGE_EXCLUSIONS`] (whose lines [`release_age_exclusions_gate`]
/// reads), or this one not alone on its line, a key twice, a key of [`PNPM_WORKSPACE_KEYS`] missing, a release age
/// other than [`MINIMUM_RELEASE_AGE`], a layout other than [`NODE_LINKER`], and an audit exception not in its one form or without
/// its reason ([`AUDIT_CONFIG`]).
pub(crate) fn pnpm_workspace_problems(text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let mut seen = Vec::new();
    let mut current = "";
    let mut listing = false;
    let mut ignored: Vec<(usize, &str)> = Vec::new();
    for (at, line) in (1_usize..).zip(text.lines()) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with(char::is_whitespace) {
            if current == AUDIT_CONFIG {
                problems.extend(audit_line_problem(at, line, &mut listing, &mut ignored));
            }
            continue;
        }
        let key = line.split_once(':').map_or(line, |(key, _)| key);
        current = key;
        if !PNPM_WORKSPACE_KEYS.contains(&key)
            && key != AUDIT_CONFIG
            && key != RELEASE_AGE_EXCLUSIONS
        {
            problems.push(format!(
                "{PNPM_WORKSPACE}:{at}: `{line}`, not a top-level key xtask accepts ({}, \
                 {AUDIT_CONFIG}, {RELEASE_AGE_EXCLUSIONS}): a setting of pnpm is a change of \
                 xtask",
                PNPM_WORKSPACE_KEYS.join(", ")
            ));
        } else if seen.contains(&key) {
            problems.push(format!("{PNPM_WORKSPACE}:{at}: `{key}` a second time"));
        } else if key == "minimumReleaseAge" && line != MINIMUM_RELEASE_AGE {
            problems.push(format!(
                "{PNPM_WORKSPACE}:{at}: `{line}`, where xtask requires `{MINIMUM_RELEASE_AGE}`"
            ));
        } else if key == "nodeLinker" && line != NODE_LINKER {
            problems.push(format!(
                "{PNPM_WORKSPACE}:{at}: `{line}`, where xtask requires `{NODE_LINKER}`"
            ));
        } else if key == AUDIT_CONFIG && line.strip_prefix(AUDIT_CONFIG) != Some(":") {
            problems.push(format!(
                "{PNPM_WORKSPACE}:{at}: `{line}`, where xtask accepts `{AUDIT_CONFIG}:` alone, \
                 its advisories on the lines under it"
            ));
        } else if key == RELEASE_AGE_EXCLUSIONS
            && line.strip_prefix(RELEASE_AGE_EXCLUSIONS) != Some(":")
        {
            problems.push(format!(
                "{PNPM_WORKSPACE}:{at}: `{line}`, where xtask accepts \
                 `{RELEASE_AGE_EXCLUSIONS}:` alone, its packages on the lines under it"
            ));
        }
        seen.push(key);
    }
    problems.extend(
        PNPM_WORKSPACE_KEYS
            .iter()
            .filter(|key| !seen.contains(key))
            .map(|key| format!("{PNPM_WORKSPACE} lacks the top-level key `{key}`")),
    );
    let (reasons, reason_problems) = written_reasons(text);
    problems.extend(reason_problems);
    problems.extend(audit_problems(
        &ignored,
        &reasons,
        seen.contains(&AUDIT_CONFIG),
    ));
    problems
}

/// Checks the supply-chain configuration.
///
/// `texts` are those of [`SUPPLY_CHAIN_FILES`], in its order: [`DENY_TOML`] is exactly
/// [`DENY_CONFIG`] and [`DEPENDABOT`] exactly [`DEPENDABOT_CONFIG`]; [`PNPM_WORKSPACE`]
/// holds the top-level keys of [`PNPM_WORKSPACE_KEYS`] alone, each once, its release age
/// [`MINIMUM_RELEASE_AGE`], the layout of `node_modules` [`NODE_LINKER`], and at most the
/// register of [`AUDIT_CONFIG`] beside them, in its one form, and the key of
/// [`RELEASE_AGE_EXCLUSIONS`] (whose register [`release_age_exclusions_gate`] reads); and [`ROOT_PACKAGE_JSON`] holds no `pnpm` key, from which pnpm
/// reads settings too. `settings_files` are the tracked files of [`PNPM_SETTINGS_FILES`],
/// each refused: pnpm reads settings in an npm configuration file (`.npmrc`:
/// `minimum-release-age-exclude` …), and runs the code of a hooks file (`.pnpmfile.cjs`,
/// `.pnpmfile.mjs`) at every install, which rewrites the manifests it resolves
/// (`readPackage`) and its settings (`updateConfig`). So a crate's advisory ignored (in
/// [`DENY_CONFIG`]), a crate skipped or a release age shortened is a change of xtask,
/// reviewed as such; an npm advisory ignored, or a package excluded from the release age, is
/// a traced exception of the maintainer, a line of one of [`PNPM_WORKSPACE`]'s registers with
/// its reason and the roadmap step that removes it, in the one form [`AUDIT_CONFIG`] or
/// [`RELEASE_AGE_EXCLUSIONS`] documents.
///
/// # Errors
///
/// Returns every difference, unaccepted key, `pnpm` key, npm configuration file and pnpm
/// hooks file, or why the root manifest is not a JSON object.
pub fn supply_chain_gate(texts: &[String; 7], settings_files: &[String]) -> Result<(), Failure> {
    let [
        deny,
        dependabot,
        pnpm,
        package,
        gpu_deny,
        wgsl_deny,
        fuzz_deny,
    ] = texts;
    let mut problems = Vec::new();
    let gpu = gpu_deny_config();
    let wgsl = wgsl_deny_config();
    let fuzz = fuzz_deny_config();
    for (path, text, name, expected) in [
        (DENY_TOML, deny, "DENY_CONFIG", DENY_CONFIG),
        (
            DEPENDABOT,
            dependabot,
            "DEPENDABOT_CONFIG",
            DEPENDABOT_CONFIG,
        ),
        (GPU_DENY_TOML, gpu_deny, "gpu_deny_config", gpu.as_str()),
        (WGSL_DENY_TOML, wgsl_deny, "wgsl_deny_config", wgsl.as_str()),
        (FUZZ_DENY_TOML, fuzz_deny, "fuzz_deny_config", fuzz.as_str()),
    ] {
        if let Some((line, found, wanted)) = first_difference(text, expected) {
            let shown = |side: Option<&str>| match side {
                None => "the end".to_owned(),
                Some("") => "an empty line".to_owned(),
                Some(written) => format!("`{written}`"),
            };
            problems.push(format!(
                "{path}:{line}: {}, where xtask's `{name}` has {}: the file is xtask's, so a \
                 change of its policy (an exception included) is a change of xtask",
                shown(found),
                shown(wanted)
            ));
        }
    }
    problems.extend(pnpm_workspace_problems(pnpm));
    match serde_json::from_str::<serde_json::Value>(package)
        .ok()
        .as_ref()
        .and_then(serde_json::Value::as_object)
    {
        None => problems.push(format!("{ROOT_PACKAGE_JSON} is not a JSON object")),
        Some(manifest) if manifest.contains_key("pnpm") => problems.push(format!(
            "{ROOT_PACKAGE_JSON} holds a `pnpm` key, from which pnpm reads settings: they go in \
             {PNPM_WORKSPACE}, whose keys xtask checks"
        )),
        Some(_) => {}
    }
    problems.extend(settings_files.iter().map(|path| {
        if path.contains(".pnpmfile.") {
            format!(
                "{path}: a pnpm hooks file, whose code pnpm runs at every install, rewriting \
                 the manifests it resolves (`readPackage`) and its settings (`updateConfig`): \
                 a setting goes in {PNPM_WORKSPACE}, whose keys xtask checks"
            )
        } else {
            format!(
                "{path}: an npm configuration file, from which pnpm reads settings \
                 (`minimum-release-age-exclude` …): they go in {PNPM_WORKSPACE}, whose keys \
                 xtask checks"
            )
        }
    }));
    verdict("the supply-chain configuration", problems)
}

/// Whether `text` is one exact version, `<major>.<minor>.<patch>` in digits: no range, no
/// tag, no selector.
fn exact_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|digit| digit.is_ascii_digit()))
}

/// The lines under the top-level key `key` of `text`, each with its number from 1, up to the
/// next line at column 0 that is not a comment, comments and empty lines included.
fn lines_under<'text>(text: &'text str, key: &str) -> Vec<(usize, &'text str)> {
    let mut under = None;
    let mut lines = Vec::new();
    for (at, line) in (1_usize..).zip(text.lines()) {
        if !line.is_empty() && !line.starts_with(char::is_whitespace) && !line.starts_with('#') {
            under = Some(line == format!("{key}:"));
        } else if under == Some(true) {
            lines.push((at, line));
        }
    }
    lines
}

/// The versions `lock`, the pnpm lock file, resolves `package` to: those of its keys
/// `<package>@<version>` under `packages` and `snapshots`, quoted or not, a snapshot's peers
/// (`(…)`) apart.
fn locked_versions<'text>(lock: &'text str, package: &str) -> Vec<&'text str> {
    ["packages", "snapshots"]
        .into_iter()
        .flat_map(|section| lines_under(lock, section))
        .filter_map(|(_, line)| {
            let key = line.strip_prefix("  ")?.strip_suffix(':')?;
            let key = key
                .strip_prefix('\'')
                .and_then(|quoted| quoted.strip_suffix('\''))
                .unwrap_or(key);
            let key = key.split_once('(').map_or(key, |(resolved, _)| resolved);
            let (name, version) = key.rsplit_once('@')?;
            (name == package).then_some(version)
        })
        .collect()
}

/// The problems of the reason of `package`'s exclusion from the release age, listed at line
/// `at` of `lines` (those of [`PNPM_WORKSPACE`]): missing, or not in its form (no advisory
/// id, or no reason after it).
fn exclusion_reason_problems(lines: &[&str], package: &str, at: usize) -> Vec<String> {
    let opening = format!("{COMMENT_OPENING}{package}{EXCLUDED_FIXES}");
    let Some((reason_at, line)) = (1_usize..)
        .zip(lines)
        .find(|(_, line)| line.starts_with(&opening))
    else {
        return vec![format!(
            "{PNPM_WORKSPACE}:{at}: `{package}` excluded from the release age without its \
             reason: write `{opening}GHSA-xxxx-xxxx-xxxx: <reason>` at column 0, naming the \
             advisory the release fixes"
        )];
    };
    if line
        .strip_prefix(&opening)
        .and_then(|rest| rest.split_once(": "))
        .is_some_and(|(advisory, reason)| advisory_id(advisory) && !reason.trim().is_empty())
    {
        Vec::new()
    } else {
        vec![format!(
            "{PNPM_WORKSPACE}:{reason_at}: `{line}`, where xtask reads the reason of an \
             exclusion as `{COMMENT_OPENING}<package>{EXCLUDED_FIXES}GHSA-xxxx-xxxx-xxxx: \
             <reason>`, continued on lines opening with `{REASON_CONTINUED}`"
        )]
    }
}

/// The problems of the pin of `package`, excluded from the release age at line `at`:
/// `overrides` (the lines under that key of [`PNPM_WORKSPACE`]) hold no override pinning it
/// to one version, or `lock` ([`PNPM_LOCK`]) resolves it to another version or not at all.
fn exclusion_pin_problems(
    overrides: &[(usize, &str)],
    lock: &str,
    package: &str,
    at: usize,
) -> Vec<String> {
    let quoted = format!("  \"{package}\": \"");
    let Some(pinned) = overrides.iter().find_map(|(_, line)| {
        line.strip_prefix(&quoted)
            .and_then(|value| value.strip_suffix('"'))
            .filter(|value| exact_version(value))
    }) else {
        return vec![format!(
            "{PNPM_WORKSPACE}:{at}: `{package}` excluded from the release age without an \
             override pinning it to one version: write `\"{package}\": \"<x.y.z>\"` under \
             `overrides`"
        )];
    };
    let versions = locked_versions(lock, package);
    let mut problems = Vec::new();
    if versions.is_empty() {
        problems.push(format!(
            "{PNPM_LOCK} resolves no `{package}`, which {PNPM_WORKSPACE} excludes from the \
             release age at {pinned}"
        ));
    }
    problems.extend(
        versions
            .into_iter()
            .filter(|version| *version != pinned)
            .map(|version| {
                format!(
                    "{PNPM_LOCK} resolves `{package}` to {version}, where its override pins \
                     {pinned}"
                )
            }),
    );
    problems
}

/// Checks the release-age exclusions of [`PNPM_WORKSPACE`] against [`PNPM_LOCK`].
///
/// `workspace` and `lock` are their texts. Each package of [`RELEASE_AGE_EXCLUSIONS`] is
/// listed once, as `  - <package>` (`  - "@<scope>/<name>"` when scoped); it has its
/// reason, naming the advisory the release fixes; its override pins one version; and the
/// lock file resolves it to that version alone. Nothing is checked when the key is absent ([`supply_chain_gate`]
/// refuses it in any other form than alone on its line).
///
/// # Errors
///
/// Returns every problem: a line of the register not in its form, a package twice, an empty
/// register, a package without its reason, a reason not in its form or without its advisory,
/// a package without an override pinning one version, or a lock file resolving it to another
/// version or not at all.
pub fn release_age_exclusions_gate(workspace: &str, lock: &str) -> Result<(), Failure> {
    if !workspace
        .lines()
        .any(|line| line == format!("{RELEASE_AGE_EXCLUSIONS}:"))
    {
        return Ok(());
    }
    let mut problems = Vec::new();
    let mut excluded: Vec<(usize, &str)> = Vec::new();
    for (at, line) in lines_under(workspace, RELEASE_AGE_EXCLUSIONS) {
        // A comment at column 0 is the file's (a reason, or the next key's), not the list's.
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.strip_prefix(EXCLUDED_PACKAGE).and_then(excluded_name) {
            Some(package) if excluded.iter().any(|(_, known)| *known == package) => problems.push(
                format!("{PNPM_WORKSPACE}:{at}: `{package}` excluded a second time"),
            ),
            Some(package) => excluded.push((at, package)),
            None => problems.push(format!(
                "{PNPM_WORKSPACE}:{at}: `{line}`, not a line xtask accepts under \
                 `{RELEASE_AGE_EXCLUSIONS}` (one `{EXCLUDED_PACKAGE}<package>` per package, \
                 `{EXCLUDED_PACKAGE}\"@<scope>/<name>\"` when scoped, its version pinned by its \
                 override): a setting of pnpm is a change of xtask"
            )),
        }
    }
    if excluded.is_empty() {
        problems.push(format!(
            "{PNPM_WORKSPACE}: `{RELEASE_AGE_EXCLUSIONS}` excludes no package: remove the key, \
             absent while the register of exclusions is empty"
        ));
    }
    let lines: Vec<&str> = workspace.lines().collect();
    let overrides = lines_under(workspace, "overrides");
    for (at, package) in excluded {
        problems.extend(exclusion_reason_problems(&lines, package, at));
        problems.extend(exclusion_pin_problems(&overrides, lock, package, at));
    }
    verdict("the release-age exclusions", problems)
}

#[cfg(test)]
#[path = "supply_chain_tests.rs"]
mod tests;

/// The crates of the CPU reference: what the GPU workspace builds of the visual library, and
/// what its tests compare the GPU's images with.
pub const CPU_REFERENCE: [&str; 2] = ["visual-core", "visual-boxes"];

/// The command printing the tree of the [`CPU_REFERENCE`] in `workspace`: its shipped
/// dependencies with their versions and features, one a line.
#[must_use]
pub fn cpu_reference_command(workspace: CargoWorkspace) -> Cmd {
    let packages = package_args(&CPU_REFERENCE);
    Cmd::new(
        "cargo",
        &[
            &["tree"],
            workspace.manifest_args(),
            &["-e", "normal,features", "--locked", "--prefix", "none"],
            &packages,
        ]
        .concat(),
        Dir::Root,
    )
}

/// Checks that the GPU workspace builds the CPU reference as the root does.
///
/// The trees of [`cpu_reference_command`] are the same in both (`root`, `gpu`), but the
/// mark of a feature the root's command line names, which the GPU workspace takes from its
/// dependency.
///
/// The GPU workspace drops the root's ban of libm's features (`gpu_deny_config`), which
/// wgpu's tree turns on: this proves, in its place, that none reaches the reference, nor
/// any other version or feature, so that the GPU's images are compared with the shipped
/// reference's.
///
/// Both trees are the reference built alone, never as the GPU workspace's tests build it
/// beside wgpu, where Cargo unifies the features of every crate they share. They prove the
/// reference built alike only while it has nothing to unify: so the root's tree must hold
/// the reference's crates alone, each with no feature but its implicit default. A
/// dependency or a feature of the reference then needs the GPU workspace's unified build
/// compared first (its `cargo metadata` resolve).
///
/// # Errors
///
/// Returns the first line of the root's tree naming another crate or another feature, or
/// both trees when they differ.
pub fn cpu_reference_gate(root: &str, gpu: &str) -> Result<(), Failure> {
    let alone = |line: &str| {
        let line = line.trim_end_matches(" (command-line)");
        line.is_empty()
            || CPU_REFERENCE.iter().any(|name| {
                line.strip_prefix(name).is_some_and(|rest| {
                    rest == " feature \"default\""
                        || rest.strip_prefix(" v").is_some_and(|version| {
                            version.split_once(' ').is_some_and(|(_, path)| {
                                path.starts_with('(') && path.ends_with(')')
                            })
                        })
                })
            })
    };
    if let Some(line) = root.lines().find(|line| !alone(line)) {
        return Err(Failure::from(format!(
            "the CPU reference ({}) holds `{line}`: its trees are compared built alone in each \
             workspace, never as the GPU workspace's tests build it, so the reference may have \
             no dependency nor feature to unify; compare the GPU workspace's unified build \
             (cargo metadata) before adding one",
            CPU_REFERENCE.join(", ")
        )));
    }
    let read = |tree: &str| -> Vec<String> {
        tree.lines()
            .map(|line| line.trim_end_matches(" (command-line)").to_owned())
            .collect()
    };
    if read(root) == read(gpu) {
        return Ok(());
    }
    Err(Failure {
        summary: format!(
            "the GPU workspace builds the CPU reference ({}) otherwise than the root, so that \
             its tests would compare the GPU's images with another reference than the shipped \
             one",
            CPU_REFERENCE.join(", ")
        ),
        details: vec![
            "the root's tree:".to_owned(),
            root.to_owned(),
            "the GPU workspace's tree:".to_owned(),
            gpu.to_owned(),
        ],
        usage: false,
    })
}
