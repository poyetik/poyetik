//! `wgsl-test`: validates WGSL files with naga (its usage: `wgsl-test help`).

#![forbid(unsafe_code)]
#![expect(
    clippy::multiple_crate_versions,
    reason = "wgpu's tree holds two versions of syn (zerocopy-derive's beside bytemuck_derive's) \
              and of hashbrown (gpu-allocator's beside naga's), which this crate cannot \
              choose; each pair is a reviewed exception of deny.toml"
)]

use std::process::ExitCode;

use wgsl_test::cli;

/// Runs the requested command on the files it names, relative to the current directory.
///
/// Exit codes: 0 on success, 1 when the work failed, 2 for a usage error; every error is
/// one `error:` line on stderr, a panic of naga included, refused as its file's line (the
/// panic hook, [`cli::quieted`], silent on naga's thread). `wgsl-test help` prints the usage
/// on stdout. A closed stdout is not an error.
fn main() -> ExitCode {
    std::panic::set_hook(cli::quieted(std::panic::take_hook()));
    let mut read = |path: &str| {
        let mut file = cli::opened(path)?;
        let found = file.metadata()?;
        cli::readable(found.is_file(), found.len())?;
        cli::read_source(&mut file)
    };
    let ran = cli::arguments(std::env::args_os().skip(1).collect())
        .and_then(|args| cli::run(&args, &mut read, &mut std::io::stdout()));
    let Err(error) = ran else {
        return ExitCode::SUCCESS;
    };
    // Nothing more can be done if stderr itself is broken: the exit code still tells.
    drop(std::io::Write::write_all(
        &mut std::io::stderr(),
        format!("error: {}\n", error.line()).as_bytes(),
    ));
    ExitCode::from(error.code())
}
