//! Commit messages: their types, scopes and CI markers, and the commit-msg gate.

use crate::{
    history::header_prefix,
    parts::{PLATFORM_PARTS, Part, full_parts},
    steps::Failure,
    workspace::{INTEGRATION_BRANCH, MAIN_BRANCH, PACKAGES, RUST_CRATES},
};

/// Commit types allowed by the Conventional Commits rule of the project.
pub const COMMIT_TYPES: [&str; 11] = [
    "feat", "fix", "docs", "test", "refactor", "perf", "build", "ci", "chore", "style", "revert",
];

/// The scopes a commit may name besides the crates and the packages ([`commit_scopes`]),
/// each with what it names.
pub const COMMIT_SCOPE_EXTRAS: [(&str, &str); 8] = [
    ("spec", "the specifications under spec/"),
    ("conformance", "the conformance corpus"),
    ("ci", "the CI workflow"),
    (
        "build",
        "the build files of the workspaces and the toolchains",
    ),
    ("release", "a version commit"),
    ("changelog", "CHANGELOG.md"),
    ("glossary", "GLOSSARY.md and vocabulary.txt"),
    ("deep-review", "the deep review skill"),
];

/// Every scope a commit may name, derived from the registries.
///
/// Each crate of [`RUST_CRATES`] by its name, each package of [`PACKAGES`] by the last
/// folder of its directory, or by the name of the crate that shares that directory
/// (`audio-wasm`, never `wasm`), then [`COMMIT_SCOPE_EXTRAS`]: one name per part, so that
/// a part is never named two ways.
#[must_use]
pub fn commit_scopes() -> Vec<&'static str> {
    let packages = PACKAGES.iter().map(|package| {
        RUST_CRATES
            .iter()
            .find(|krate| krate.dir == package.dir)
            .map_or_else(
                || package.dir.rsplit('/').next().unwrap_or(package.dir),
                |krate| krate.name,
            )
    });
    let mut scopes: Vec<&str> = RUST_CRATES.iter().map(|krate| krate.name).collect();
    for scope in packages.chain(COMMIT_SCOPE_EXTRAS.iter().map(|(scope, _)| *scope)) {
        if !scopes.contains(&scope) {
            scopes.push(scope);
        }
    }
    scopes
}

/// The last commit whose scope the history gate does not hold to [`commit_scopes`].
///
/// The scopes were free text up to the branch that brought the rule, and a part renamed
/// since (`audio-fpenv`, now `fpenv`) leaves its old name in the published history, which
/// is not rewritten. It is the commit of `main` the branch that renamed it started from,
/// which the integration branch holds, as every pin of the history gate is a commit of the
/// integration branch ([`history_pins`](crate::history::history_pins)).
pub const SCOPES_SINCE: &str = "8ff0722ec0273e176d23865891563e8bbe8a1c41";

/// Longest allowed commit header, in characters.
pub const COMMIT_HEADER_MAX: usize = 72;

/// Checks a commit message against Conventional Commits.
///
/// Expected header: `type(scope)!: summary`, scope and `!` optional, at most
/// [`COMMIT_HEADER_MAX`] characters, no trailing period, blank line before any body; a
/// scope is one of [`commit_scopes`].
/// `message` is the file git hands the commit-msg hook: its lines starting with `#` are
/// git's comments, removed before the commit is recorded, and are ignored. Every message
/// follows the convention, those git writes for merges and reverts included (`Merge …`,
/// `Revert "…"`): write `revert: …`. The marker [`CI_MARKER`] may only stand alone on a
/// line ([`ci_marker`]), and no skip marker GitHub documents may appear at all
/// ([`skip_marker`]).
///
/// # Errors
///
/// Returns a message explaining the expected format, that the message names
/// [`CI_MARKER`] other than alone on a line, or that it holds a skip marker GitHub
/// documents.
pub fn commit_msg_gate(message: &str) -> Result<(), Failure> {
    let text: Vec<&str> = message
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect();
    let text = text.join("\n");
    conventional(&text, true)?;
    ci_marker(&text)
        .or_else(|| skip_marker(&text))
        .map_or(Ok(()), |problem| Err(Failure::from(problem)))
}

