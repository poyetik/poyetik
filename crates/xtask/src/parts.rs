//! The parts of the full check that CI runs as parallel jobs, and the gate that proves they cover it.

use alloc::collections::BTreeMap;
use alloc::collections::BTreeSet;
use core::num::NonZeroUsize;

use crate::{
    preflight::Windows,
    steps::{
        Action, Changed, Cmd, Failure, Invocation, Step, preflighted, roles, verdict,
        windows_tests, workspace_mutants_command,
    },
    workspace::{ApartWorkspace, Mode, PACKAGES, Package, UNVIABLE_REPORT},
};

/// How many shards the Rust mutation testing of the full check is split into in CI, each a
/// part of its own ([`Part::Mutation`]).
pub const MUTATION_SHARDS: usize = 12;

/// One shard of the Rust mutants: cargo-mutants' `--shard <index>/<MUTATION_SHARDS>`.
///
/// Only [`Shard::all`] makes one, so that its index is always below [`MUTATION_SHARDS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shard(usize);

impl Shard {
    /// Every shard, in order.
    pub fn all() -> impl Iterator<Item = Self> {
        (0..MUTATION_SHARDS).map(Self)
    }

    /// Its index, from 0, as cargo-mutants counts.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0
    }
}

/// How many shards the WGSL tools workspace's mutants are split into in CI, each a part of
/// its own ([`Part::WgslMutation`]): unsplit, they outran the five hours a CI job may last
/// (the measurement and the count's reasons: "CI's WGSL mutation parts" in
/// `crates/xtask/README.md`).
pub(crate) const WGSL_MUTATION_SHARDS: usize = 4;

/// One shard of the WGSL tools workspace's mutants: cargo-mutants' `--shard
/// <index>/<WGSL_MUTATION_SHARDS>`.
///
/// Only [`WgslShard::all`] makes one, so that its index is always below
/// `WGSL_MUTATION_SHARDS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WgslShard(usize);

impl WgslShard {
    /// Every shard, in order.
    pub fn all() -> impl Iterator<Item = Self> {
        (0..WGSL_MUTATION_SHARDS).map(Self)
    }

    /// Its index, from 0, as cargo-mutants counts.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0
    }
}

/// The cargo-mutants arguments that select the shard `index` of `count`, round-robin: as
/// [`unsharded`] reads them on a command, and [`apart_shard`] in a scope.
#[must_use]
pub(crate) fn shard_scope(index: usize, count: usize) -> Vec<String> {
    vec![
        "--shard".to_owned(),
        format!("{index}/{count}"),
        "--sharding=round-robin".to_owned(),
    ]
}

/// The shard's index and the count of shards a scope of a workspace apart's mutants selects,
/// when it is exactly [`shard_scope`]'s arguments; `None` for any other scope.
pub(crate) fn apart_shard(scope: &[String]) -> Option<(usize, usize)> {
    let [_, value, _] = scope else {
        return None;
    };
    let (index, count) = value.split_once('/')?;
    let (index, count): (usize, usize) = (index.parse().ok()?, count.parse().ok()?);
    (scope == shard_scope(index, count).as_slice()).then_some((index, count))
}

/// What a step needs prepared before it, done again in every part that needs it: the
/// preparation is repeated, never the proof.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setup {
    /// The JavaScript dependencies installed, and the TypeScript reports and build outputs
    /// emptied.
    JavaScript,
    /// The package of this directory built (`pnpm run build` in it), for the packages that
    /// use its build outputs: the engine's (`bindings/audio-wasm`), the visual library's and
    /// the page module's.
    Build(&'static str),
    /// The conformance cases exported as WAV files ([`CONFORMANCE_EXPORT`](crate::workspace::CONFORMANCE_EXPORT)) and the
    /// visual cases as images ([`VISUAL_EXPORT`](crate::workspace::VISUAL_EXPORT)), for the
    /// oracle.
    ConformanceExport,
}

/// A part of the full check: what one CI job runs, in parallel with the others.
///
/// It runs `cargo xtask check --full --part <name>`; in the default mode, the same slice of the
/// default check (`cargo xtask check --part <name>`, [`part_steps`]). Together the parts run every
/// step of the full check once, and every step of the default check once in the default mode
/// ([`parts_gate`], [`parts_gate_of`]); the preparation steps ([`Setup`]) are repeated in the parts
/// that need them, and every part starts with the tools and the state of the working tree and ends
/// checking it unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Formatting, lints, documentation, tests and portability builds.
    Rust,
    /// The Rust coverage of every crate.
    Coverage,
    /// One shard of the Rust mutants.
    Mutation(Shard),
    /// The mutants that are not split: the GPU workspace's, and the visual corpus's
    /// adequacy. A part of its own, so that no shard waits for them after its own mutants.
    VisualMutation,
    /// One shard of the WGSL tools workspace's mutants (`WGSL_MUTATION_SHARDS`): parts of
    /// their own, beside the root's shards, which they need nothing of.
    WgslMutation(WgslShard),
    /// Miri on the unsafe code.
    Miri,
    /// The WGSL tools fuzzed, each target a budget of inputs.
    Fuzz,
    /// Conformance, supply chain and the gates on the repository.
    Gates,
    /// The checks, mutation testing and gates of one TypeScript package; for a package
    /// whose mutation testing is split ([`Package::mutation_halves`]), its checks only.
    Package(Package),
    /// One half of a package's mutation testing ([`Package::mutation_halves`], by its
    /// index): Stryker on that half's sources, whose report the final part reads. Made only
    /// by [`full_parts`], so that its index is always one of the package's halves.
    PackageMutation(Package, usize),
    /// What needs every other part: the unviable mutants of every shard, reviewed and
    /// every review current, and the reports of the packages whose mutation testing is
    /// split, read whole. Run last, by a job that needs every other one.
    Final,
    /// The tests of the workspaces apart on Windows, whose Direct3D 12
    /// backend no other platform runs: a platform part, outside [`full_parts`], which only
    /// repeats steps of the Rust part ([`parts_gate`]).
    Windows,
}

