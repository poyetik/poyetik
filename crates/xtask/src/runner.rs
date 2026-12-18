//! How the check runs commands and reads files: the runner, its failures and its real implementation.

use core::num::NonZeroUsize;
use core::time::Duration;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Instant;

use sha2::{Digest, Sha256};

use crate::{
    changes::nul_separated,
    preflight::{
        Environment, LibraryRoots, cargo_config_candidates, foreign_library_dirs, holds_a_manifest,
        is_a_manifest, node_config_candidates, vulkan_override, vulkan_searched,
    },
    steps::{Cmd, Dir, Sizing},
};

/// How a command that ran ended without success.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// It exited with this code (never 0).
    Code(i32),
    /// A signal stopped it: its number.
    Signal(i32),
}

/// Why a command did not succeed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failed {
    /// The program could not be started (missing, not executable): the system's reason.
    NotStarted(String),
    /// It ran and ended unsuccessfully, with the line of its error output that says why
    /// when that output was captured ([`error_reason`]).
    Ended {
        /// How it ended.
        exit: Exit,
        /// What it said about it.
        reason: Option<String>,
    },
    /// It succeeded but wrote something other than UTF-8 text.
    NotText,
}

/// A command that did not succeed: its line and why. Displayed as one line naming the
/// command once, with its exit code or signal and its own reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandFailure {
    /// The command line ([`Cmd::line`]).
    pub line: String,
    /// Why it failed.
    pub failed: Failed,
}

impl CommandFailure {
    /// A failure of `cmd`.
    #[must_use]
    pub fn of(cmd: &Cmd, failed: Failed) -> Self {
        Self {
            line: cmd.line(),
            failed,
        }
    }
}

/// The usual names of the signals whose numbers POSIX fixes, the same on Linux and macOS.
pub(crate) const SIGNAL_NAMES: [(i32, &str); 8] = [
    (1, "SIGHUP"),
    (2, "SIGINT"),
    (3, "SIGQUIT"),
    (6, "SIGABRT"),
    (9, "SIGKILL"),
    (11, "SIGSEGV"),
    (13, "SIGPIPE"),
    (15, "SIGTERM"),
];

impl core::fmt::Display for CommandFailure {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let line = &self.line;
        match &self.failed {
            Failed::NotStarted(error) => write!(f, "cannot run `{line}`: {error}"),
            Failed::NotText => write!(f, "`{line}` wrote output that is not UTF-8 text"),
            Failed::Ended { exit, reason } => {
                match exit {
                    Exit::Code(code) => write!(f, "`{line}` exited with code {code}")?,
                    Exit::Signal(signal) => {
                        write!(f, "`{line}` was stopped by signal {signal}")?;
                        if let Some((_, name)) =
                            SIGNAL_NAMES.iter().find(|(number, _)| number == signal)
                        {
                            write!(f, " ({name})")?;
                        }
                    }
                }
                reason
                    .as_ref()
                    .map_or(Ok(()), |reason| write!(f, ": {reason}"))
            }
        }
    }
}

/// The line of a command's error output that says why it failed.
///
/// The first line starting with `error` or `fatal` (cargo writes `help:` lines after its
/// error, rustup `info:` lines before it, git `fatal:`), otherwise the first non-empty
/// line; `None` when the command wrote nothing.
#[must_use]
pub fn error_reason(stderr: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stderr);
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines.clone().next();
    lines
        .find(|line| line.starts_with("error") || line.starts_with("fatal"))
        .or(first)
        .map(str::to_owned)
}

/// How a process that did not succeed ended.
pub(crate) fn exit_of(status: std::process::ExitStatus) -> Exit {
    #[cfg(unix)]
    let signal = {
        use std::os::unix::process::ExitStatusExt as _;
        status.signal()
    };
    #[cfg(not(unix))]
    let signal = None;
    // On Unix a process that has no exit code was stopped by a signal.
    status
        .code()
        .map_or_else(|| Exit::Signal(signal.unwrap_or_default()), Exit::Code)
}

/// What a command [`Runner::run_for_stdout`] ran wrote, and how it ended.
#[derive(Debug)]
pub struct Ran {
    /// What it wrote on stdout, its result: empty when the command did not start or wrote
    /// what is not text.
    pub stdout: String,
    /// What it wrote on stderr, bytes that are not UTF-8 replaced: empty when it did not
    /// start.
    pub stderr: String,
    /// Why the command could not be started, did not succeed (with the reason it wrote on
    /// stderr, [`error_reason`]), or wrote on stdout what is not text.
    pub ended: Result<(), CommandFailure>,
}

/// Executes commands and reads files on behalf of [`run_steps`](crate::actions::run_steps).
pub trait Runner {
    /// Runs a command, its output going to the terminal.
    ///
    /// # Errors
    ///
    /// Returns why the command could not be started or did not succeed.
    fn run(&mut self, cmd: &Cmd) -> Result<(), CommandFailure>;

    /// Reads a text file below the repository root.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be read.
    fn read(&mut self, path: &str) -> io::Result<String>;

    /// Reads a file below the repository root as bytes, whatever they hold (a
    /// WebAssembly module).
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be read.
    fn read_bytes(&mut self, path: &str) -> io::Result<Vec<u8>>;

    /// Empties a directory below the repository root, creating it if needed.
    ///
    /// # Errors
    ///
    /// Returns an error when the directory cannot be removed or created.
    fn fresh_dir(&mut self, path: &str) -> io::Result<()>;

    /// The SHA-256 of a file below the repository root, or at an absolute path, in lowercase
    /// hexadecimal, as crates.io writes a crate's checksum (`sha256_hex`).
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be read.
    fn sha256(&mut self, path: &str) -> io::Result<String>;