/// The marker asking CI to run on a push: the workflow runs the check when the last
/// commit's message contains it (see [`WORKFLOW_CONDITIONS`](crate::workflow::WORKFLOW_CONDITIONS)), every part of it.
pub const CI_MARKER: &str = "[ci]";

/// How the marker asking CI to run only some parts begins: `[ci <part> <part>…]`, the parts
/// named as [`Part::name`] does, [`ci_parts_marker`] giving the one form accepted.
pub const CI_PARTS_MARKER: &str = "[ci ";

/// Commits published before the marker was confined to a line of its own, whose message
/// names it in a sentence: their history is not rewritten.
pub const CI_MARKER_EXEMPT: [&str; 1] = ["431b8a141a99759fb5c2a5adefd4fc551c43276c"];

/// Commits published before GitHub's skip markers were refused ([`skip_marker`]).
///
/// Each holds `[skip ci]` alone on a line, with which GitHub skipped the workflow runs of its
/// commit: their history is not rewritten.
pub const SKIP_MARKER_EXEMPT: [&str; 2] = [
    "d05cf12df5b2bf72f466cf1a98076688377bba25",
    "a176a87156db34f2e08faa3b116868286907dfcf",
];

/// The markers with which GitHub skips the workflow runs a commit would start, `[ci skip]`
/// apart, which [`ci_marker`] refuses as a CI marker.
///
/// As GitHub's page "Skipping workflow runs" lists them
/// (<https://docs.github.com/en/actions/how-tos/manage-workflow-runs/skip-workflow-runs>, read
/// on 2026-12-18).
const SKIP_MARKERS: [&str; 4] = ["[skip ci]", "[no ci]", "[skip actions]", "[actions skip]"];

/// The trailer with which GitHub skips the workflow runs of a commit, which that page writes
/// `skip-checks:true` or `skip-checks: true`: a line opening with this, in any case.
const SKIP_TRAILER: &str = "skip-checks:";

/// Why `message` holds one of GitHub's skip markers, if it does.
///
/// A marker its page "Skipping workflow runs" lists (`SKIP_MARKERS`) anywhere, or a line
/// opening with its trailer, `skip-checks:` (`SKIP_TRAILER`), each read in any case, since
/// the page does not say GitHub's matching is case-sensitive.
///
/// It lowercases the message, where the reader of [`CI_MARKER`] uppercases it: the two read
/// a few letters apart (a dotless `ı`), which only a deliberate evasion writes in a marker,
/// outside the scope of either.
///
/// In the last commit of a pull request, such a marker skips its run of the full check,
/// which the merge rests on; on a push, the run a `[ci]` asks for. No honest commit needs
/// one, so the message is refused, never read as asking nothing.
#[must_use]
pub fn skip_marker(message: &str) -> Option<String> {
    let lowered = message.to_lowercase();
    let marker = SKIP_MARKERS
        .into_iter()
        .map(|marker| (marker, "with which GitHub skips"))
        .find(|(marker, _)| lowered.contains(marker))
        .or_else(|| {
            lowered
                .lines()
                .any(|line| line.trim_start().starts_with(SKIP_TRAILER))
                .then_some((
                    "a skip-checks: trailer",
                    "which, set true, makes GitHub skip",
                ))
        })?;
    let (marker, effect) = marker;
    Some(format!(
        "invalid commit message: it holds {marker}, {effect} the workflow runs of its commit, \
         a pull request's full check included; reword it"
    ))
}