impl Part {
    /// Its name on the command line and in the workflow's matrix: no `/`, which an artifact
    /// name cannot hold.
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Self::Rust => "rust".to_owned(),
            Self::Coverage => "coverage".to_owned(),
            Self::Mutation(shard) => format!("mutation-{}", shard.index()),
            Self::VisualMutation => "mutation-visual".to_owned(),
            Self::WgslMutation(shard) => format!("mutation-wgsl-{}", shard.index()),
            Self::Miri => "miri".to_owned(),
            Self::Fuzz => "fuzz".to_owned(),
            Self::Gates => "gates".to_owned(),
            Self::Package(package) => package.dir.replace('/', "-"),
            Self::PackageMutation(package, half) => {
                format!("{}-mutation-{half}", Self::Package(package).name())
            }
            Self::Final => "final".to_owned(),
            Self::Windows => "windows".to_owned(),
        }
    }

    /// What it needs prepared.
    #[must_use]
    pub fn needs(self) -> Vec<Setup> {
        match self {
            Self::Gates => vec![Setup::JavaScript],
            Self::Package(package) | Self::PackageMutation(package, _) => {
                [&[Setup::JavaScript], package.needs].concat()
            }
            Self::Rust
            | Self::Coverage
            | Self::Mutation(_)
            | Self::VisualMutation
            | Self::WgslMutation(_)
            | Self::Miri
            | Self::Fuzz
            | Self::Final
            | Self::Windows => Vec::new(),
        }
    }
}

/// Every part of the full check, in order, [`Part::Final`] last.
#[must_use]
pub fn full_parts() -> Vec<Part> {
    let mut parts = vec![Part::Rust, Part::Coverage];
    parts.extend(Shard::all().map(Part::Mutation));
    parts.push(Part::VisualMutation);
    parts.extend(WgslShard::all().map(Part::WgslMutation));
    parts.extend([Part::Miri, Part::Fuzz, Part::Gates]);
    for package in PACKAGES {
        parts.push(Part::Package(package));
        parts.extend(
            (0..package.mutation_halves.len()).map(|half| Part::PackageMutation(package, half)),
        );
    }
    parts.push(Part::Final);
    parts
}

/// The platform parts: each runs, on another platform than the matrix's, steps the parts of
/// [`full_parts`] already run ([`parts_gate`]).
pub const PLATFORM_PARTS: [Part; 1] = [Part::Windows];

/// Where the final part reads the unviable mutants of the shard `part` (named as by
/// [`Part::name`]).
///
/// The CI job of each part uploads what it found of [`UNVIABLE_UPLOAD`](crate::workspace::UNVIABLE_UPLOAD) as the artifact
/// `unviable-<part>`, which the final job downloads below [`SHARD_REPORTS`], one directory
/// per artifact, each report at its name in [`MUTANTS_OUT`](crate::workspace::MUTANTS_OUT): a shard's
/// [`UNVIABLE_REPORT`].
#[must_use]
pub fn shard_unviable_report(part: &str) -> String {
    artifact_report(part, UNVIABLE_REPORT)
}

/// Where the final part reads the unviable mutants of the workspace apart `workspace`, which
/// the part `part` found ([`ApartWorkspace::unviable_report`], uploaded as
/// [`shard_unviable_report`] says).
#[must_use]
pub fn apart_unviable_report(part: &str, workspace: ApartWorkspace) -> String {
    artifact_report(part, workspace.unviable_report())
}

/// The parts that run the mutants of the workspace apart `workspace`, in order: the GPU
/// workspace's whole, the WGSL tools' in shards.
#[must_use]
pub fn apart_mutation(workspace: ApartWorkspace) -> Vec<Part> {
    match workspace {
        ApartWorkspace::Gpu => vec![Part::VisualMutation],
        ApartWorkspace::Wgsl => WgslShard::all().map(Part::WgslMutation).collect(),
    }
}

/// Where the final part reads the report `report` (a path below [`MUTANTS_OUT`](crate::workspace::MUTANTS_OUT)) of
/// the part `part`.
fn artifact_report(part: &str, report: &str) -> String {
    let name = report.rsplit('/').next().unwrap_or(report);
    format!("{SHARD_REPORTS}/{UNVIABLE_ARTIFACT}{part}/{name}")
}

/// What the final part reads: the unviable mutants of every shard, in order, then each
/// workspace apart's, in [`ApartWorkspace::ALL`]'s order.
pub(crate) fn final_reports() -> Vec<String> {
    let mut reports: Vec<String> = Shard::all()
        .map(|shard| shard_unviable_report(&Part::Mutation(shard).name()))
        .collect();
    reports.extend(ApartWorkspace::ALL.into_iter().flat_map(|workspace| {
        apart_mutation(workspace)
            .into_iter()
            .map(move |part| apart_unviable_report(&part.name(), workspace))
    }));
    reports
}

