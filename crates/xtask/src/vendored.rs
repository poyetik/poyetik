//! The vendored crates: third-party crates copied into the repository to carry a fix their
//! published release lacks, each until the release that carries it ([`VENDORED_CRATES`]).
//!
//! A vendored crate is third-party code, not ours. The gates of our code never read it: every
//! gate lists its files through [`list_tracked`](crate::actions::list_tracked), which leaves
//! out each vendored directory ([`excluded_pathspecs`]), and the gates that read cargo's
//! records rather than git's skip it by name. It is held instead by its own checks: the
//! published crate byte for byte but its listed, pinned patch, checked against the advisories
//! at its version, its build script reviewed as the dependency's.
//!
//! # Where the copy is read, and where it is not
//!
//! The gates and the root's mutation diff leave a copy out; every other reader of what
//! changed keeps it, so that a change to a copy reaches the workspace that builds it, its
//! tests and its mutants: the GPU renderer's copy as a file of its crate, the WGSL tools'
//! through
//! [`Widening::Vendored`](crate::changes::Widening::Vendored). Every git call of xtask, with
//! what it does with a copy:
//!
//! - `ls-files --cached` and `--deleted` ([`Runner::tracked`],
//!   through `list_tracked`): every gate's list of files. Left out.
//! - `grep` at the merge base (the names the changelog cites, in `release`): a gate. Left out:
//!   a name found only in the copy is no name of ours.
//! - `diff -- *.rs` (`diff_since`, the lines the root's cargo-mutants mutates): left out,
//!   every copy's directory excluded by name, wherever it lies; each copy lies in a workspace
//!   apart, whose mutants run apart (a test checks both).
//! - `grep -rnF` on the GPU workspace's files (a mutant's marker left behind, in
//!   `preflight`): kept, so that a marker left in the GPU renderer's copy is still found.
//! - `diff --name-only`, `ls-files --others` (the changes, in `changes`): kept.
//! - `ls-files -v`, `status`, `diff HEAD` (a proof record's inputs, a clean tree, in
//!   `coverage` and `proof_record`): kept.
//! - `log`, `cat-file`, `show`, `ls-tree` (the history gates and one named path, in
//!   `history`, `commit_citations` and `cli`): kept.
//!
//! # The tools beyond the gates
//!
//! Checked on the real tree: `cargo fmt --all` walks the path dependencies of the members but
//! not a `[patch]`, so it never reads the copy; clippy lints only members; cargo-mutants mutates
//! only members; `cargo llvm-cov` reports only the workspace's crates; the copy builds with no
//! warning. The patch's own unit tests run from the GPU workspace (`cargo test -p <name>`), on
//! its lock; the WGSL tools' copy, which the gate proves the same published crate and the same
//! pinned files, is not tested again.

use alloc::collections::BTreeSet;
use std::io;

use crate::{
    actions::read_file,
    preflight::{GPU_LOCK, WGSL_LOCK},
    release::CARGO_TOML,
    runner::{CommandFailure, Failed, Ran, Runner},
    steps::{Cmd, Dir, Failure, verdict},
};

/// One vendored copy, the entry of a vendored crate that one workspace patches in: where it
/// lies, what it was published as, and what of it differs. One release may have several
/// copies, each held to the release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Vendored {
    /// Its directory, relative to the root, without a trailing `/`.
    pub(crate) dir: &'static str,
    /// The lock file of the workspace whose manifest patches it in, which must hold it as one
    /// path package.
    pub(crate) lock: &'static str,
    /// The published crate's name.
    pub(crate) name: &'static str,
    /// The published crate's version.
    pub(crate) version: &'static str,
    /// The SHA-256 of the published `.crate`, crates.io's checksum, in lowercase hex.
    pub(crate) checksum: &'static str,
    /// The files the copy changes or adds, relative to its directory, each with the SHA-256 of
    /// its patched bytes in lowercase hex.
    pub(crate) pinned: &'static [(&'static str, &'static str)],
    /// The files of the published crate the copy leaves out, relative to its directory.
    pub(crate) removed: &'static [&'static str],
    /// Why it is vendored, in a few words.
    pub(crate) reason: &'static str,
    /// The roadmap card and step that drop the copy: its card's number, then its step's.
    pub(crate) removal: (u32, u32),
}

