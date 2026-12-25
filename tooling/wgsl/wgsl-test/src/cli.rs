//! The command line of `wgsl-test`: `validate <file>...` and `help`, as a tested function
//! the binary only wires to the process: the binary's own, not an interface for others, and
//! so hidden from the library's documentation.
//!
//! Exit codes: 0 on success, 1 when a file is refused (not read, no proof tier declared, too large,
//! too deep, too broad, not WGSL, not a valid module, or naga panicked on it) or the system refuses
//! the thread naga reads it on, 2 for a usage error. Each problem is one line on stdout, in one of
//! three forms: `<file>:<line>:<column>: <stage>: <message>`, `<file>: <stage>: <message>` where
//! naga gives no position, and `<file>: cannot read: <reason>`; then one `error:` line sums them up
//! on stderr; a closed stdout is not an error and changes no exit code.

use std::ffi::OsString;
use std::io::{self, Read, Write};

use crate::{Tier, safe_message, validate};

#[cfg(test)]
#[path = "cli_tests.rs"]
mod tests;

/// What the binary's panic hook is: the one the process holds, wrapped by [`quieted`].
pub type Hook = Box<dyn Fn(&std::panic::PanicHookInfo<'_>) + Sync + Send + 'static>;

/// The panic hook of the binary: `default`, silent on naga's thread.
///
/// `default` is the process's own hook. On the thread naga reads a source on, a panic of
/// naga is refused as the file's one line ([`crate::Stage::Panic`]) rather than said again in
/// Rust's lines on stderr; every other panic is said by `default`.
pub fn quieted(default: Hook) -> Hook {
    Box::new(move |info| {
        if std::thread::current().name() != Some(crate::depth::NAGA_THREAD) {
            default(info);
        }
    })
}

/// The usage, which `wgsl-test help` prints on stdout.
pub const USAGE: &str = "usage: wgsl-test <command>

commands:
  validate <file>...  check that each file declares its proof tier (one line of its
                      opening comments: // tier: exact, measured or not-guaranteed)
                      and is a valid WGSL module, as wgpu's naga parses and validates
                      it under naga's default capabilities; each problem is
                      one line on stdout, <file>:<line>:<column>: <stage>: <message>
                      (both from 1, a line ending at each line feed, the column in
                      bytes of UTF-8; <file>: <stage>: <message> without a position,
                      and <file>: cannot read: <reason>)
  help                print this usage
";

/// Why a command did not succeed: its exit code and the one line said on stderr after
/// `error: `.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliError {
    /// 1 when the work failed, 2 for a usage error.
    code: u8,
    /// What went wrong, on one line.
    line: String,
}

impl CliError {
    /// A usage error: `reason`, then where the usage is.
    fn usage(reason: &str) -> Self {
        Self {
            code: 2,
            line: format!(
                "{reason} (see: cargo run --manifest-path \"$(git rev-parse --show-toplevel)/tooling/wgsl/wgsl-test/Cargo.toml\" -- help)"
            ),
        }
    }

    /// The exit code: 1 when the work failed, 2 for a usage error.
    #[must_use]
    pub const fn code(&self) -> u8 {
        self.code
    }

    /// What went wrong, on one line, without the `error: ` the binary writes before it.
    #[must_use]
    pub fn line(&self) -> &str {
        &self.line
    }
}

/// The most bytes of a source read.
///
/// naga's positions are 32-bit offsets, so a longer source is refused before it is held
/// whole. A bound of naga's addressing, not of memory: a source this large is held whole in
/// memory before naga reads it.
pub const MAX_SOURCE_BYTES: u64 = crate::validation::MOST_ADDRESSABLE;

/// Turns the raw command-line arguments (without the program's name) into text.
///
/// # Errors
///
/// Returns a usage error naming the first argument that is not valid UTF-8, rather than
/// reading another file than the one named.
pub fn arguments(raw: Vec<OsString>) -> Result<Vec<String>, CliError> {
    raw.into_iter()
        .enumerate()
        .map(|(position, argument)| {
            argument.into_string().map_err(|_| {
                CliError::usage(&format!(
                    "argument {} is not valid UTF-8",
                    position.saturating_add(1)
                ))
            })
        })
        .collect()
}

/// Opens the file at `path` for reading, so that what it opened is checked by its handle.
///
/// On Unix with `O_NONBLOCK`, so that a pipe no one writes to opens at once, and the command
/// line then asks [`readable`] of what it opened, by its handle, whatever the path named
/// before. Reading a regular file is not changed by the flag.
///
/// On Windows with `FILE_FLAG_BACKUP_SEMANTICS`, without which Windows opens no directory
/// ("Access is denied"), so that a directory opens there as on Unix and is refused the same
/// way, by its handle. The light, default and full checks lint the Windows lines, but only
/// the Windows job runs them, whose failure does not fail the check until roadmap #53 step 5.
/// No mutant of them is built and run, nor is their coverage measured: roadmap #53 step 9 is
/// to do both, or to review each with the test that fails without it.
///
/// # Errors
///
/// Returns why the file cannot be opened.
pub fn opened(path: &str) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    let _reading = options.read(true);
    #[cfg(unix)]
    {
        let _waiting_for_no_writer =
            std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        /// The flag's value in Microsoft's documentation of `CreateFileW`
        /// (<https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew>,
        /// `dwFlagsAndAttributes`), which asks for it "to obtain a handle to a directory".
        /// The usual access checks still apply, but to a process with the backup or restore
        /// privilege enabled, for which the flag overrides them: such a process may then
        /// validate a file its access rights deny it, which is only read.
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        let _opening_a_directory = std::os::windows::fs::OpenOptionsExt::custom_flags(
            &mut options,
            FILE_FLAG_BACKUP_SEMANTICS,
        );
    }
    options.open(path)
}