/// Where the final part finds the reports of the shards, one directory per artifact.
pub const SHARD_REPORTS: &str = "mutants.out/shards";

/// The prefix of the name of the artifact of each half's mutation report.
pub const STRYKER_ARTIFACT: &str = "stryker-";

/// Where the final part reads the mutation report of the half `part` (named as by
/// [`Part::name`]).
///
/// The CI job of each half uploads its package's `mutation.json` as the artifact
/// `stryker-<part>`, which the final job downloads below [`SHARD_REPORTS`].
#[must_use]
pub fn half_report(part: &str) -> String {
    format!("{SHARD_REPORTS}/{STRYKER_ARTIFACT}{part}/mutation.json")
}

/// The reports of the halves of `package`, in order ([`half_report`]).
#[must_use]
pub fn half_reports(package: Package) -> Vec<String> {
    (0..package.mutation_halves.len())
        .map(|half| half_report(&Part::PackageMutation(package, half).name()))
        .collect()
}

/// The prefix of the name of the artifact of each shard's unviable mutants.
pub const UNVIABLE_ARTIFACT: &str = "unviable-";

/// Who runs a step of the full check when it is split into parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// Every part: the tools, and the working tree recorded then unchanged.
    Frame,
    /// Every part that needs this preparation.
    Setup(Setup),
    /// That part only.
    Proof(Part),
    /// Every shard ([`Part::Mutation`], [`Part::WgslMutation`]) and the unsplit mutants
    /// ([`Part::VisualMutation`]): the mutation report emptied.
    EveryShard,
    /// Split among the shards: each runs its own mutants.
    Sharded,
    /// Split among the shards of the WGSL tools workspace ([`Part::WgslMutation`]): each runs
    /// its own mutants of that workspace apart.
    ShardedApart,
    /// The final part, on what every shard found: the unviable-mutant gate.
    AcrossShards,
    /// Split among the halves of the package's mutation testing: its Stryker step, each half
    /// on its own sources.
    Halved(Package),
    /// The final part, on what every half of the package found: the gates on its reports.
    AcrossHalves(Package),
}

/// The steps of `part` in `mode`: of the full check, or of the default check as CI runs
/// it for a pull request into the integration branch, in the order of that check, with its
/// cargo-mutants jobs.
///
/// In the default mode, each mutation part runs its piece of the changes' mutants
/// ([`Changed`]), and the final part keeps no mutation proof record ([`Invocation::CiPart`]):
/// no part reads or writes one, which only the default check run by hand does.
///
/// Its preflight requires a Vulkan driver only when its steps run code on a GPU
/// ([`preflighted`]).
#[must_use]
pub fn part_steps(part: Part, mode: Mode) -> Vec<Step> {
    let (Mode::Changes { jobs } | Mode::Full { jobs }) = mode;
    let needs = part.needs();
    let steps = roles(mode)
        .into_iter()
        .filter_map(|(role, step)| match (role, part) {
            (Role::Frame, _)
            | (
                Role::EveryShard,
                Part::Mutation(_) | Part::VisualMutation | Part::WgslMutation(_),
            ) => Some(step),
            (Role::Setup(setup), _) => needs.contains(&setup).then_some(step),
            (Role::Proof(Part::Rust), Part::Windows) => {
                windows_tests().contains(&step).then_some(step)
            }
            (Role::Proof(owner), _) => (owner == part).then_some(step),
            (Role::Sharded, Part::Mutation(shard))
                if matches!(step.action, Action::RustMutants(_)) =>
            {
                Some(Step {
                    name: format!("{} (shard {}/{MUTATION_SHARDS})", step.name, shard.index()),
                    action: Action::RustMutants(workspace_mutants_command(jobs, Some(shard))),
                })
            }
            (Role::Sharded, _) => piece(&step, part),
            (Role::ShardedApart, Part::WgslMutation(shard)) => Some(Step {
                name: format!(
                    "{} (shard {}/{WGSL_MUTATION_SHARDS})",
                    step.name,
                    shard.index()
                ),
                action: Action::ApartMutants(
                    ApartWorkspace::Wgsl,
                    shard_scope(shard.index(), WGSL_MUTATION_SHARDS),
                ),
            }),
            (Role::AcrossShards, Part::Final) => Some(across_shards(step)),
            (Role::Halved(owner), Part::PackageMutation(package, half)) if owner == package => {
                halved(&step, package, half)
            }
            (Role::AcrossHalves(package), Part::Final) => {
                over_halves(&step.action, package).map(|action| Step {
                    name: format!("{} (every half)", step.name),
                    action,
                })
            }
            (
                Role::EveryShard
                | Role::ShardedApart
                | Role::AcrossShards
                | Role::Halved(_)
                | Role::AcrossHalves(_),
                _,
            ) => None,
        })
        .collect();
    let windows = if part == Part::Windows {
        Windows::Accepted
    } else {
        Windows::Refused
    };
    preflighted(steps, windows)
}