/// The files the copies of wgpu-hal 30.0.2 change or add, with the SHA-256 of each patched
/// file: one list for every copy, so that the copies are the same bytes.
const WGPU_HAL_PINNED: [(&str, &str); 4] = [
    (
        "Cargo.toml",
        "17a0c08b084eb97ad87cf833d53c3447b0c3525a702881c5f557b147f0ad9b85",
    ),
    (
        "src/metal/device.rs",
        "20487f0f5bbce5f46af8621857721cc5809e85bff5beca6034b1442445c7b680",
    ),
    (
        "src/metal/fence_tests.rs",
        "1cb2a2e358ce5acca80f5799deaea70a49bb391f35f738e4c4da571b6d41f557",
    ),
    (
        "src/metal/mod.rs",
        "c5544915528f99d976d2dca6f1c13591baae00af5ec43151fb65d9a43bf05d86",
    ),
];

/// What every copy of wgpu-hal 30.0.2 holds, each copy of [`VENDORED_CRATES`] adding where
/// it lies and the lock of the workspace that patches it in: written as one constant rather
/// than built by a function, which would run only at compile time, where no test measures it.
/// Its own `dir` and `lock` are empty and read nowhere, every copy giving its own.
const WGPU_HAL: Vendored = Vendored {
    dir: "",
    lock: "",
    name: "wgpu-hal",
    version: "30.0.2",
    checksum: "a57452fe453658e141aafdb09de1028afa498805fab518238ddf372a518813ff",
    pinned: &WGPU_HAL_PINNED,
    removed: &["Cargo.lock"],
    reason: "the Metal command buffer status fix (gfx-rs/wgpu #10875)",
    removal: (35, 20),
};

/// The vendored crates of the repository.
///
/// wgpu-hal 30.0.2 reads a Metal command buffer that ended in error as completed
/// (gfx-rs/wgpu issue #9545), so work the GPU cut short reads back as a success. The copy
/// carries the fix of gfx-rs/wgpu PR #10875 until a wgpu release carries it, with its unit
/// tests over every command buffer status; its normalized `Cargo.toml` drops its
/// `[dev-dependencies]` so that they build as a dependency of the GPU workspace. The WGSL
/// tools carry a copy of their own, the same bytes (each copy the published crate and the
/// same pinned files, [`WGPU_HAL_PINNED`]), so that their harness compiles and reads back
/// as the GPU renderer does while their workspace depends on no other part; their fuzzing
/// workspace patches in the same copy.
pub(crate) const VENDORED_CRATES: [Vendored; 2] = [
    Vendored {
        dir: "crates/visual-gpu/vendor/wgpu-hal",
        lock: GPU_LOCK,
        ..WGPU_HAL
    },
    Vendored {
        dir: "tooling/wgsl/vendor/wgpu-hal",
        lock: WGSL_LOCK,
        ..WGPU_HAL
    },
];

/// The git pathspecs that leave out every vendored directory of `vendored`, literal so that
/// git reads no character of a path as a pattern.
#[must_use]
pub(crate) fn excluded_pathspecs(vendored: &[Vendored]) -> Vec<String> {
    vendored
        .iter()
        .map(|krate| format!(":(exclude,literal){}/", krate.dir))
        .collect()
}

/// Where the gate writes, for each release of a vendored crate, a package that depends on
/// the published crate and the crate unpacked.
pub(crate) const VENDORED_SCRATCH: &str = "target/xtask/vendored";

/// The variables that change what `tar` or its `gzip` extract, set empty for it: GNU tar's
/// options, libarchive's reader options (bsdtar), and GNU gzip's options.
pub(crate) const TAR_VARIABLES: [&str; 3] = ["TAR_OPTIONS", "TAR_READER_OPTIONS", "GZIP"];

