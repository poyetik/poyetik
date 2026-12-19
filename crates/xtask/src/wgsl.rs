//! The WGSL gate: every tracked shader validates with the WGSL proof suite's `wgsl-test`,
//! naga as wgpu runs it, but the invalid fixtures of its tests, each of which must stay
//! refused.

use crate::{
    actions::{list_tracked, read_file},
    runner::{Exit, Failed, Runner},
    steps::{Cmd, Dir, Failure, add_untracked, remedied, safe_message, verdict},
    workspace::ApartWorkspace,
};

#[cfg(test)]
#[path = "wgsl_tests.rs"]
mod tests;

/// This module, by the path the compiler read it from, relative to the workspace's root: it
/// holds the gate's own inputs (its command, [`INVALID_SHADERS`], its tier remedy), so that
/// the light check runs the gate when it changes, as when a shader does.
pub(crate) const GATE_SOURCE: &str = file!();

/// The shaders invalid on purpose, fixtures of `wgsl-test`'s own tests, each with where
/// naga's validator refuses it (`<line>:<column>`).
///
/// They prove that it refuses them. [`wgsl_gate`] requires each to be tracked and refused
/// by the validator at that place, so that the list holds no stale entry, and no fixture
/// turned valid, or refused at another stage or place (a typo turning it into a parse
/// error), passes unseen: each proves that the validation runs, not only the parser.
pub const INVALID_SHADERS: [(&str, &str); 2] = [
    (
        concat!(
            crate::workspace::wgsl_workspace!(),
            "/wgsl-test/tests/fixtures/endless.wgsl"
        ),
        "6:5",
    ),
    (
        concat!(
            crate::workspace::wgsl_workspace!(),
            "/wgsl-test/tests/fixtures/invalid.wgsl"
        ),
        "5:12",
    ),
];

/// The files of the project the WGSL tools hold a copy of, each copy with its original.
///
/// The suite depends on no other part, and its mutants are tested in copies of its own
/// workspace alone, so its tests cannot read the project's files: they read copies, which
/// [`copies_gate`] keeps identical, so that each fact keeps one source.
pub const COPIES: [(&str, &str); 2] = [
    (
        concat!(
            crate::workspace::wgsl_workspace!(),
            "/wgsl-test/tests/data/safe-message-vectors.json"
        ),
        "spec/safe-message-vectors.json",
    ),
    (
        concat!(
            crate::workspace::wgsl_workspace!(),
            "/wgsl-test/tests/data/test-matrix.json"
        ),
        "conformance/test-matrix.json",
    ),
];

/// Checks that each copy of [`COPIES`] holds its original's bytes exactly: `texts` holds
/// the text of each copy and of its original, in the order of [`COPIES`].
///
/// # Errors
///
/// Returns each copy that differs from its original.
pub fn copies_gate(texts: &[(String, String)]) -> Result<(), Failure> {
    let problems = COPIES
        .iter()
        .zip(texts)
        .filter(|(_, (copy, original))| copy != original)
        .map(|((copy, original), _)| {
            format!("{copy} differs from {original}, which it copies: copy {original} over it")
        })
        .collect();
    verdict(
        "every copy the WGSL tools hold identical to the project's file",
        problems,
    )
}

/// Reads each copy of [`COPIES`] and its original, and runs [`copies_gate`].
///
/// # Errors
///
/// Returns why a file cannot be read, and each copy that differs from its original.
pub(crate) fn wgsl_copies(runner: &mut dyn Runner) -> Result<(), Failure> {
    let texts = COPIES
        .iter()
        .map(|(copy, original)| Ok((read_file(runner, copy)?, read_file(runner, original)?)))
        .collect::<Result<Vec<_>, Failure>>()?;
    copies_gate(&texts)
}

/// The command validating `files` with `wgsl-test`, built from the WGSL tools workspace at
/// its locked versions.
#[must_use]
pub fn wgsl_command(files: &[&str]) -> Cmd {
    let mut args = vec!["run"];
    args.extend(ApartWorkspace::Wgsl.manifest_args());
    args.extend([
        "--package",
        "wgsl-test",
        "--locked",
        "--quiet",
        "--",
        "validate",
    ]);
    args.extend(files);
    Cmd::new("cargo", &args, Dir::Root)
}

/// The git pathspec of the WGSL shaders: every tracked `.wgsl` file, which the WGSL gate
/// validates and whose change makes the light check run it.
pub(crate) const SHADERS: &str = "*.wgsl";