/// Whether a file, a regular one or not, of `bytes` bytes is one to read, since reading a
/// pipe may wait for ever and a device may never end.
///
/// The command line asks it of the file it opened without waiting ([`opened`]), by its
/// handle, never of its path: a path replaced after a check could make it read another file.
///
/// On Windows a device or a pipe (`NUL`, `CON`, a named pipe) may be taken for a regular file:
/// the standard library's `is_file`, which the command line passes as `regular`, says there
/// only that a handle is no directory and no symbolic link. Not observed yet (roadmap #53
/// step 10).
///
/// # Errors
///
/// Returns why not: no regular file, or more bytes than [`MAX_SOURCE_BYTES`].
pub fn readable(regular: bool, bytes: u64) -> io::Result<()> {
    if !regular {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ))
    } else if bytes > MAX_SOURCE_BYTES {
        Err(too_large(MAX_SOURCE_BYTES))
    } else {
        Ok(())
    }
}

/// The refusal of a source of more than `limit` bytes.
fn too_large(limit: u64) -> io::Error {
    io::Error::new(
        io::ErrorKind::FileTooLarge,
        format!(
            "larger than {limit} bytes, {}",
            crate::validation::UNADDRESSABLE
        ),
    )
}

/// Reads a source from `file`, at most [`MAX_SOURCE_BYTES`] bytes.
///
/// # Errors
///
/// Returns why `file` cannot be read, is not UTF-8, or holds more bytes than naga
/// addresses, refused once one byte past the bound is read, so that no longer source is
/// held whole.
pub fn read_source(file: &mut dyn Read) -> io::Result<String> {
    read_at_most(file, MAX_SOURCE_BYTES)
}

/// Reads `file` whole as UTF-8 when it holds at most `limit` bytes, reading at most one
/// byte past it otherwise.
fn read_at_most(file: &mut dyn Read, limit: u64) -> io::Result<String> {
    let mut bytes = Vec::new();
    let _: usize = file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    // Its size before its text: a bound that cuts a character would make it no UTF-8.
    if u64::try_from(bytes.len()).map_or(true, |read| read > limit) {
        return Err(too_large(limit));
    }
    String::from_utf8(bytes).map_err(|error| {
        let read = error.as_bytes();
        let valid = error.utf8_error().valid_up_to();
        let before = read.get(..valid).unwrap_or_default();
        let line_start = before
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(0, |at| at.saturating_add(1));
        // The lines up to it, the last its own: as many as the pieces a line feed splits.
        let line = before.split(|&byte| byte == b'\n').count();
        let column = valid.saturating_sub(line_start).saturating_add(1);
        let byte = read.get(valid).copied().unwrap_or_default();
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("not UTF-8: byte 0x{byte:02x} at line {line}, column {column}"),
        )
    })
}

/// Writes `line` and a newline to `out`, a closed stdout being no error: what is not
/// shown changes neither the work nor its exit code.
///
/// # Errors
///
/// Returns a failure of the work when `out` refuses the line for any other reason.
fn say(out: &mut dyn Write, line: &str) -> Result<(), CliError> {
    match writeln!(out, "{line}") {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(CliError {
            code: 1,
            line: format!(
                "cannot write to stdout: {}",
                safe_message(&error.to_string())
            ),
        }),
    }
}

/// Runs the command `args` (the arguments after the program's name), reading each file
/// named through `read` and writing on `out`.
///
/// # Errors
///
/// Returns a usage error for an unknown command, a missing file list or an argument after
/// `help`; a failure of the work when a file cannot be read or is not a valid WGSL module
/// (each said on `out` first), or when `out` refuses a line for another reason than being
/// closed.
pub fn run(
    args: &[String],
    read: &mut dyn FnMut(&str) -> io::Result<String>,
    out: &mut dyn Write,
) -> Result<(), CliError> {
    match args {
        [command] if command == "help" => {
            for line in USAGE.lines() {
                say(out, line)?;
            }
            Ok(())
        }
        [command, files @ ..] if command == "validate" => {
            if files.is_empty() {
                return Err(CliError::usage("validate names no file"));
            }
            let mut refused: usize = 0;
            for file in files {
                let problem = match read(file) {
                    Ok(source) => Tier::of(&source)
                        .and_then(|_| validate(&source))
                        .err()
                        .map(|invalid| invalid.of_file(file)),
                    Err(error) => Some(format!(
                        "{}: cannot read: {}",
                        safe_message(file),
                        safe_message(&error.to_string())
                    )),
                };
                if let Some(problem) = problem {
                    refused = refused.saturating_add(1);
                    say(out, &problem)?;
                }
            }
            if refused == 0 {
                Ok(())
            } else {
                Err(CliError {
                    code: 1,
                    line: format!("{refused} of {} file(s) refused, listed above", files.len()),
                })
            }
        }
        [] => Err(CliError::usage("no command")),
        [command, ..] if command == "help" => Err(CliError::usage("help takes no argument")),
        [command, ..] => Err(CliError::usage(&format!(
            "unknown command \"{}\"",
            safe_message(command)
        ))),
    }
}