/// The manifest of the package that depends on the published `krate` alone, a workspace of its
/// own, so that cargo fetches the published crate and cargo-deny reads its advisories.
pub(crate) fn scratch_manifest(krate: &Vendored) -> String {
    format!(
        "[package]\nname = \"vendored-check\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n\
         [dependencies]\n{} = {{ version = \"={}\", default-features = false }}\n\n[workspace]\n",
        krate.name, krate.version
    )
}

/// The cargo-deny configuration of that package: the advisories alone, as the workspaces'.
pub(crate) const SCRATCH_DENY: &str = "[advisories]\nyanked = \"deny\"\n";

/// Checks that every one of `vendored` is the published crate but its pinned patch, at its
/// locked version, with no known advisory.
///
/// - The root manifest patches nothing: a vendored crate is patched where it is used, which
///   [`apart_manifest_gate`](crate::preflight::apart_manifest_gate) holds to exactly the list.
/// - The lock of the workspace that patches each in ([`Vendored::lock`]) holds it as one path
///   package (no `source`) at its version, so that cargo has not dropped the patch (an unused
///   patch is only a warning). The WGSL fuzzing workspace, which patches in the WGSL tools'
///   copy and has no entry of its own, is held by
///   [`fuzz_versions_gate`](crate::preflight::fuzz_versions_gate), which holds every package
///   its lock reaches from `wgsl-test`, `wgpu-hal` among them, to the WGSL tools' lock, from
///   the same source.
/// - The copies of one release pin one checksum, and the release is fetched and checked once
///   for all of them.
/// - Its published `.crate`, which cargo fetches for a package of its own (again when cargo's
///   cache lost it, its unpacked sources kept: checked), has the pinned SHA-256; unpacked by
///   `tar` (its variables emptied), every file of the copy on disk (what cargo builds, a file
///   git does not track included) is the crate's byte for byte, but the pinned files with
///   their digests; every file of the crate is in the copy but those removed; both trees hold
///   nothing but regular files and directories.
/// - cargo-deny finds no advisory of the published crate at its version
///   ([`advisory_problems`]).
///
/// # Errors
///
/// Returns every way a vendored crate departs from that, or why a file, cargo or tar fails.
pub(crate) fn vendored_gate(runner: &mut dyn Runner, vendored: &[Vendored]) -> Result<(), Failure> {
    let root = read_file(runner, CARGO_TOML)?;
    let mut problems: Vec<String> = root
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("[patch"))
        .map(|line| {
            format!(
                "{CARGO_TOML}: `{line}`: the root patches no crate (a vendored crate is patched \
                 in where it is used)"
            )
        })
        .collect();
    for krate in vendored {
        let lock = read_file(runner, krate.lock)?;
        problems.extend(lock_problems(&lock, krate));
    }
    // The published crate once for every copy of it, the copies of one release each held
    // to it.
    for (index, krate) in vendored.iter().enumerate() {
        let release =
            |other: &&Vendored| (other.name, other.version) == (krate.name, krate.version);
        if !vendored.iter().take(index).any(|other| release(&other)) {
            let copies: Vec<&Vendored> = vendored.iter().filter(release).collect();
            // One release has one archive: copies pinning several checksums are refused,
            // each pin named, since the gate cannot tell which is the published one.
            if copies.iter().any(|copy| copy.checksum != krate.checksum) {
                let pins: Vec<String> = copies
                    .iter()
                    .map(|copy| format!("{}: {}", copy.dir, copy.checksum))
                    .collect();
                problems.push(format!(
                    "VENDORED_CRATES pins more than one checksum for {}@{} ({}): one release has \
                     one archive; pin every copy to the published .crate's SHA-256",
                    krate.name,
                    krate.version,
                    pins.join("; ")
                ));
            }
            problems.extend(copy_problems(runner, krate, &copies)?);
        }
    }
    verdict(
        "every vendored crate is its published crate but its pinned patch, with no advisory",
        problems,
    )
}