    /// The regular files below a directory under the repository root, each relative to it,
    /// sorted (the module's `files_below`).
    ///
    /// # Errors
    ///
    /// Returns an error when a directory cannot be read, or one naming the first entry that is
    /// neither a regular file nor a directory: a link, which this walk never follows, or
    /// anything else.
    fn files_below(&mut self, dir: &str) -> io::Result<Vec<String>>;

    /// The files tracked by git matching any of `patterns` (git pathspecs such as
    /// `*.ts`), relative to the root, but those deleted from the work tree and not yet from
    /// the index: no gate can read them, and cargo builds the work tree.
    ///
    /// # Errors
    ///
    /// Returns why git could not list them.
    fn tracked(&mut self, patterns: &[&str]) -> Result<Vec<String>, CommandFailure>;

    /// Runs a command and returns what it wrote on stdout.
    ///
    /// # Errors
    ///
    /// Returns why the command could not be started or did not succeed, with the reason
    /// it wrote on stderr.
    fn capture(&mut self, cmd: &Cmd) -> Result<String, CommandFailure>;

    /// Runs a command whose stdout is its result: returns what it wrote there and on stderr,
    /// whether it succeeded or not, and how it ended, the reason it wrote on stderr
    /// included ([`Ran`]). Both are read whole once it ends, so that a caller can show them
    /// in the order the command wrote its result and its summary: nothing shows while it
    /// runs. Output that is not UTF-8 text fails a command that succeeded
    /// ([`Failed::NotText`]); one that failed keeps its exit, its bytes out of UTF-8
    /// replaced.
    fn run_for_stdout(&mut self, cmd: &Cmd) -> Ran;

    /// Writes `text` to a file below the repository root, creating its directory if needed.
    ///
    /// # Errors
    ///
    /// Returns an error when the directory or the file cannot be written.
    fn write(&mut self, path: &str, text: &str) -> io::Result<()>;

    /// How many threads the checks may use at once (at least one): the machine's, or the cap
    /// [`JOBS_VARIABLE`] sets ([`jobs_cap`]).
    fn parallelism(&mut self) -> NonZeroUsize;

    /// The cap [`JOBS_VARIABLE`] sets on the threads of the checks, none when it is unset.
    ///
    /// # Errors
    ///
    /// The reason [`jobs_cap`] gives when the variable holds anything but a whole number
    /// from 1 to the machine's threads written in decimal digits alone, with no sign, space
    /// or leading zero.
    fn jobs_cap(&mut self) -> Result<Option<NonZeroUsize>, String>;

    /// What the environment holds that could change cargo from outside the repository.
    fn environment(&mut self) -> Environment;

    /// A reading of a monotonic clock, from an origin fixed for the life of the process:
    /// only the difference of two readings means anything, the time between them. The
    /// checks print it, and never decide anything on it.
    fn clock(&mut self) -> Duration;
}

/// The SHA-256 of `bytes`, in lowercase hexadecimal.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .flat_map(|byte| [byte >> 4_u8, byte & 0x0f_u8])
        .filter_map(|nibble| char::from_digit(u32::from(nibble), 16))
        .collect()
}

/// The regular files below `dir`, each relative to it with `/` between its parts, sorted.
///
/// A link is refused before its target is asked (`Path::is_symlink`), so none is ever walked
/// through or read.
///
/// # Errors
///
/// Returns why a directory cannot be read, or names the first entry that is neither a
/// regular file nor a directory, or whose name is not UTF-8.
pub(crate) fn files_below(dir: &Path) -> io::Result<Vec<String>> {
    let mut found = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        for entry in std::fs::read_dir(dir.join(&relative))? {
            let name = relative.join(entry?.file_name());
            let path = dir.join(&name);
            let refused = || {
                io::Error::other(format!(
                    "{}: neither a regular file nor a directory, or not named in UTF-8",
                    path.display()
                ))
            };
            if path.is_symlink() {
                return Err(refused());
            } else if path.is_dir() {
                pending.push(name);
            } else if path.is_file() {
                found.push(name.to_str().ok_or_else(refused)?.to_owned());
            } else {
                return Err(refused());
            }
        }
    }
    found.sort();
    Ok(found)
}

/// The origin of [`SystemRunner`]'s clock: its first reading in the process.
pub(crate) static CLOCK_ORIGIN: OnceLock<Instant> = OnceLock::new();

/// The variable that caps the threads of the commands the checks start.
///
/// It caps those whose tools read [`WIDTH_VARIABLES`] (Stryker through its argument,
/// [`width_args`]) and the builds of a cargo-mutants run (through its `--jobserver-tasks`,
/// [`capped_args`]), a mutation run's builds and tests together within it
/// ([`jobserver_tasks`], but under a cap of 1, where they are 2; a tool's own threads beyond
/// its share, a compiler's or a linker's, not counted), and the mutation jobs and their
/// timeouts are derived from it.
///
/// Unset, the mutation jobs are half the machine's threads
/// ([`mutation_jobs`](crate::mutation_jobs)) and every other tool sizes itself as its own
/// default has it (most of them, the whole machine). Set to a whole number from 1 to the
/// machine's threads ([`jobs_cap`]), it is what [`Runner::parallelism`] returns, so the
/// mutation jobs, and the timeouts derived from them
/// ([`mutant_timeout_args`](crate::mutant_timeout_args)), are derived from it as
/// they are from the machine, and every command gets [`WIDTH_VARIABLES`] set to its share
/// ([`width`]), but a Stryker run, which gets no [`VITEST_WORKERS`], and xtask sets them for its
/// commands alone. A tool that reads none of them
/// sizes itself as its own default has it, under a cap too: llvm-cov's report (its
/// `-num-threads`, whose default uses every thread, as its documentation states), esbuild
/// and cargo-deny (not observed), and on Linux Mesa's software GPU, lavapipe, under the
/// tests that open a device: Mesa's list of environment variables documents
/// `LP_NUM_THREADS`, which the preflight refuses, with a default of the number of CPU cores,
/// not observed for lavapipe's compute (its probe and the cap's decision, #24 step 313). A value it cannot read is refused by the commands that
/// start tools (`starts_tools` of the commands), and only those.
pub const JOBS_VARIABLE: &str = "XTASK_JOBS";