/// Checks every tracked WGSL shader (`*.wgsl`).
///
/// The shaders but [`INVALID_SHADERS`] are validated together ([`wgsl_command`]), each
/// problem said on its own line by `wgsl-test`; each of [`INVALID_SHADERS`] is validated
/// alone, and must be refused as `wgsl-test` refuses a shader.
///
/// A refusal exits with code 1 and says one problem line, naming the shader, naga's
/// validator and the place listed. A fixture refused otherwise is said with what
/// `wgsl-test` wrote on stdout, escaped, and the place listed; one `wgsl-test` did not
/// refuse (a usage error, a command that did not start) is said with its failure.
///
/// It sees shaders as files only: a shader written as a Rust string literal is no `.wgsl`
/// file, and escapes it. The project keeps each shader in a file of its crate's `src/`,
/// which a build loads (`include_str!`) and the loaded-files gate requires tracked.
///
/// # Errors
///
/// Returns why the shaders cannot be listed, the failure of the validation of the valid
/// ones, and each invalid fixture untracked, accepted or refused otherwise.
pub fn wgsl_gate(runner: &mut dyn Runner) -> Result<(), Failure> {
    let tracked = list_tracked(runner, &[SHADERS], "the WGSL shaders")?;
    let valid: Vec<&str> = tracked
        .iter()
        .map(String::as_str)
        .filter(|&shader| {
            !INVALID_SHADERS
                .iter()
                .any(|&(invalid, _)| invalid == shader)
        })
        .collect();
    let mut problems = Vec::new();
    if !valid.is_empty()
        && let Err(failure) = runner.run(&wgsl_command(&valid))
    {
        problems.push(failure.to_string());
    }
    for (shader, at) in INVALID_SHADERS {
        if !tracked.iter().any(|path| path == shader) {
            problems.push(remedied(
                &format!("{shader} belongs to INVALID_SHADERS but is not tracked: "),
                &add_untracked(shader),
            ));
            continue;
        }
        let ran = runner.run_for_stdout(&wgsl_command(&[shader]));
        let said = ran.stdout.starts_with(&format!("{shader}:{at}: invalid: "))
            && ran.stdout.lines().count() == 1;
        match ran.ended {
            Err(failure)
                if matches!(
                    failure.failed,
                    Failed::Ended {
                        exit: Exit::Code(1_i32),
                        ..
                    }
                ) =>
            {
                if !said {
                    problems.push(refused_elsewhere(shader, at, &ran.stdout));
                }
            }
            Err(failure) => problems.push(format!(
                "{shader}: wgsl-test did not validate it: {failure}"
            )),
            Ok(()) => problems.push(format!(
                "{shader} belongs to INVALID_SHADERS but is valid: make it invalid at {at} \
                 again, or remove it from INVALID_SHADERS"
            )),
        }
    }
    verdict(
        "every WGSL shader valid, the invalid fixtures refused",
        problems,
    )
}

/// The problem of the invalid fixture `shader`, refused by `wgsl-test` but not as one line
/// of naga's validator at `at`: what `wgsl-test` wrote on `stdout`, quoted and escaped
/// ([`safe_message`]), or that it wrote nothing, then the remedy: for a refusal of its tier,
/// wgsl-test's own, which its line gives for each cause, deferred to rather than restated.
fn refused_elsewhere(shader: &str, at: &str, stdout: &str) -> String {
    let wrote = if stdout.is_empty() {
        "nothing on stdout".to_owned()
    } else {
        format!(
            "\"{}\"",
            safe_message(stdout.strip_suffix('\n').unwrap_or(stdout))
        )
    };
    let remedy = if refused_for_its_tier(shader, stdout) {
        "; fix its tier as wgsl-test's line says, or change its place in INVALID_SHADERS".to_owned()
    } else {
        format!("; make it invalid at {at} again, or change its place in INVALID_SHADERS")
    };
    remedied(
        &format!(
            "{shader}: refused, but not by naga's validator at {at} alone, as INVALID_SHADERS \
             lists it: wgsl-test wrote {wrote}"
        ),
        &remedy,
    )
}

/// Whether `stdout` is one line refusing `shader` for its tier, at a place or not
/// (`<shader>: tier: …`, `<shader>:<line>:<column>: tier: …`): a fixture that declares no tier,
/// or not as written, which naga's validator never reached.
fn refused_for_its_tier(shader: &str, stdout: &str) -> bool {
    let Some(rest) = stdout
        .strip_suffix('\n')
        .filter(|line| !line.contains('\n'))
        .and_then(|line| line.strip_prefix(shader))
        .and_then(|line| line.strip_prefix(':'))
    else {
        return false;
    };
    // Either no place, or `<line>:<column>:`, each a number of digits.
    let number = |text: &str| -> Option<usize> {
        let digits = text.len().saturating_sub(
            text.trim_start_matches(|digit: char| digit.is_ascii_digit())
                .len(),
        );
        (digits > 0).then_some(digits)
    };
    let after_place = number(rest)
        .and_then(|line| rest.get(line..)?.strip_prefix(':'))
        .and_then(|rest| rest.get(number(rest)?..)?.strip_prefix(':'));
    after_place.unwrap_or(rest).starts_with(" tier: ")
}