/// Why `lock`, the text of `krate`'s lock file, does not hold it as one path package at its
/// version.
pub(crate) fn lock_problems(lock: &str, krate: &Vendored) -> Vec<String> {
    let named = format!("name = \"{}\"", krate.name);
    let packages: Vec<&str> = lock
        .split("[[package]]\n")
        .skip(1)
        .filter(|package| package.lines().any(|line| line == named))
        .collect();
    let [package] = packages.as_slice() else {
        return vec![format!(
            "{} holds {} packages named {}, not one: the vendored copy alone",
            krate.lock,
            packages.len(),
            krate.name
        )];
    };
    let mut problems = Vec::new();
    if !package
        .lines()
        .any(|line| line == format!("version = \"{}\"", krate.version))
    {
        problems.push(format!(
            "{}: {} is not at the vendored version {}",
            krate.lock, krate.name, krate.version
        ));
    }
    if package.lines().any(|line| line.starts_with("source = ")) {
        problems.push(format!(
            "{}: {} comes from a registry, not the vendored copy: cargo dropped the patch",
            krate.lock, krate.name
        ));
    }
    problems
}

/// Where cargo keeps the published `.crate` of `krate`, from the resolved `metadata` of a
/// package that depends on it: beside the sources cargo unpacked, under the cargo home cargo
/// uses (`<home>/registry/src/<index>/<name>-<version>/Cargo.toml`, the crate in
/// `<home>/registry/cache/<index>/<name>-<version>.crate`).
///
/// # Errors
///
/// Returns why the metadata names no such registry package.
pub(crate) fn published_crate(metadata: &str, krate: &Vendored) -> Result<String, Failure> {
    let json: serde_json::Value = serde_json::from_str(metadata)
        .map_err(|error| Failure::from(format!("invalid cargo metadata: {error}")))?;
    let unpacked = format!("/{}-{}/Cargo.toml", krate.name, krate.version);
    json.get("packages")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|package| {
            package.get("source").and_then(serde_json::Value::as_str)
                == Some("registry+https://github.com/rust-lang/crates.io-index")
        })
        .filter_map(|package| {
            package
                .get("manifest_path")
                .and_then(serde_json::Value::as_str)
        })
        .find_map(|manifest| {
            let (home, rest) = manifest.rsplit_once("/registry/src/")?;
            let index = rest.strip_suffix(&unpacked)?;
            Some(format!(
                "{home}/registry/cache/{index}/{}-{}.crate",
                krate.name, krate.version
            ))
        })
        .ok_or_else(|| {
            Failure::from(format!(
                "cargo's metadata names no {}@{} of crates.io unpacked in a cargo home",
                krate.name, krate.version
            ))
        })
}

/// The command unpacking `archive` into `dir`, with [`TAR_VARIABLES`] empty.
pub(crate) fn unpack_command(archive: &str, dir: &str) -> Cmd {
    let mut cmd = Cmd::new("tar", &["-xzf", archive, "-C", dir], Dir::Root);
    cmd.env = TAR_VARIABLES
        .iter()
        .map(|&name| (name, String::new()))
        .collect();
    cmd
}