/// The variables that size how many threads a tool runs at once, which a cap
/// ([`JOBS_VARIABLE`]) sets for every command.
///
/// Cargo's build jobs, the test threads of libtest and of nextest, and the workers of
/// Vitest (read by its configuration's defaults, Vitest 5). None changes what a tool computes or checks, only how many of its
/// units run at once, but Vitest's workers under Stryker ([`VITEST_WORKERS`]), which a Stryker
/// run never gets: its cap is an argument
/// ([`stryker_command`](crate::steps::stryker_command)).
///
/// In xtask's own environment, the preflight refuses those of a family of
/// [`REFUSED_VARIABLE_PREFIXES`](crate::REFUSED_VARIABLE_PREFIXES) (Cargo's build settings,
/// nextest's) and accepts the others, those of a tool's family
/// ([`REFUSED_TOOL_PREFIXES`](crate::REFUSED_TOOL_PREFIXES): Vitest's workers) included,
/// which change only how many units of a tool run at once (decided 2026-12-10: a run may set
/// its own test threads).
pub const WIDTH_VARIABLES: [&str; 4] = [
    "CARGO_BUILD_JOBS",
    "RUST_TEST_THREADS",
    "NEXTEST_TEST_THREADS",
    VITEST_WORKERS,
];

/// Vitest's workers, one of [`WIDTH_VARIABLES`], removed from the environment of every Stryker
/// run ([`Sizing::Stryker`]), capped or not, whatever xtask's own environment holds.
///
/// Stryker's Vitest runner runs the tests of each mutant in workers it sizes itself, its
/// cap being `--concurrency` ([`width_args`]). Vitest given workers by this variable ran some
/// mutants where the tests did not see them active, so they survived, a different set at each
/// run (observed 2026-12-15 on `tooling/wasm-build`: none survived without the variable, and 39,
/// then 40, did with it at 4).
pub const VITEST_WORKERS: &str = "VITEST_MAX_WORKERS";

/// The cap `value` of [`JOBS_VARIABLE`] sets on a machine of `machine` threads: none when
/// the variable is unset.
///
/// # Errors
///
/// A value that is not a whole number from 1 to `machine` written in decimal digits alone,
/// with no sign, space or leading zero: the reason, the value quoted.
pub fn jobs_cap(
    value: Option<&std::ffi::OsStr>,
    machine: NonZeroUsize,
) -> Result<Option<NonZeroUsize>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    value
        .to_str()
        .filter(|text| {
            !text.starts_with('0')
                && !text.is_empty()
                && text.bytes().all(|byte| byte.is_ascii_digit())
        })
        .and_then(|text| text.parse::<NonZeroUsize>().ok())
        .filter(|cap| *cap <= machine)
        .map(Some)
        .ok_or_else(|| {
            format!(
                "{JOBS_VARIABLE}=\"{}\" is not a whole number from 1 to {machine} (the machine's \
                 threads) written in decimal digits alone, with no sign, space or leading zero",
                value.display()
            )
        })
}

/// The threads each process of `cmd` may use under a cap of `cap`.
///
/// The cap, or, for a cargo-mutants run ([`Sizing::Mutants`]), the test threads of each job (one
/// for [`Sizing::SerialMutants`], whatever the cap): the whole cap for one job, which never builds
/// while it tests; for several, half the cap shared among the jobs, at least one, the rest of the
/// cap going to the pool their builds share ([`jobserver_tasks`]), so that the builds and the tests
/// of every job together stay within the cap (2 under a cap of 1, whose one job's build holds a
/// token of its own beside the pool's one).
///
/// The jobs the checks run ([`mutation_jobs`](crate::mutation_jobs), half the cap) so test
/// on one thread each from a cap of 4 on: half the cap to the tests is a choice, not a
/// measured optimum; another split within the cap (two threads each and a pool of one task,
/// under a cap of 6 and 3 jobs) would give the tests more threads and the builds fewer,
/// unmeasured. Its cost is dated in `crates/xtask/README.md`.
#[must_use]
pub fn width(cmd: &Cmd, cap: NonZeroUsize) -> NonZeroUsize {
    match cmd.sizing {
        Sizing::Mutants(jobs) => test_threads(jobs, cap),
        Sizing::SerialMutants => NonZeroUsize::MIN,
        Sizing::Plain | Sizing::Stryker => cap,
    }
}

/// The test threads of each job of a cargo-mutants run of `jobs` jobs under a cap of `cap`:
/// the cap for one job, half the cap shared among several, at least one.
fn test_threads(jobs: NonZeroUsize, cap: NonZeroUsize) -> NonZeroUsize {
    if jobs == NonZeroUsize::MIN {
        return cap;
    }
    (cap.get() / 2)
        .checked_div(jobs.get())
        .and_then(NonZeroUsize::new)
        .unwrap_or(NonZeroUsize::MIN)
}