/// The parts the workflow's matrix can run: every part of the full check but the final
/// one, which runs only after all of them ([`workflow_text`](crate::workflow::workflow_text)).
#[must_use]
pub fn matrix_parts() -> Vec<Part> {
    full_parts()
        .into_iter()
        .filter(|part| *part != Part::Final)
        .collect()
}

/// The parts a run may name, by hand or with a marker.
///
/// They are the parts of [`matrix_parts`], then the platform parts ([`PLATFORM_PARTS`]), which
/// a full run checks too; a run naming some parts checks those alone, without the final part.
#[must_use]
pub fn nameable_parts() -> Vec<Part> {
    matrix_parts().into_iter().chain(PLATFORM_PARTS).collect()
}

/// The marker asking CI to run `parts`, the one form of it [`ci_marker`] accepts.
///
/// It is `[ci]` for every part of the matrix (a full run, which checks the platform parts too),
/// else `[ci <part> <part>…]`, the parts in the order of [`nameable_parts`], separated by one
/// space.
#[must_use]
pub fn ci_parts_marker(parts: &[Part]) -> String {
    let every = matrix_parts().iter().all(|part| parts.contains(part));
    let named: Vec<String> = nameable_parts()
        .into_iter()
        .filter(|part| parts.contains(part))
        .map(Part::name)
        .collect();
    if every || named.is_empty() {
        CI_MARKER.to_owned()
    } else {
        format!("{CI_PARTS_MARKER}{}]", named.join(" "))
    }
}

/// Reads parts named by `names`, separated by white space, in any order: each a part of
/// [`nameable_parts`] by its name, each once; given back in the order of
/// [`nameable_parts`].
///
/// # Errors
///
/// Returns why a name is none, or is repeated, or that no part is named.
pub fn named_parts(names: &str) -> Result<Vec<Part>, String> {
    let known = nameable_parts();
    let mut chosen: Vec<Part> = Vec::new();
    for name in names.split_whitespace() {
        let part = known
            .iter()
            .copied()
            .find(|part| part.name() == name)
            .ok_or_else(|| {
                format!("unknown part \"{name}\" (one of the parts the list gives, the final one apart, or {} (see: cargo xtask list --full --parts))", platform_names())
            })?;
        if chosen.contains(&part) {
            return Err(format!("part \"{name}\" named twice"));
        }
        chosen.push(part);
    }
    if chosen.is_empty() {
        return Err("no part named".to_owned());
    }
    Ok(known
        .into_iter()
        .filter(|part| chosen.contains(part))
        .collect())
}

/// The parts the marker of `line` asks for, if `line` is a marker in its one accepted form
/// ([`ci_parts_marker`]), read in any case as GitHub reads it: every part for `[ci]`.
pub(crate) fn marker_parts(line: &str) -> Option<Vec<Part>> {
    // Uppercased, as `ci_marker` reads a marker: `ı` and `i` both give `I`.
    let line = line.trim().to_uppercase();
    if line == CI_MARKER.to_uppercase() {
        return Some(matrix_parts());
    }
    let names = line
        .strip_prefix(&CI_PARTS_MARKER.to_uppercase())?
        .strip_suffix(']')?
        .to_lowercase();
    let parts = named_parts(&names).ok()?;
    (ci_parts_marker(&parts).to_uppercase() == line).then_some(parts)
}

/// Whether `line` names a marker, well formed or not: it holds `[ci]` or `[ci ` in any case,
/// which GitHub's `contains` finds ([`WORKFLOW_CONDITIONS`](crate::workflow::WORKFLOW_CONDITIONS)).
pub(crate) fn names_a_marker(line: &str) -> bool {
    let line = line.to_uppercase();
    [CI_MARKER, CI_PARTS_MARKER]
        .iter()
        .any(|marker| line.contains(&marker.to_uppercase()))
}