/// The piece `part` runs of `whole`, the default check's mutation of the changes
/// ([`Changed::Every`]): a shard of the root's mutants for a root shard's part, the GPU
/// workspace's mutants for [`Part::VisualMutation`], a shard of the WGSL tools' for a WGSL
/// shard's part, each named after `whole` with its [`piece_label`]; none for another part or
/// another step.
fn piece(whole: &Step, part: Part) -> Option<Step> {
    let Action::RustMutantsOfChanges { jobs, .. } = &whole.action else {
        return None;
    };
    let of = match part {
        Part::Mutation(shard) => Changed::RootShard(shard),
        Part::VisualMutation => Changed::Apart(ApartWorkspace::Gpu, Vec::new()),
        Part::WgslMutation(shard) => Changed::Apart(
            ApartWorkspace::Wgsl,
            shard_scope(shard.index(), WGSL_MUTATION_SHARDS),
        ),
        Part::Rust
        | Part::Coverage
        | Part::Miri
        | Part::Fuzz
        | Part::Gates
        | Part::Package(_)
        | Part::PackageMutation(..)
        | Part::Final
        | Part::Windows => return None,
    };
    Some(Step {
        name: format!("{}{}", whole.name, piece_label(&of)?),
        action: Action::RustMutantsOfChanges { jobs: *jobs, of },
    })
}

/// What the name of a piece of the changes' mutation ends with: its shard of the root's
/// (` (shard <k>/<n>)`), or its workspace apart's label then its shard, if any; `None` for
/// every mutant, which is no piece, and for a scope that is no shard ([`apart_shard`]).
pub(crate) fn piece_label(of: &Changed) -> Option<String> {
    match of {
        Changed::Every => None,
        Changed::RootShard(shard) => Some(format!(" (shard {}/{MUTATION_SHARDS})", shard.index())),
        Changed::Apart(workspace, scope) if scope.is_empty() => Some(workspace.label().to_owned()),
        Changed::Apart(workspace, scope) => apart_shard(scope)
            .map(|(index, count)| format!("{} (shard {index}/{count})", workspace.label())),
    }
}

/// The step of the final part for `step`, a step run across the shards: the unviable-mutant
/// gate over the report of every mutation part ([`final_reports`]), named after it with
/// ` (every shard)`; the mutation proof record not kept ([`Invocation::CiPart`]); any other
/// step as it is.
fn across_shards(step: Step) -> Step {
    if let Action::UnviableGate(extent) = step.action {
        return Step {
            name: format!("{} (every shard)", step.name),
            action: Action::ShardsUnviableGate(extent, final_reports()),
        };
    }
    Step {
        action: in_a_part(&step.action),
        ..step
    }
}

/// `action` as a CI part runs it: the mutation proof record not kept
/// ([`Invocation::CiPart`]); any other action as it is.
pub(crate) fn in_a_part(action: &Action) -> Action {
    if matches!(action, Action::MutationProofRecorded(_)) {
        Action::MutationProofRecorded(Invocation::CiPart)
    } else {
        action.clone()
    }
}

/// The gate `whole`, of the reports of `package`, run over the reports of its halves
/// ([`half_reports`]): its reports gate or its scope gate, none for any other action.
fn over_halves(whole: &Action, package: Package) -> Option<Action> {
    if matches!(whole, Action::TypeScriptReportsGate(_)) {
        return Some(Action::SplitReportsGate(package, half_reports(package)));
    }
    matches!(whole, Action::TypeScriptScopeGate(_))
        .then(|| Action::SplitScopeGate(package, half_reports(package)))
}

/// The step of the half `half` of `package`'s mutation testing, from `whole`, its Stryker
/// step in the full check: the same command, with `--mutate` and that half's sources
/// (Stryker's comma-separated list, which replaces the configuration's `mutate`), named
/// after it with ` (half <k>/<n>)`; none for a half the package does not have, or a step
/// that runs no command.
fn halved(whole: &Step, package: Package, half: usize) -> Option<Step> {
    let files = package.mutation_halves.get(half)?;
    let Action::Run(cmd) = &whole.action else {
        return None;
    };
    let mut args = cmd.args.clone();
    args.extend(["--mutate".to_owned(), files.join(",")]);
    Some(Step {
        name: format!(
            "{} (half {half}/{})",
            whole.name,
            package.mutation_halves.len()
        ),
        action: Action::Run(Cmd {
            args,
            ..cmd.clone()
        }),
    })
}

/// The half of a package's mutation testing that `cmd` runs: the command without its final
/// `--mutate <sources>`, the package whose directory it runs in, and the index of the half
/// whose sources those are, exactly; or `None` if `cmd` runs no half of a package of
/// [`PACKAGES`].
pub(crate) fn unhalved(cmd: &Cmd) -> Option<(Cmd, Package, usize)> {
    let [.., flag, sources] = cmd.args.as_slice() else {
        return None;
    };
    if flag != "--mutate" {
        return None;
    }
    let package = PACKAGES
        .into_iter()
        .find(|package| cmd.dir == crate::steps::Dir::Package(package.dir))?;
    let half = package
        .mutation_halves
        .iter()
        .position(|files| files.join(",") == *sources)?;
    let mut args = cmd.args.clone();
    args.truncate(args.len().saturating_sub(2));
    Some((
        Cmd {
            args,
            ..cmd.clone()
        },
        package,
        half,
    ))
}

/// The arguments that make a cargo-mutants command run one shard: `--shard <k>/<n>`, written
/// as cargo-mutants reads it (no sign, no leading zero), then round-robin sharding.
///
/// Returns the command without them, the shard's index and the count of shards, or `None` if `cmd`
/// holds no such arguments.
pub(crate) fn unsharded(cmd: &Cmd) -> Option<(Cmd, usize, usize)> {
    let at = cmd.args.iter().position(|arg| arg == "--shard")?;
    // `at` is an argument's index: the arguments from it are a slice.
    let [_, value, sharding, ..] = cmd.args.get(at..).unwrap_or_default() else {
        return None;
    };
    let (index, count) = value.split_once('/')?;
    let (index, count): (usize, usize) = (index.parse().ok()?, count.parse().ok()?);
    if *value != format!("{index}/{count}") || sharding != "--sharding=round-robin" {
        return None;
    }
    let mut args = cmd.args.clone();
    // The three arguments matched above, so `at + 3` is at most their count.
    let _removed: Vec<String> = args.drain(at..at.saturating_add(3)).collect();
    Some((
        Cmd {
            args,
            ..cmd.clone()
        },
        index,
        count,
    ))
}