/// The tasks of the jobserver a cargo-mutants run of `jobs` jobs shares among its builds
/// under a cap of `cap`, at least one.
///
/// For one job, all of the cap but the implicit token; for several, what the jobs' test
/// threads ([`width`]) leave of the cap.
///
/// Why this bounds the run: a cargo process that builds runs one compiler on the implicit
/// token of the jobserver protocol, beside the pool's tokens, a job that tests runs its `w`
/// test threads outside the jobserver, and once every job tests, no build holds the pool.
/// With `k` of the jobs testing, `k·w + (jobs − k) + pool` threads run while one builds, and
/// `jobs·w` when none does. One job thus runs at most `max(w, 1 + pool)`, the cap; several,
/// at most `jobs·w + pool`, which is the cap whenever `jobs·w` is below it, and
/// [`mutation_jobs`](crate::mutation_jobs) gives half the cap. So every cap holds but 1,
/// where the floor of one task makes the bound 2. A tool's own threads beyond these (a
/// compiler's or a linker's) are not counted.
#[must_use]
pub fn jobserver_tasks(jobs: NonZeroUsize, cap: NonZeroUsize) -> NonZeroUsize {
    let tested = if jobs == NonZeroUsize::MIN {
        1
    } else {
        jobs.get().saturating_mul(test_threads(jobs, cap).get())
    };
    NonZeroUsize::new(cap.get().saturating_sub(tested)).unwrap_or(NonZeroUsize::MIN)
}

/// The arguments `cmd` runs with under a cap of `cap`: its own, and those the cap adds.
///
/// A cargo-mutants run ([`Sizing::Mutants`], [`Sizing::SerialMutants`] as one job) gains
/// `--jobserver-tasks` at its [`jobserver_tasks`], right before its first `--`, past which its
/// arguments go to the tests: cargo-mutants shares one GNU jobserver among the builds of every job,
/// of as many tasks as the machine has threads by default (its `--help` at its pinned release,
/// [`PINNED_TOOLS`](crate::PINNED_TOOLS)), and cargo sizes its builds by an inherited jobserver,
/// never by `CARGO_BUILD_JOBS` (the source of the pinned toolchain's cargo, 1.99.1,
/// `src/cargo/core/compiler/build_runner/mod.rs`: its build runner takes the client it inherits and
/// reads its `jobs` only without one; read 2026-12-11; observed the same day: 6 compilers at once
/// under 3 jobs of cargo-mutants given `--jobserver-tasks 3`, each with `CARGO_BUILD_JOBS=1`). Any
/// other command gains [`width_args`] at its [`width`].
#[must_use]
pub fn capped_args(cmd: &Cmd, cap: NonZeroUsize) -> Vec<String> {
    let jobs = match cmd.sizing {
        Sizing::Mutants(jobs) => jobs,
        Sizing::SerialMutants => NonZeroUsize::MIN,
        Sizing::Plain | Sizing::Stryker => {
            let mut args = cmd.args.clone();
            args.extend(width_args(cmd, width(cmd, cap)));
            return args;
        }
    };
    let mut args: Vec<String> = cmd
        .args
        .iter()
        .take_while(|arg| *arg != "--")
        .cloned()
        .collect();
    let rest = cmd.args.iter().skip(args.len()).cloned();
    args.extend([
        "--jobserver-tasks".to_owned(),
        jobserver_tasks(jobs, cap).to_string(),
    ]);
    args.extend(rest);
    args
}

/// The arguments a cap adds to `cmd` at its `width`.
///
/// Stryker's concurrency for a Stryker run ([`Sizing::Stryker`], which reads no variable for
/// it), none for any other command, whose tools read [`WIDTH_VARIABLES`].
#[must_use]
pub fn width_args(cmd: &Cmd, width: NonZeroUsize) -> Vec<String> {
    match cmd.sizing {
        Sizing::Stryker => vec!["--concurrency".to_owned(), width.to_string()],
        Sizing::Plain | Sizing::Mutants(_) | Sizing::SerialMutants => Vec::new(),
    }
}

/// The cap `value` of [`JOBS_VARIABLE`] sets on this machine ([`jobs_cap`] at its threads),
/// read once, as `main` reads it from xtask's own environment for [`SystemRunner::jobs`].
///
/// # Errors
///
/// The reason [`jobs_cap`] gives.
pub fn read_jobs_cap(value: Option<&std::ffi::OsStr>) -> Result<Option<NonZeroUsize>, String> {
    jobs_cap(value, machine_threads())
}

/// The threads of the machine (at least one).
fn machine_threads() -> NonZeroUsize {
    std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN)
}

/// Runs real commands below a repository root.
#[derive(Debug, Clone)]
pub struct SystemRunner {
    /// The repository root.
    pub root: PathBuf,
    /// Variables set for every command it starts, on top of xtask's own: none for the
    /// checks, which keep the user's git configuration (`safe.directory`, for one); a
    /// test's runner sets those that keep git from reading the machine's configuration.
    pub env: &'static [(&'static str, &'static str)],
    /// The cap of [`JOBS_VARIABLE`] it runs under, as `main` reads it once from xtask's own
    /// environment with [`read_jobs_cap`], which bounds it by the machine's threads (a test may
    /// set any, without touching the process's environment): none when unset, and the reason
    /// when it cannot be read, which [`cli`](crate::cli::cli) refuses for every command that
    /// starts a tool of the checks, so that only a command that starts none runs under it,
    /// uncapped.
    pub jobs: Result<Option<NonZeroUsize>, String>,
}

/// The variables under which a test runs git without the machine's configuration.
///
/// Neither the system's configuration nor the user's (`GIT_CONFIG_NOSYSTEM`, `GIT_CONFIG_GLOBAL`:
/// their aliases, hooks path, `core.attributesFile`, `core.excludesFile`), nor the system's
/// attributes (`GIT_ATTR_NOSYSTEM`), nor the user's attributes, ignore file and
/// configuration that git reads below `XDG_CONFIG_HOME`, or `$HOME/.config` when it is not
/// set (`XDG_CONFIG_HOME` pointed at `/dev/null`, below which no file can be). The checks
/// keep the user's configuration ([`SystemRunner::env`]); xtask's tests, the hooks' ones
/// included, set every one of these. `GIT_CONFIG_GLOBAL` needs git 2.32 or later, an older
/// git ignoring it silently and reading the user's `~/.gitconfig` (the preflight's refusal
/// of an older git is #24 step 153; `ignores_the_user_s_git_configuration` proves the git
/// that runs reads none).
pub const HERMETIC_GIT: [(&str, &str); 4] = [
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_ATTR_NOSYSTEM", "1"),
    ("XDG_CONFIG_HOME", "/dev/null"),
];