/// Why `message` names a CI marker other than alone on a line in its one form, if it does.
///
/// A marker is `[ci]` or `[ci <part>…]` ([`ci_parts_marker`]). GitHub only offers `contains` to read a commit message, so a marker in a sentence (a
/// commit describing the rule, say) would start CI unasked: it is refused anywhere but on
/// a line of its own, the one way to ask for CI. GitHub's `contains` ignores case (`[CI]`
/// starts CI too), so a marker is read in any case. A marker naming parts names known parts
/// of the matrix, each once, in their order ([`ci_parts_marker`]), and every marker line of
/// a message asks for the same parts.
#[must_use]
pub fn ci_marker(message: &str) -> Option<String> {
    let markers: Vec<&str> = message
        .lines()
        .filter(|line| names_a_marker(line))
        .collect();
    if markers.iter().any(|line| marker_parts(line).is_none()) {
        return Some(format!(
            "invalid commit message: {CI_MARKER} asks CI to run, and `[ci <part> <part>…]` some parts of it (in the order the list gives, the final part apart, then {} (see: cargo xtask list --full --parts)); write one alone on a line, or none at all",
            platform_names()
        ));
    }
    let mut asked = markers.iter().filter_map(|line| marker_parts(line));
    let first = asked.next();
    asked
        .any(|parts| Some(parts) != first)
        .then(|| "invalid commit message: its CI markers ask for different parts".to_owned())
}

/// The parts a run of the workflow checks.
///
/// Read from its event (`github.event_name`), the message of the last commit pushed (on a
/// push) and the parts given by hand (a manual run, white-space separated, empty for every
/// part): every part for a pull request and for a
/// manual run given none; on a push, those its marker asks for ([`ci_marker`]), none
/// without one.
///
/// # Errors
///
/// Returns why the parts given by hand or the marker cannot be read, or that the event is
/// not one the workflow runs on.
pub fn ci_parts(event: &str, message: &str, input: &str) -> Result<Vec<Part>, String> {
    match event {
        "pull_request" => Ok(matrix_parts()),
        "workflow_dispatch" if input.trim().is_empty() => Ok(matrix_parts()),
        "workflow_dispatch" => named_parts(input),
        "push" => {
            if let Some(problem) = ci_marker(message) {
                return Err(problem);
            }
            Ok(message.lines().find_map(marker_parts).unwrap_or_default())
        }
        other => Err(format!("the workflow does not run on \"{other}\"")),
    }
}

/// How a run of the workflow checks its parts: each part's steps in the default check or
/// in the full check ([`part_steps`](crate::parts::part_steps)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CiMode {
    /// The default check's (`cargo xtask check --part <part>`): the Rust mutants of the
    /// changes since the merge base with the integration branch only, for a pull request
    /// into it.
    Default,
    /// The full check's (`cargo xtask check --full --part <part>`): every mutant.
    Full,
}

impl CiMode {
    /// Its name, as the workflow's first job gives it and its conditions read it
    /// ([`WORKFLOW_CONDITIONS`](crate::workflow::WORKFLOW_CONDITIONS)).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Full => "full",
        }
    }
}

/// The mode a run of the workflow checks in.
///
/// Read from its event (`github.event_name`) and the base branch of its pull request
/// (`github.base_ref`, which GitHub leaves empty for every other event): the default mode
/// for a pull request into the integration branch ([`INTEGRATION_BRANCH`]), the full mode
/// for one into `main` ([`MAIN_BRANCH`]), the branches the checks measure against at the
/// remote, and for a push or a run by hand.
///
/// # Errors
///
/// Returns that a pull request's base branch is neither of those two (read exactly, case and
/// spaces included), that another event is given one, or that the event is not one the
/// workflow runs on.
pub fn ci_mode(event: &str, base: &str) -> Result<CiMode, String> {
    match event {
        "pull_request" if base == INTEGRATION_BRANCH => Ok(CiMode::Default),
        "pull_request" if base == MAIN_BRANCH => Ok(CiMode::Full),
        "pull_request" => Err(format!(
            "the workflow checks a pull request into {INTEGRATION_BRANCH} or {MAIN_BRANCH}, not \
             into \"{base}\""
        )),
        "push" | "workflow_dispatch" if base.is_empty() => Ok(CiMode::Full),
        "push" | "workflow_dispatch" => Err(format!(
            "the workflow's {event} has no base branch, but \"{base}\" was given"
        )),
        other => Err(format!("the workflow does not run on \"{other}\"")),
    }
}