/// Why `krate`'s published crate has an advisory or is not the pinned one, or why one of
/// `copies`, the copies of its release, is not that crate but its pinned patch.
///
/// # Errors
///
/// Returns why the scratch package cannot be written, cargo cannot resolve it, the crate
/// cannot be read or unpacked, or a tree cannot be walked or read.
fn copy_problems(
    runner: &mut dyn Runner,
    krate: &Vendored,
    copies: &[&Vendored],
) -> Result<Vec<String>, Failure> {
    let scratch = format!("{VENDORED_SCRATCH}/{}-{}", krate.name, krate.version);
    let manifest = format!("{scratch}/Cargo.toml");
    let deny = format!("{scratch}/deny.toml");
    let unpacked = format!("{scratch}/unpacked");
    let failed = |what: &str, error: &dyn core::fmt::Display| {
        Failure::from(format!("cannot {what}: {error}"))
    };
    runner
        .fresh_dir(&unpacked)
        .map_err(|error| failed(&format!("empty {unpacked}"), &error))?;
    for (path, text) in [
        (manifest.clone(), scratch_manifest(krate)),
        (
            format!("{scratch}/src/lib.rs"),
            "//! Depends on a vendored crate's published release.\n".to_owned(),
        ),
        (deny.clone(), SCRATCH_DENY.to_owned()),
    ] {
        runner
            .write(&path, &text)
            .map_err(|error| failed(&format!("write {path}"), &error))?;
    }
    let metadata = runner
        .capture(&Cmd::new(
            "cargo",
            &[
                "metadata",
                "--format-version",
                "1",
                "--manifest-path",
                &manifest,
            ],
            Dir::Root,
        ))
        .map_err(|error| failed(&format!("fetch {}@{}", krate.name, krate.version), &error))?;
    let archive = published_crate(&metadata, krate)?;
    let digest = runner
        .sha256(&archive)
        .map_err(|error| failed(&format!("read {archive}"), &error))?;
    if digest != krate.checksum {
        return Ok(vec![format!(
            "{archive}: SHA-256 {digest}, not the pinned {}",
            krate.checksum
        )]);
    }
    runner
        .run(&unpack_command(&archive, &unpacked))
        .map_err(|error| failed(&format!("unpack {archive}"), &error))?;
    let top = format!("{}-{}/", krate.name, krate.version);
    let mut problems = Vec::new();
    let mut published = Vec::new();
    for path in runner
        .files_below(&unpacked)
        .map_err(|error| failed(&format!("walk {unpacked}"), &error))?
    {
        match path.strip_prefix(&top) {
            Some(inside) => published.push(inside.to_owned()),
            None => problems.push(format!("{archive} holds {path}, outside {top}")),
        }
    }
    let from = format!("{unpacked}/{top}");
    for copy in copies {
        let held = runner
            .files_below(copy.dir)
            .map_err(|error| failed(&format!("walk {}", copy.dir), &error))?;
        problems.extend(differences(runner, copy, (&from, &published), &held)?);
    }
    problems.extend(advisory_problems(
        &runner.run_for_stdout(&deny_command(&manifest, &deny)),
        krate,
    ));
    Ok(problems)
}

/// cargo-deny's check of the advisories of the package at `manifest`, its configuration
/// `deny`, its report in JSON lines on stderr. It fetches the advisory database itself, as
/// the supply-chain steps do, so that it holds no order against them.
pub(crate) fn deny_command(manifest: &str, deny: &str) -> Cmd {
    Cmd::new(
        "cargo",
        &[
            "deny",
            "--manifest-path",
            manifest,
            "--config",
            deny,
            "--format",
            "json",
            "check",
            "advisories",
        ],
        Dir::Root,
    )
}

/// The advisories of the published `krate`, at its version, in cargo-deny's report `ran`
/// ([`deny_command`]), and every way the report is not a whole one.
///
/// The scratch package resolves the crate's dependencies afresh, with no lock, to their
/// newest versions of the day; the GPU workspace's own cargo-deny step holds the locked ones.
/// So an advisory of another crate of that tree is no finding of this gate, which reads only
/// the vendored crate's: its verdict depends on the crate and the advisory database alone.
/// cargo-deny's exit says nothing then (another crate's advisory fails it, and a manifest it
/// cannot read ends it with success), so the report is read instead: each line one of its
/// JSON records, an error it logs or a diagnostic of no crate refused, and its summary
/// required, the proof that the check ran to its end.
pub(crate) fn advisory_problems(ran: &Ran, krate: &Vendored) -> Vec<String> {
    if let Err(
        error @ CommandFailure {
            failed: Failed::NotStarted(_),
            ..
        },
    ) = &ran.ended
    {
        return vec![format!("cannot run cargo-deny: {error}")];
    }
    let mut problems = Vec::new();
    let mut summaries = 0_usize;
    for line in ran.stderr.lines().filter(|line| !line.trim().is_empty()) {
        let record: Option<serde_json::Value> = serde_json::from_str(line).ok();
        let fields = record.as_ref().and_then(|record| record.get("fields"));
        let text = |key: &str| {
            fields
                .and_then(|fields| fields.get(key))
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
        };
        match record
            .as_ref()
            .and_then(|record| record.get("type"))
            .and_then(serde_json::Value::as_str)
        {
            Some("summary") => summaries = summaries.saturating_add(1),
            Some("log") => {
                if text("level") == "ERROR" {
                    problems.push(format!("cargo-deny: {}", text("message")));
                }
            }
            Some("diagnostic") => {
                if text("severity") == "error" {
                    problems.extend(diagnostic_problem(fields, krate));
                }
            }
            _ => problems.push(format!(
                "cargo-deny wrote `{line}`, not a record of its JSON report"
            )),
        }
    }
    if summaries != 1 {
        problems.push(format!(
            "cargo-deny wrote {summaries} summaries of its advisories check, not one: it did not \
             run to its end"
        ));
    }
    problems
}