/// The variables git sets for a hook that name one repository.
///
/// They are listed by `git rev-parse --local-env-vars`. A command inheriting them acts on
/// that repository whatever its working directory, so every command xtask runs is started
/// without them: its working directory alone says which repository it works on. The list's
/// `GIT_NO_REPLACE_OBJECTS` is not among them: xtask sets it for git instead; nor is
/// `GIT_INTERNAL_SUPER_PREFIX`, which git before 2.40 lists too, and which stays.
pub const LOCAL_GIT_VARIABLES: [&str; 14] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
];

/// The variables that change how git reads a pathspec: literal, glob or case-insensitive.
///
/// xtask's pathspecs (`*.rs`, `:(exclude)<dir>/`) are its own, written for git's default
/// reading: under `GIT_LITERAL_PATHSPECS` they match nothing, under `GIT_GLOB_PATHSPECS`
/// `*.rs` matches the files at the root only, and under `GIT_NOGLOB_PATHSPECS` nothing; a
/// gate given no file may pass vacuously. `GIT_ICASE_PATHSPECS` only widens a match, and is removed
/// with them. Git does not list them among its local variables ([`LOCAL_GIT_VARIABLES`]).
pub const PATHSPEC_GIT_VARIABLES: [&str; 4] = [
    "GIT_LITERAL_PATHSPECS",
    "GIT_GLOB_PATHSPECS",
    "GIT_NOGLOB_PATHSPECS",
    "GIT_ICASE_PATHSPECS",
];

/// The variable whose diff options git applies after those of its command line:
/// `GIT_DIFF_OPTS=-u0`, a profile's wish for terse diffs, would drop the context lines
/// cargo-mutants reads to find the changed functions, whatever [`diff_since`](crate::changes::diff_since) asks for.
///
/// `GIT_EXTERNAL_DIFF` is overridden by `--no-ext-diff`; `GIT_ATTR_SOURCE`, which reads the
/// attributes from another tree, is out of scope: no honest change sets it for a check.
pub(crate) const DIFF_GIT_VARIABLES: [&str; 1] = ["GIT_DIFF_OPTS"];

/// The settings of git's configuration that change what xtask parses of its output, each
/// at git's own default.
///
/// Every git command of the checks is given them above any file's (`GIT_CONFIG_COUNT`,
/// `GIT_CONFIG_KEY_<n>`, `GIT_CONFIG_VALUE_<n>`, as `git -c` gives them; git 2.31 or later
/// reads them, an older git ignoring them silently: the preflight's refusal of an older
/// git is #24 step 153). A setting newer than the git that runs (`diff.srcPrefix` and
/// `diff.dstPrefix`, git 2.45) needs no least version: a git ignores a
/// setting it does not know, and lacks what it would change.
///
/// So a user's configuration (a line or column number before each name `git grep` prints, a
/// signature or decorations after each commit `git log` lists, another format or date,
/// prefixes and colors in a diff, abbreviated hashes, colors of any command, a log printed in
/// another encoding, untracked files hidden from the status or a short status, a long status
/// compared with another branch, attributes marking a file binary, which turn its lines into
/// `Binary file … matches` and its diff into `Binary files … differ`) changes no output a
/// gate reads: the settings of [`GIT_OUTPUT_FAMILIES`], in every read the
/// hostile-configuration tests make in git's plainest form (`grep`, `log` with and without
/// a format, `show`, `diff`, `status` long and short, `branch`, `ls-files`). A read of
/// another command, or a setting none of those reads shows, adds its setting here and its
/// read to the tests. Outside those families, `column.ui`, `branch.sort`,
/// `notes.displayRef` and `mailmap.file` change the plain form of `branch`, `log` or
/// `show`, and no read a gate makes; an ignore file of the user's (`core.excludesFile`)
/// changes `status` and what `--exclude-standard` lists, so the gates list untracked code,
/// test data and settings by the repository's own `.gitignore` files (`UNTRACKED_LISTING`);
/// a setting of the index (`core.trustctime`, held by the tests) changes `status`, and what
/// it hides is seen by the bytes ([`unshown`](crate::proof_record::unshown)). Settings with no value meaning "unset" (`diff.external`,
/// `diff.orderFile`) are turned off on each command line that could read them
/// (`--no-ext-diff`, an explicit order), and held by the hostile-configuration tests.
pub const NEUTRAL_GIT_CONFIG: [(&str, &str); 45] = [
    ("grep.lineNumber", "false"),
    ("grep.column", "false"),
    ("grep.fullName", "false"),
    ("grep.extendedRegexp", "false"),
    ("grep.patternType", "default"),
    ("color.ui", "never"),
    ("color.diff", "never"),
    ("color.status", "never"),
    ("color.branch", "never"),
    ("color.grep", "never"),
    ("color.showBranch", "never"),
    ("color.interactive", "never"),
    ("diff.colorMoved", "no"),
    ("log.decorate", "no"),
    ("log.date", "default"),
    ("log.mailmap", "true"),
    ("format.pretty", "medium"),
    ("status.short", "false"),
    ("status.branch", "false"),
    ("log.showSignature", "false"),
    ("log.abbrevCommit", "false"),
    ("log.follow", "false"),
    ("log.showRoot", "true"),
    ("diff.noprefix", "false"),
    ("diff.mnemonicPrefix", "false"),
    ("diff.suppressBlankEmpty", "false"),
    ("diff.relative", "false"),
    ("diff.renames", "true"),
    ("diff.context", "3"),
    ("diff.interHunkContext", "0"),
    ("diff.algorithm", "myers"),
    ("diff.indentHeuristic", "true"),
    ("core.quotePath", "true"),
    ("status.showUntrackedFiles", "normal"),
    ("status.relativePaths", "true"),
    ("core.attributesFile", "/dev/null"),
    ("i18n.logOutputEncoding", "UTF-8"),
    ("core.abbrev", "auto"),
    ("status.displayCommentPrefix", "false"),
    ("status.aheadBehind", "true"),
    ("advice.statusHints", "true"),
    ("color.advice", "never"),
    ("diff.srcPrefix", "a/"),
    ("diff.dstPrefix", "b/"),
    ("status.compareBranches", "@{upstream}"),
];