/// What the steps of the parts stand for in the full check ([`parts_gate`]).
#[derive(Debug, Default)]
pub(crate) struct Origins {
    /// For each step of the full check, the parts that run it whole.
    whole: Vec<Vec<String>>,
    /// For each step of the full check run in shards: each shard (its index and the count of
    /// shards), and its part.
    shards: BTreeMap<usize, Vec<(usize, usize, String)>>,
    /// The parts that run a shard, in order.
    shard_parts: Vec<String>,
    /// The reports read by each unviable-mutant gate over the shards.
    across: Vec<Vec<String>>,
    /// For each step of the full check run in halves (a package's mutation testing): each
    /// half (its index and the count of halves), and its part.
    halves: BTreeMap<usize, Vec<(usize, usize, String)>>,
    /// For each package whose mutation testing runs in halves (by its directory): each half
    /// run, and its part.
    half_runs: BTreeMap<&'static str, Vec<(usize, String)>>,
    /// Each gate run over the halves of a package: the step of the full check it stands
    /// for, the package, and the reports it reads.
    split: Vec<(usize, Package, Vec<String>)>,
    /// For each mutation of the changes run in pieces ([`Changed`], the default mode's):
    /// each piece, and its part.
    pieces: BTreeMap<usize, Vec<(Changed, String)>>,
}

/// Whether `step`, a step of a part, is `whole`, a step of the full check: the same step as
/// a CI part runs it ([`in_a_part`]), but that a preflight requires what its part's own
/// steps need ([`preflighted`]).
pub(crate) fn stands_for(whole: &Step, step: &Step) -> bool {
    whole.name == step.name
        && (in_a_part(&whole.action) == step.action
            || matches!(
                (&whole.action, &step.action),
                (Action::Preflight(..), Action::Preflight(..))
            ))
}

/// Finds what `step`, a step of `part`, stands for in `full`, the steps of `check`: its index
/// there, recorded in `origins`, or a problem.
pub(crate) fn origin(
    check: &str,
    full: &[Step],
    part: &str,
    step: &Step,
    origins: &mut Origins,
    problems: &mut Vec<String>,
) -> Option<usize> {
    // Each step of the full check beside the parts running it whole (one list per step).
    if let Some((index, (_, parts))) = full
        .iter()
        .zip(&mut origins.whole)
        .enumerate()
        .find(|(_, (whole, _))| stands_for(whole, step))
    {
        parts.push(part.to_owned());
        return Some(index);
    }
    if let Action::RustMutants(cmd) = &step.action
        && let Some((whole, shard, count)) = unsharded(cmd)
        && let Some(index) = full.iter().position(|of| {
            of.action == Action::RustMutants(whole.clone())
                && step.name == format!("{} (shard {shard}/{count})", of.name)
        })
    {
        if origins.shard_parts.iter().any(|name| name == part) {
            problems.push(format!(
                "{part}: runs a second shard, whose report would replace the first"
            ));
        }
        origins.shard_parts.push(part.to_owned());
        origins
            .shards
            .entry(index)
            .or_default()
            .push((shard, count, part.to_owned()));
        return Some(index);
    }
    if let Action::ApartMutants(workspace, scope) = &step.action
        && let Some((shard, count)) = apart_shard(scope)
        && let Some(index) = full.iter().position(|of| {
            of.action == Action::ApartMutants(*workspace, Vec::new())
                && step.name == format!("{} (shard {shard}/{count})", of.name)
        })
    {
        let ran = origins.shards.entry(index).or_default();
        if ran.iter().any(|(_, _, name)| name == part) {
            problems.push(format!(
                "{part}: runs a second shard, whose report would replace the first"
            ));
        }
        ran.push((shard, count, part.to_owned()));
        return Some(index);
    }
    if let Action::Run(cmd) = &step.action
        && let Some((whole, package, half)) = unhalved(cmd)
        && let count = package.mutation_halves.len()
        && let Some(index) = full.iter().position(|of| {
            of.action == Action::Run(whole.clone())
                && step.name == format!("{} (half {half}/{count})", of.name)
        })
    {
        origins
            .halves
            .entry(index)
            .or_default()
            .push((half, count, part.to_owned()));
        origins
            .half_runs
            .entry(package.dir)
            .or_default()
            .push((half, part.to_owned()));
        return Some(index);
    }
    if let Action::SplitReportsGate(package, reports) | Action::SplitScopeGate(package, reports) =
        &step.action
        && let Some(index) = full.iter().position(|of| {
            step.name == format!("{} (every half)", of.name)
                && match (&of.action, &step.action) {
                    (Action::TypeScriptReportsGate(whole), Action::SplitReportsGate(..))
                    | (Action::TypeScriptScopeGate(whole), Action::SplitScopeGate(..)) => {
                        whole == package
                    }
                    _ => false,
                }
        })
    {
        origins.split.push((index, *package, reports.clone()));
        return Some(index);
    }
    if let Action::ShardsUnviableGate(extent, reports) = &step.action
        && let Some(index) = full.iter().position(|of| {
            of.action == Action::UnviableGate(*extent)
                && step.name == format!("{} (every shard)", of.name)
        })
    {
        origins.across.push(reports.clone());
        return Some(index);
    }
    if let Some(index) = piece_origin(full, part, step, origins, problems) {
        return Some(index);
    }
    problems.push(format!("{part}: `{}` is no step of the {check}", step.name));
    None
}