/// The finding of one of cargo-deny's error diagnostics, its `fields`: the vendored `krate`'s
/// advisory, a failure of no crate, or none when it names only other crates.
fn diagnostic_problem(fields: Option<&serde_json::Value>, krate: &Vendored) -> Option<String> {
    let field = |key: &str| fields.and_then(|fields| fields.get(key));
    let message = field("message")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let crates: Vec<(&str, &str)> = field("graphs")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|graph| {
            let named = graph.get("Krate")?;
            Some((
                named.get("name")?.as_str()?,
                named.get("version")?.as_str()?,
            ))
        })
        .collect();
    if crates.is_empty() {
        Some(format!("cargo-deny: {message}"))
    } else if crates.contains(&(krate.name, krate.version)) {
        let id = field("advisory")
            .and_then(|advisory| advisory.get("id"))
            .or_else(|| field("code"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        Some(format!(
            "{}@{}: {id}: {message} (cargo-deny, the published crate's advisories)",
            krate.name, krate.version
        ))
    } else {
        None
    }
}

/// Why `copied`, the files of `krate`'s copy, are not `published`, the files of its crate
/// unpacked in `from`, but its pinned and removed ones.
///
/// # Errors
///
/// Returns why a file cannot be read or hashed.
fn differences(
    runner: &mut dyn Runner,
    krate: &Vendored,
    (from, published): (&str, &[String]),
    copied: &[String],
) -> Result<Vec<String>, Failure> {
    let unread =
        |path: &str, error: io::Error| Failure::from(format!("cannot read {path}: {error}"));
    let paths: BTreeSet<&str> = published
        .iter()
        .chain(copied)
        .map(String::as_str)
        .chain(krate.pinned.iter().map(|(path, _)| *path))
        .chain(krate.removed.iter().copied())
        .collect();
    let mut problems = Vec::new();
    for path in paths {
        let in_crate = published.iter().any(|file| file == path);
        let in_copy = copied.iter().any(|file| file == path);
        let copy = format!("{}/{path}", krate.dir);
        if krate.removed.contains(&path) {
            if in_copy {
                problems.push(format!("{copy}: listed as removed, yet in the copy"));
            }
            if !in_crate {
                problems.push(format!(
                    "{copy}: listed as removed, but the published crate holds no such file"
                ));
            }
        } else if let Some((_, pin)) = krate.pinned.iter().find(|(pinned, _)| *pinned == path) {
            if in_copy {
                let digest = runner.sha256(&copy).map_err(|error| unread(&copy, error))?;
                if digest != *pin {
                    problems.push(format!("{copy}: SHA-256 {digest}, not its pinned {pin}"));
                }
            } else {
                problems.push(format!("{copy}: pinned, yet not in the copy"));
            }
        } else if !in_crate {
            problems.push(format!(
                "{copy}: not in the published crate, and neither pinned nor removed"
            ));
        } else if in_copy {
            let original = format!("{from}{path}");
            let ours = runner
                .read_bytes(&copy)
                .map_err(|error| unread(&copy, error))?;
            let theirs = runner
                .read_bytes(&original)
                .map_err(|error| unread(&original, error))?;
            if ours != theirs {
                problems.push(format!(
                    "{copy}: differs from the published crate's, and is not pinned"
                ));
            }
        } else {
            problems.push(format!(
                "{copy}: missing, a file of the published crate not listed as removed"
            ));
        }
    }
    Ok(problems)
}

#[cfg(test)]
#[path = "vendored_tests.rs"]
mod tests;