/// The settings of git's families of output settings ([`GIT_OUTPUT_FAMILIES`]) that are not
/// in [`NEUTRAL_GIT_CONFIG`], each with why no output a gate reads changes with it.
///
/// The family test (`classes_every_output_setting_git_lists`) requires every setting the
/// machine's git lists (`git help --config`) in those families to be in one list or the
/// other, names compared in any case as git compares them, so that a setting a newer git
/// adds is classified before it can change a read.
pub const GIT_KEYS_NO_GATE_READS: [(&str, &str); 31] = [
    (
        "color.pager",
        "colors only through a pager, and the checks start none",
    ),
    ("color.push", "the messages of a push, which no gate reads"),
    ("color.remote", "a remote's messages, which no gate reads"),
    (
        "color.transport",
        "the messages of a transport, which no gate reads",
    ),
    (
        "diff.autoRefreshIndex",
        "refreshes the index's file times, no output",
    ),
    (
        "diff.colorMovedWS",
        "only with `diff.colorMoved`, which is `no`",
    ),
    (
        "diff.dirstat",
        "only with `--dirstat`, which no read passes",
    ),
    (
        "diff.external",
        "turned off on each command line (`--no-ext-diff`)",
    ),
    (
        "diff.guitool",
        "the difftool's, which the checks never start",
    ),
    ("diff.ignoreSubmodules", "the pre-push hook refuses one"),
    (
        "diff.orderFile",
        "each diff a gate parses gives its paths in an order of its own",
    ),
    (
        "diff.renameLimit",
        "the diffs a gate parses pass `--no-renames` or name one file",
    ),
    (
        "diff.statGraphWidth",
        "only with `--stat`, which no read passes",
    ),
    (
        "diff.statNameWidth",
        "only with `--stat`, which no read passes",
    ),
    ("diff.submodule", "the pre-push hook refuses one"),
    ("diff.tool", "the difftool's, which the checks never start"),
    (
        "diff.trustExitCode",
        "only with `diff.external`, turned off by `--no-ext-diff`",
    ),
    (
        "diff.wordRegex",
        "only with `--word-diff`, which no read passes",
    ),
    ("diff.wsErrorHighlight", "a color, and colors are `never`"),
    (
        "grep.fallbackToNoIndex",
        "only outside a repository, where no check runs",
    ),
    ("grep.threads", "how fast a search runs, not what it prints"),
    (
        "i18n.commitEncoding",
        "the encoding a commit records, not how git prints it",
    ),
    (
        "log.diffMerges",
        "only with `-m` or `--diff-merges`, which no read passes",
    ),
    (
        "log.excludeDecoration",
        "decorations only, which `log.decorate` turns off",
    ),
    (
        "log.graphColors",
        "only with `--graph`, which no read passes",
    ),
    (
        "log.graphIndent",
        "only with `--graph`, which no read passes",
    ),
    (
        "log.initialDecorationSet",
        "decorations only, which `log.decorate` turns off",
    ),
    (
        "status.renameLimit",
        "the status a gate reads is compared with itself",
    ),
    (
        "status.renames",
        "the status a gate reads is compared with itself",
    ),
    (
        "status.showStash",
        "a long status's stash line, which no gate reads",
    ),
    ("status.submoduleSummary", "the pre-push hook refuses one"),
];

/// The families of git's settings that change what a command prints, each a prefix of
/// their names, or one name.
///
/// Every setting of them is in [`NEUTRAL_GIT_CONFIG`] or [`GIT_KEYS_NO_GATE_READS`].
/// `color.<command>` is read as one name each, its slots
/// (`color.diff.<slot>`) apart: a color is `never` whatever its slots say.
pub const GIT_OUTPUT_FAMILIES: [&str; 11] = [
    "grep.",
    "log.",
    "diff.",
    "status.",
    "i18n.",
    "format.pretty",
    "color.",
    "core.quotePath",
    "core.abbrev",
    "core.attributesFile",
    "advice.statusHints",
];