/// The outputs of the workflow's first job, as GitHub reads them from `$GITHUB_OUTPUT`.
///
/// `parts`, the names of the parts of the matrix among `parts` as a JSON array (the matrix
/// of the check); `full`, whether they are every part of the matrix (only then does the
/// final part run); `windows`, whether the Windows job runs ([`Part::Windows`]): on a
/// run of every part, and on a run naming it, which has no final part, so is never a full
/// check; and `mode`, the name of the mode every part runs in ([`CiMode::name`]).
#[must_use]
pub fn ci_outputs(parts: &[Part], mode: CiMode) -> [String; 4] {
    let matrix: Vec<Part> = matrix_parts()
        .into_iter()
        .filter(|part| parts.contains(part))
        .collect();
    let names: Vec<String> = matrix
        .iter()
        .map(|part| format!("\"{}\"", part.name()))
        .collect();
    let full = matrix == matrix_parts();
    [
        format!("parts=[{}]", names.join(",")),
        format!("full={full}"),
        format!("windows={}", full || parts.contains(&Part::Windows)),
        format!("mode={}", mode.name()),
    ]
}

/// The names of the platform parts ([`PLATFORM_PARTS`]), as a run names them, for the
/// messages that list what a run may name.
fn platform_names() -> String {
    PLATFORM_PARTS
        .iter()
        .map(|part| part.name())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Checks a recorded commit message, as it is, against the convention of
/// [`commit_msg_gate`], its scope held to [`commit_scopes`] when `registered`.
pub(crate) fn conventional(message: &str, registered: bool) -> Result<(), Failure> {
    let mut lines = message.lines();
    let header = lines.next().unwrap_or("");
    let fail = |reason: &str| {
        Err(Failure {
            summary: format!("invalid commit message: {reason}"),
            details: vec![format!(
                "expected: <type>(<scope>)!: <summary>, type one of {}",
                COMMIT_TYPES.join(", ")
            )],
            usage: false,
        })
    };
    let Some((_, summary)) = header.split_once(": ") else {
        return fail("missing \"<type>: \" prefix");
    };
    let (prefix, _) = header_prefix(header);
    let (kind, scope) = match prefix.split_once('(') {
        Some((kind, rest)) => (kind, rest.strip_suffix(')')),
        None => (prefix, Some("x")),
    };
    if !COMMIT_TYPES.contains(&kind) {
        return fail(&format!("unknown type \"{kind}\""));
    }
    let scope_ok = scope.is_some_and(|name| {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    });
    if !scope_ok {
        return fail("the scope must be lowercase letters, digits or hyphens");
    }
    let scopes = commit_scopes();
    if let Some(name) =
        scope.filter(|name| registered && prefix.contains('(') && !scopes.contains(name))
    {
        return fail(&format!(
            "unknown scope \"{name}\": name a crate, a package or a scope of xtask's \
             COMMIT_SCOPE_EXTRAS ({})",
            scopes.join(", ")
        ));
    }
    if summary.trim().is_empty() || summary.ends_with('.') {
        return fail("the summary must be non-empty and must not end with a period");
    }
    if header.chars().count() > COMMIT_HEADER_MAX {
        return fail(&format!(
            "the header is longer than {COMMIT_HEADER_MAX} characters"
        ));
    }
    if lines.next().is_some_and(|line| !line.trim().is_empty()) {
        return fail("a blank line must separate the header from the body");
    }
    Ok(())
}

#[cfg(test)]
#[path = "commits_tests.rs"]
mod tests;