/// Finds the default check's mutation of the changes in `full` that `step`, a step of `part`,
/// runs a piece of ([`piece_label`]): its index there, the piece recorded in `origins`, a
/// second root shard of `part` a problem; `None` for any other step.
fn piece_origin(
    full: &[Step],
    part: &str,
    step: &Step,
    origins: &mut Origins,
    problems: &mut Vec<String>,
) -> Option<usize> {
    let Action::RustMutantsOfChanges { jobs, of } = &step.action else {
        return None;
    };
    let label = piece_label(of)?;
    let index = full.iter().position(|whole| {
        whole.action
            == Action::RustMutantsOfChanges {
                jobs: *jobs,
                of: Changed::Every,
            }
            && step.name == format!("{}{label}", whole.name)
    })?;
    if matches!(of, Changed::RootShard(_)) {
        if origins.shard_parts.iter().any(|name| name == part) {
            problems.push(format!(
                "{part}: runs a second shard, whose report would replace the first"
            ));
        }
        origins.shard_parts.push(part.to_owned());
    }
    origins
        .pieces
        .entry(index)
        .or_default()
        .push((of.clone(), part.to_owned()));
    Some(index)
}

/// Reads the steps of `part`, a part of `check` whose steps are `full`, into `origins`: what
/// each stands for ([`origin`]), each in the order of `check`, none reading the mutation
/// proof record; every other step a problem.
fn read_part(
    check: &str,
    full: &[Step],
    (part, steps): (&str, &[Step]),
    origins: &mut Origins,
    problems: &mut Vec<String>,
) {
    let mut last = None;
    for step in steps {
        if matches!(
            step.action,
            Action::RustMutantsOfChanges {
                of: Changed::Every,
                ..
            }
        ) {
            problems.push(format!(
                "{part}: `{}` reads the mutation proof record, which no CI part does",
                step.name
            ));
        }
        let Some(index) = origin(check, full, part, step, origins, problems) else {
            continue;
        };
        if last.is_some_and(|last| last >= index) {
            problems.push(format!(
                "{part}: `{}` runs out of the order of the {check}",
                step.name
            ));
        }
        last = Some(index);
    }
}

/// The problems of `name`, a mutation of the changes of the default check, run in `pieces`
/// (each piece with its part) and whole in the parts of `whole`: never whole and in pieces;
/// each shard of the root's mutants in exactly one part; each workspace apart's piece in
/// exactly one part, or each of its shards in exactly one part.
fn piece_problems(name: &str, whole: &[String], pieces: &[(Changed, String)]) -> Vec<String> {
    let mut problems = Vec::new();
    if !whole.is_empty() {
        problems.push(format!(
            "`{name}` runs both whole ({}) and in pieces",
            whole.join(", ")
        ));
    }
    let roots: Vec<(usize, usize, String)> = pieces
        .iter()
        .filter_map(|(of, part)| match of {
            Changed::RootShard(shard) => Some((shard.index(), MUTATION_SHARDS, part.clone())),
            Changed::Every | Changed::Apart(..) => None,
        })
        .collect();
    if roots.is_empty() {
        problems.push(format!("the root's shards of `{name}` run in no part"));
    } else {
        problems.extend(shard_problems(name, &[], &roots, ["shard", "shards"]));
    }
    for workspace in ApartWorkspace::ALL {
        let (unsharded, sharded): (Vec<_>, Vec<_>) = pieces
            .iter()
            .filter_map(|(of, part)| match of {
                Changed::Apart(at, scope) if *at == workspace => Some((scope, part.clone())),
                Changed::Every | Changed::RootShard(_) | Changed::Apart(..) => None,
            })
            .partition(|(scope, _)| scope.is_empty());
        let unsharded: Vec<String> = unsharded.into_iter().map(|(_, part)| part).collect();
        let sharded: Vec<(usize, usize, String)> = sharded
            .into_iter()
            .filter_map(|(scope, part)| {
                apart_shard(scope).map(|(index, count)| (index, count, part))
            })
            .collect();
        let named = format!("{name}{}", workspace.label());
        if !sharded.is_empty() {
            problems.extend(shard_problems(
                &named,
                &unsharded,
                &sharded,
                ["shard", "shards"],
            ));
        } else if unsharded.is_empty() {
            problems.push(format!(
                "the {}'s piece of `{name}` runs in no part",
                workspace.name()
            ));
        } else if unsharded.len() > 1 {
            problems.push(format!(
                "the {}'s piece of `{name}` runs in {} parts: {}",
                workspace.name(),
                unsharded.len(),
                unsharded.join(", ")
            ));
        }
    }
    problems
}