/// A command for `program` in `dir`, with the variables of `env`, without the variables of
/// [`LOCAL_GIT_VARIABLES`], [`PATHSPEC_GIT_VARIABLES`] and [`DIFF_GIT_VARIABLES`], nor
/// `RUSTUP_TOOLCHAIN`, reading no input
/// (a command waiting for an answer fails instead of blocking the check), and for git with
/// `LC_ALL=C` (its messages untranslated, as [`error_reason`] reads them) and
/// `GIT_NO_REPLACE_OBJECTS=1`: git reads each commit as it is, never a replacement a local
/// ref gives it, so a replace ref cannot give the merge base or `HEAD` another tree; with
/// `GIT_ATTR_NOSYSTEM=1`, so that the machine's attributes change nothing git reads or
/// writes for the check (the user's are `core.attributesFile`, neutralized; the repository's
/// own, `.gitattributes`, held by its gate): a file marked binary, for one; what an attribute
/// of any of these files, or of `info/attributes`, hid from git when the user's git applied
/// it is seen by the bytes it hid ([`unshown`](crate::proof_record::unshown)); and with [`NEUTRAL_GIT_CONFIG`] above every
/// configuration file. Other
/// ways of showing git another history (a grafts file, a shallow boundary edited by hand)
/// are out of scope: no honest change rewrites the history it is compared with.
///
/// Rustup sets that variable for xtask itself, to the toolchain it chose for it (`cargo
/// +beta xtask`, `RUSTUP_TOOLCHAIN=stable`): inherited, it would replace the toolchain of
/// [`RUST_TOOLCHAIN_FILE`](crate::preflight::RUST_TOOLCHAIN_FILE) for every command. Without it, each command runs with the
/// toolchain of the file (or of an override, which the preflight refuses).
pub(crate) fn command(program: &str, dir: &Path, env: &[(&str, &str)]) -> Command {
    let mut command = Command::new(program);
    let _in_dir = command
        .current_dir(dir)
        .stdin(Stdio::null())
        .envs(env.iter().copied());
    if program == "git" {
        let _untranslated = command
            .env("LC_ALL", "C")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_ATTR_NOSYSTEM", "1");
    }
    let _pinned = command.env_remove("RUSTUP_TOOLCHAIN");
    for variable in LOCAL_GIT_VARIABLES
        .into_iter()
        .chain(PATHSPEC_GIT_VARIABLES)
        .chain(DIFF_GIT_VARIABLES)
    {
        let _without = command.env_remove(variable);
    }
    // After the removal of `GIT_CONFIG_COUNT` above, one of git's local variables.
    if program == "git" {
        let _count = command.env("GIT_CONFIG_COUNT", NEUTRAL_GIT_CONFIG.len().to_string());
        for (index, (key, value)) in NEUTRAL_GIT_CONFIG.iter().enumerate() {
            let _neutral = command
                .env(format!("GIT_CONFIG_KEY_{index}"), key)
                .env(format!("GIT_CONFIG_VALUE_{index}"), value);
        }
    }
    command
}

/// The path of `path`, a configuration file a tool would read, if it exists.
fn existing(path: &Path) -> Option<String> {
    path.is_file().then(|| path.display().to_string())
}

impl SystemRunner {
    /// Where the library paths cargo sets may lead: the target directory (`CARGO_TARGET_DIR`,
    /// else `target` at `root`) and the sysroot of the toolchain the checks run (as `rustc`
    /// names it at the root), each resolved, none that cannot be (an entry into it is then
    /// refused, and the tools' check names why `rustc` did not answer); and the fallback
    /// entries cargo appends on macOS, `$HOME/lib` among them while `HOME` is absolute (cargo
    /// appends none for an unset or empty one, and a relative one would lead elsewhere for
    /// each program); `variable` reads the environment.
    fn library_roots(
        &mut self,
        root: &Path,
        variable: &dyn Fn(&str) -> Option<std::ffi::OsString>,
    ) -> LibraryRoots {
        let target = variable("CARGO_TARGET_DIR")
            .filter(|dir| !dir.is_empty())
            .map_or_else(|| root.join("target"), PathBuf::from);
        let sysroot = self
            .capture(&Cmd::new("rustc", &["--print", "sysroot"], Dir::Root))
            .ok()
            .map(|named| PathBuf::from(named.trim()));
        LibraryRoots {
            under: [Some(target), sysroot]
                .into_iter()
                .flatten()
                .filter_map(|dir| std::fs::canonicalize(dir).ok())
                .collect(),
            cargo_fallbacks: variable("HOME")
                .map(PathBuf::from)
                .filter(|home| home.is_absolute())
                .map(|home| home.join("lib"))
                .into_iter()
                .chain(["/usr/local/lib", "/usr/lib"].map(PathBuf::from))
                .collect(),
        }
    }

    /// The program of the Node.js that runs for the checks, as it names itself
    /// (`process.execPath`, never a shim's path), or none when it cannot be asked, which the
    /// tools' check refuses.
    fn node(&mut self) -> Option<PathBuf> {
        self.capture(&Cmd::new("node", &["-p", "process.execPath"], Dir::Root))
            .ok()
            .map(|named| PathBuf::from(named.trim()))
    }

    /// The command `cmd` as it starts: its program, arguments and variables, and under a cap
    /// ([`JOBS_VARIABLE`]) the [`WIDTH_VARIABLES`] at its [`width`] and its [`width_args`];
    /// a cap that could not be read sets none, since only a command that starts no tool of the
    /// checks runs under one ([`SystemRunner::jobs`]). A Stryker run never has
    /// [`VITEST_WORKERS`], capped or not.
    fn started(&self, cmd: &Cmd) -> Command {
        let mut started = command(cmd.program, &cmd.dir.under(&self.root), self.env);
        let _set = started.envs(cmd.env.iter().map(|(name, value)| (*name, value.as_str())));
        if let Ok(Some(cap)) = self.jobs {
            let shown = width(cmd, cap).to_string();
            let _sized = started
                .args(capped_args(cmd, cap))
                .envs(WIDTH_VARIABLES.map(|name| (name, shown.as_str())));
        } else {
            let _own = started.args(&cmd.args);
        }
        if matches!(cmd.sizing, Sizing::Stryker) {
            let _unset = started.env_remove(VITEST_WORKERS);
        }
        started
    }
}

impl Runner for SystemRunner {
    /// Runs `cmd`, its output written to xtask's stderr, both streams: a closed stdout
    /// (`cargo xtask check | head`) then stops none of the commands xtask starts (CLAUDE.md,
    /// command-line tools), while each keeps a terminal to write to, colors included.
    fn run(&mut self, cmd: &Cmd) -> Result<(), CommandFailure> {
        let status = self
            .started(cmd)
            .stdout(io::stderr())
            .status()
            .map_err(|error| CommandFailure::of(cmd, Failed::NotStarted(error.to_string())))?;
        if status.success() {
            Ok(())
        } else {
            Err(CommandFailure::of(
                cmd,
                Failed::Ended {
                    exit: exit_of(status),
                    reason: None,
                },
            ))
        }
    }