/// The problems of a step of the full check run in pieces, each a `noun` (`nouns` for
/// several): a cargo-mutants shard, or a half of a package's mutation testing.
///
/// `sharded` holds each piece's index, the count of pieces, and its part: the step never
/// runs whole, and every piece of the same count runs once.
pub(crate) fn shard_problems(
    name: &str,
    whole: &[String],
    sharded: &[(usize, usize, String)],
    [noun, nouns]: [&str; 2],
) -> Vec<String> {
    let mut problems = Vec::new();
    if !whole.is_empty() {
        problems.push(format!(
            "`{name}` runs both whole ({}) and in {nouns}",
            whole.join(", ")
        ));
    }
    let counts: BTreeSet<usize> = sharded.iter().map(|(_, count, _)| *count).collect();
    let [count] = counts.into_iter().collect::<Vec<_>>()[..] else {
        problems.push(format!(
            "`{name}` is split into {nouns} of different counts"
        ));
        return problems;
    };
    for (shard, _, part) in sharded.iter().filter(|(shard, _, _)| *shard >= count) {
        problems.push(format!(
            "{part}: {noun} {shard}/{count} of `{name}` is no {noun}"
        ));
    }
    for index in 0..count {
        let parts: Vec<&str> = sharded
            .iter()
            .filter(|(shard, _, _)| *shard == index)
            .map(|(_, _, part)| part.as_str())
            .collect();
        match parts.len() {
            0 => problems.push(format!(
                "{noun} {index}/{count} of `{name}` runs in no part"
            )),
            1 => {}
            _ => problems.push(format!(
                "{noun} {index}/{count} of `{name}` runs in {} parts: {}",
                parts.len(),
                parts.join(", ")
            )),
        }
    }
    problems
}

/// The problems of the steps of `part`, a platform part, that stand for no step of the
/// matrix's `parts`: a platform part only repeats them.
fn unrepeated(parts: &[(String, Vec<Step>)], part: &str, steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .filter(|step| {
            !parts
                .iter()
                .flat_map(|(_, matrix)| matrix)
                .any(|repeated| stands_for(repeated, step))
        })
        .map(|step| {
            format!(
                "{part}: `{}` runs in no part of the matrix, which a platform part only repeats",
                step.name
            )
        })
        .collect()
}

/// The reports of unviable mutants the gate over the shards must read: the shards' in order,
/// then each workspace apart's, from each part that runs its mutants.
fn unviable_reports(full: &[Step], origins: &Origins) -> Vec<String> {
    let mut reports: Vec<String> = origins
        .shard_parts
        .iter()
        .map(|part| shard_unviable_report(part))
        .collect();
    reports.extend(
        full.iter()
            .zip(&origins.whole)
            .enumerate()
            .filter_map(|(index, (step, runners))| {
                if let Action::ApartMutants(workspace, _) = &step.action {
                    let mut sharded = origins.shards.get(&index).cloned().unwrap_or_default();
                    sharded.sort();
                    let parts: Vec<String> = runners
                        .iter()
                        .cloned()
                        .chain(sharded.into_iter().map(|(_, _, part)| part))
                        .collect();
                    Some((*workspace, parts))
                } else {
                    None
                }
            })
            .flat_map(|(workspace, parts)| {
                parts
                    .into_iter()
                    .map(move |part| apart_unviable_report(&part, workspace))
            }),
    );
    // The default mode's pieces of the workspaces apart, each workspace in order, its
    // unsharded piece first, then its shards in order.
    for pieces in origins.pieces.values() {
        for workspace in ApartWorkspace::ALL {
            let mut found: Vec<(Option<(usize, usize)>, &String)> = pieces
                .iter()
                .filter_map(|(of, part)| match of {
                    Changed::Apart(at, scope) if *at == workspace => {
                        Some((apart_shard(scope), part))
                    }
                    Changed::Every | Changed::RootShard(_) | Changed::Apart(..) => None,
                })
                .collect();
            found.sort();
            reports.extend(
                found
                    .into_iter()
                    .map(|(_, part)| apart_unviable_report(part, workspace)),
            );
        }
    }
    reports
}

/// Checks that `parts` (each named, with its steps) run every step of `full`, the full check,
/// once.
///
/// Each step of a part stands for one step of `full`, and the steps of a part keep the order
/// of `full`. A step of a part is a step of `full`; or one shard of a cargo-mutants step of
/// `full` (its command with `--shard <k>/<n> --sharding=round-robin` added, named after it
/// with ` (shard <k>/<n>)`); or the unviable-mutant gate over the shards
/// ([`Action::ShardsUnviableGate`], named after the complete [`Action::UnviableGate`] of
/// `full` with ` (every shard)`), which stands for that gate; or one half of a package's
/// Stryker step of `full` (its command with `--mutate` and that half's sources added, named
/// after it with ` (half <k>/<n>)`); or a gate on the reports of such a package
/// over its halves ([`Action::SplitReportsGate`], [`Action::SplitScopeGate`], named after
/// the package's [`Action::TypeScriptReportsGate`] or [`Action::TypeScriptScopeGate`] of
/// `full` with ` (every half)`), which stands for that gate. Every step of `full` runs in
/// exactly one part, except: the `preparation` steps, which run in one part at least; a step
/// run in shards, which runs whole in no part, every shard `k` from 0 to `n - 1` in exactly
/// one part, a part running one shard at most; and the unviable-mutant gate, run over the
/// shards in exactly one part, reading the report of every part that runs a shard
/// ([`shard_unviable_report`]), in order, then each workspace apart's, in the order of
/// [`ApartWorkspace::ALL`], from the part that runs its mutants ([`apart_unviable_report`]); a
/// step run in halves, as one run in shards; and a gate
/// over the halves, reading the report of every part that runs a half of its package
/// ([`half_report`]), in the order of the halves. Each step of a part of `platform` (a platform
/// part, [`PLATFORM_PARTS`]) stands for a step of one of `parts`, which it repeats on its
/// platform. Part names are unique, across `parts` and `platform`.
///
/// It does not prove when a part runs: that the final part runs after every other one, the
/// gates over the halves after the halves among them, is the workflow's (its final job needs
/// every other); a gate run before its reports exist fails, reading none.
///
/// So no step of the full check is lost or proven twice, and no part runs a step the full check
/// does not (cargo-mutants itself splits the mutants exactly among the shards; Stryker makes the
/// mutants of a file from that file alone, and the scope gate holds the halves to a partition of
/// every file it mutates, a test-named one too), and a platform part, which the matrix of `parts`
/// does not run, is never the one part that runs a step.
///
/// # Errors
///
/// Returns every step run in no part or in several, every shard or half missing or repeated,
/// every gate over halves reading other reports, every
/// step of a part that stands for none of `full` or runs out of its order, every step of a
/// platform part that stands for no step of `parts`, and every repeated part name.
pub fn parts_gate(
    full: &[Step],
    parts: &[(String, Vec<Step>)],
    platform: &[(String, Vec<Step>)],
    preparation: &[String],
) -> Result<(), Failure> {
    parts_gate_of("full check", full, parts, platform, preparation)
}