    fn read(&mut self, path: &str) -> io::Result<String> {
        std::fs::read_to_string(self.root.join(path))
    }

    fn read_bytes(&mut self, path: &str) -> io::Result<Vec<u8>> {
        std::fs::read(self.root.join(path))
    }

    fn sha256(&mut self, path: &str) -> io::Result<String> {
        std::fs::read(self.root.join(path)).map(|bytes| sha256_hex(&bytes))
    }

    fn files_below(&mut self, dir: &str) -> io::Result<Vec<String>> {
        files_below(&self.root.join(dir))
    }

    fn fresh_dir(&mut self, path: &str) -> io::Result<()> {
        let dir = self.root.join(path);
        match std::fs::remove_dir_all(&dir) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        std::fs::create_dir_all(dir)
    }

    fn capture(&mut self, cmd: &Cmd) -> Result<String, CommandFailure> {
        let output = self
            .started(cmd)
            .output()
            .map_err(|error| CommandFailure::of(cmd, Failed::NotStarted(error.to_string())))?;
        if output.status.success() {
            String::from_utf8(output.stdout).map_err(|_| CommandFailure::of(cmd, Failed::NotText))
        } else {
            Err(CommandFailure::of(
                cmd,
                Failed::Ended {
                    exit: exit_of(output.status),
                    reason: error_reason(&output.stderr),
                },
            ))
        }
    }

    fn run_for_stdout(&mut self, cmd: &Cmd) -> Ran {
        let output = match self.started(cmd).output() {
            Ok(output) => output,
            Err(error) => {
                return Ran {
                    stdout: String::new(),
                    stderr: String::new(),
                    ended: Err(CommandFailure::of(
                        cmd,
                        Failed::NotStarted(error.to_string()),
                    )),
                };
            }
        };
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        // A command that failed is a failure of its exit whatever it wrote: its stdout is
        // kept, its bytes out of UTF-8 replaced, as its stderr's are.
        let (stdout, ended) = if output.status.success() {
            String::from_utf8(output.stdout).map_or_else(
                |_| (String::new(), Err(CommandFailure::of(cmd, Failed::NotText))),
                |stdout| (stdout, Ok(())),
            )
        } else {
            let failed = Failed::Ended {
                exit: exit_of(output.status),
                reason: error_reason(&output.stderr),
            };
            (
                String::from_utf8_lossy(&output.stdout).into_owned(),
                Err(CommandFailure::of(cmd, failed)),
            )
        };
        Ran {
            stdout,
            stderr,
            ended,
        }
    }

    fn tracked(&mut self, patterns: &[&str]) -> Result<Vec<String>, CommandFailure> {
        // Separated by NUL, every name as it is: git quotes a name out of ASCII otherwise.
        let mut list = |listed: &str| {
            let mut args = vec!["ls-files", "-z", listed, "--"];
            args.extend(patterns);
            self.capture(&Cmd::new("git", &args, Dir::Root))
                .map(|text| nul_separated(&text))
        };
        let deleted = list("--deleted")?;
        list("--cached").map(|cached| {
            cached
                .into_iter()
                .filter(|path| !deleted.contains(path))
                .collect()
        })
    }

    fn write(&mut self, path: &str, text: &str) -> io::Result<()> {
        let file = self.root.join(path);
        file.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        std::fs::write(file, text)
    }

    fn parallelism(&mut self) -> NonZeroUsize {
        self.jobs
            .as_ref()
            .ok()
            .copied()
            .flatten()
            .unwrap_or_else(machine_threads)
    }

    fn jobs_cap(&mut self) -> Result<Option<NonZeroUsize>, String> {
        self.jobs.clone()
    }

    /// The time since the first reading of the process (`CLOCK_ORIGIN`).
    #[expect(
        clippy::disallowed_methods,
        reason = "the one reading of the system clock of the checks: the elapsed time they print, which decides nothing (the ban keeps the engine counting time in samples)"
    )]
    fn clock(&mut self) -> Duration {
        CLOCK_ORIGIN.get_or_init(Instant::now).elapsed()
    }

    /// The names of xtask's own variables, which every command inherits, the npm and pnpm
    /// configuration files of the user and the machine that exist, and the Cargo
    /// configuration files that exist above the root, resolved (a root that cannot be
    /// resolved is walked up as it is).
    fn environment(&mut self) -> Environment {
        let root = std::fs::canonicalize(&self.root).unwrap_or_else(|_| self.root.clone());
        let node = self.node();
        Environment {
            os: std::env::consts::OS,
            variables: std::env::vars_os()
                .map(|(name, _)| name.to_string_lossy().into_owned())
                .collect(),
            cargo_configs: cargo_config_candidates(
                &root,
                std::env::var_os("CARGO_HOME"),
                std::env::var_os("HOME"),
            )
            .into_iter()
            .filter_map(|path| existing(&path))
            .collect(),
            node_configs: node_config_candidates(
                std::env::var_os("HOME"),
                std::env::var_os("XDG_CONFIG_HOME"),
                std::env::var_os("PATH").as_deref(),
                node.as_deref(),
            )
            .into_iter()
            .filter_map(|path| existing(&path))
            .collect(),
            vulkan_searched: vulkan_searched(&|name| std::env::var_os(name), &holds_a_manifest),
            vulkan_overrides: vulkan_override(
                &|name| std::env::var_os(name),
                &holds_a_manifest,
                &is_a_manifest,
            ),
            foreign_library_dirs: foreign_library_dirs(
                &|name| std::env::var_os(name),
                &self.library_roots(&root, &|name| std::env::var_os(name)),
                &|path| std::fs::canonicalize(path).ok(),
            ),
        }
    }
}

#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