/// [`parts_gate`] for the parts of `check`, named so in its messages, whose steps are `full`.
///
/// `check` is the full check, or the default check, whose mutation of the changes runs in
/// pieces (`piece`, `piece_problems`), and which no part runs whole, since only by hand
/// does it read the mutation proof record ([`Changed::Every`]).
///
/// # Errors
///
/// Returns every problem [`parts_gate`] names, and each part that runs the whole mutation of
/// the changes.
pub fn parts_gate_of(
    check: &str,
    full: &[Step],
    parts: &[(String, Vec<Step>)],
    platform: &[(String, Vec<Step>)],
    preparation: &[String],
) -> Result<(), Failure> {
    let mut problems = Vec::new();
    let mut origins = Origins {
        whole: vec![Vec::new(); full.len()],
        ..Origins::default()
    };
    let mut names = BTreeSet::new();
    for (part, steps) in parts {
        if !names.insert(part) {
            problems.push(format!("two parts are named {part}"));
        }
        read_part(check, full, (part, steps), &mut origins, &mut problems);
    }
    for (part, steps) in platform {
        if !names.insert(part) {
            problems.push(format!("two parts are named {part}"));
        }
        problems.extend(unrepeated(parts, part, steps));
    }
    let reports = unviable_reports(full, &origins);
    for (index, (step, whole)) in full.iter().zip(&origins.whole).enumerate() {
        let name = &step.name;
        if let Some(sharded) = origins.shards.get(&index) {
            problems.extend(shard_problems(name, whole, sharded, ["shard", "shards"]));
            continue;
        }
        if let Some(halved) = origins.halves.get(&index) {
            problems.extend(shard_problems(name, whole, halved, ["half", "halves"]));
            continue;
        }
        if let Some(pieces) = origins.pieces.get(&index) {
            problems.extend(piece_problems(name, whole, pieces));
            continue;
        }
        let across = if matches!(step.action, Action::UnviableGate(_)) {
            origins.across.len()
        } else {
            0
        };
        let split = origins
            .split
            .iter()
            .filter(|(of, _, _)| *of == index)
            .count();
        let runs = whole.len().saturating_add(across).saturating_add(split);
        if runs == 0 {
            problems.push(format!("`{name}` runs in no part"));
        } else if runs > 1 && !preparation.contains(name) {
            problems.push(format!("`{name}` runs in {runs} parts"));
        }
    }
    problems.extend(
        origins
            .across
            .iter()
            .filter(|read| **read != reports)
            .map(|read| {
                format!(
                    "the unviable-mutant gate over the shards reads {}, not the reports of the \
                     parts that find unviable mutants: {}",
                    read.join(" "),
                    reports.join(" ")
                )
            }),
    );
    for (_, package, read) in &origins.split {
        let mut ran = origins
            .half_runs
            .get(package.dir)
            .cloned()
            .unwrap_or_default();
        ran.sort();
        let expected: Vec<String> = ran.iter().map(|(_, part)| half_report(part)).collect();
        if *read != expected {
            problems.push(format!(
                "a gate of {} over its halves reads {}, not the reports of the parts that run \
                 them: {}",
                package.dir,
                read.join(" "),
                expected.join(" ")
            ));
        }
    }
    verdict(
        &format!("the parts of the {check} do not run each of its steps once"),
        problems,
    )
}

/// The names of the steps of either check that more than one part may run.
///
/// Those that prepare ([`Setup`], and the mutation report emptied by every shard) or frame
/// the others, never a proof, the full check's first.
#[must_use]
pub fn preparation_steps() -> Vec<String> {
    let jobs = NonZeroUsize::MIN;
    let mut names: Vec<String> = Vec::new();
    for (role, step) in roles(Mode::Full { jobs })
        .into_iter()
        .chain(roles(Mode::Changes { jobs }))
    {
        if matches!(role, Role::Frame | Role::Setup(_) | Role::EveryShard)
            && !names.contains(&step.name)
        {
            names.push(step.name);
        }
    }
    names
}

#[cfg(test)]
#[path = "parts_tests.rs"]
mod tests;
