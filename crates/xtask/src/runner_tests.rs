//! Tests of how the check runs commands and reads files: the runner, its failures and its real
//! implementation.

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use crate::tests::{fixture, hermetic_git, hermetic_git_command, scratch, system};
use crate::{Cmd, CommandFailure, Dir, Exit, Failed, Ran, Runner, SystemRunner};

#[test]
fn keeps_the_user_s_git_files_from_a_test_s_git() {
    let dir = scratch("user-git-files");
    let repository = dir.join("repository");
    let home = dir.join("home");
    std::fs::create_dir_all(repository.join("x.d")).expect("a directory");
    std::fs::create_dir_all(home.join(".config/git")).expect("the user's git directory");
    std::fs::write(repository.join("x.d/f"), "f\n").expect("a file");
    std::fs::write(home.join(".config/git/ignore"), "*.d\n").expect("the user's ignore file");
    let _init = hermetic_git(&repository, &["init", "--quiet", "--initial-branch=main"]);
    let status = |hermetic: bool| {
        let mut command = hermetic_git_command(
            &repository,
            &["status", "--porcelain", "--untracked-files=all"],
        );
        let _home = command.env("HOME", &home);
        if !hermetic {
            let _user = command.env_remove("XDG_CONFIG_HOME");
        }
        let output = command.output().expect("git runs");
        String::from_utf8(output.stdout).expect("UTF-8")
    };
    assert_eq!(
        status(false),
        "",
        "the user's ignore file, read below HOME without XDG_CONFIG_HOME, hides the file"
    );
    assert_eq!(
        status(true),
        "?? x.d/f\n",
        "a test's git reads no file of the user's"
    );
}

#[test]
fn starts_a_test_runner_s_commands_without_the_machine_s_git_configuration() {
    let runner = system(Path::new(".").to_path_buf());
    let set = |env: &[(&str, &str)]| -> Vec<(OsString, Option<OsString>)> {
        crate::runner::command("cargo", &runner.root, env)
            .get_envs()
            .filter(|(name, _)| {
                [
                    "GIT_CONFIG_NOSYSTEM",
                    "GIT_CONFIG_GLOBAL",
                    "GIT_ATTR_NOSYSTEM",
                    "XDG_CONFIG_HOME",
                ]
                .iter()
                .any(|hermetic| name == hermetic)
            })
            .map(|(name, value)| (name.to_owned(), value.map(OsString::from)))
            .collect()
    };
    let hermetic = set(runner.env);
    for (name, value) in [
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_ATTR_NOSYSTEM", "1"),
        ("XDG_CONFIG_HOME", "/dev/null"),
    ] {
        assert!(
            hermetic.contains(&(OsString::from(name), Some(OsString::from(value)))),
            "{name}={value}: {hermetic:?}"
        );
    }
    assert_eq!(
        set(&[]),
        Vec::new(),
        "the checks' runner keeps the user's configuration"
    );
}

/// A `PATH` of a program directory below the runner's root, before the system's shell.
static PROGRAMS_BELOW: [(&str, &str); 1] = [("PATH", "programs:/usr/bin:/bin")];

#[test]
fn finds_npm_s_global_configuration_by_the_node_that_runs() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = scratch("node-program");
    for directory in ["programs", "installed/bin", "installed/etc"] {
        std::fs::create_dir_all(dir.join(directory)).expect("a directory");
    }
    let global = dir.join("installed/etc/npmrc");
    std::fs::write(&global, "audit=false\n").expect("a global npmrc");
    let shim = dir.join("programs/node");
    let mut runner = SystemRunner {
        root: dir.path(),
        env: &PROGRAMS_BELOW,
        jobs: Ok(None),
    };
    for (said, found) in [
        (
            format!(
                "[ \"$*\" = '-p process.execPath' ] && echo '{}'",
                dir.join("installed/bin/node").display()
            ),
            true,
        ),
        ("exit 1".to_owned(), false),
    ] {
        std::fs::write(&shim, format!("#!/bin/sh\n{said}\n")).expect("a shim of Node.js");
        std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).expect("a program");
        assert_eq!(
            runner
                .environment()
                .node_configs
                .contains(&global.display().to_string()),
            found,
            "{said}"
        );
    }
}

#[test]
fn leads_the_library_paths_into_the_target_directory_and_the_toolchain_it_resolves() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = scratch("library-roots");
    for directory in ["programs", "target", "shared-target", "toolchain/lib"] {
        std::fs::create_dir_all(dir.join(directory)).expect("a directory");
    }
    let shim = dir.join("programs/rustc");
    let mut runner = SystemRunner {
        root: dir.path(),
        env: &PROGRAMS_BELOW,
        jobs: Ok(None),
    };
    let resolved = |below: &str| std::fs::canonicalize(dir.join(below)).expect("resolved");
    let fallbacks = |home: &str| {
        vec![
            PathBuf::from(home).join("lib"),
            PathBuf::from("/usr/local/lib"),
            PathBuf::from("/usr/lib"),
        ]
    };
    // The toolchain rustc names, through `..`, resolved; the repository's target.
    let named = format!("{}/toolchain/lib/..", dir.display());
    std::fs::write(
        &shim,
        format!("#!/bin/sh\n[ \"$*\" = '--print sysroot' ] && echo '{named}'\n"),
    )
    .expect("a shim of rustc");
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).expect("a program");
    let home = |name: &str| (name == "HOME").then(|| "/home/someone".into());
    assert_eq!(
        runner.library_roots(&dir.path(), &home),
        crate::LibraryRoots {
            under: vec![resolved("target"), resolved("toolchain")],
            cargo_fallbacks: fallbacks("/home/someone"),
        }
    );
    // `CARGO_TARGET_DIR` in place of the repository's (empty, it is unset); a rustc that does
    // not answer, and a target that does not exist, lead nowhere; no home, no `$HOME/lib`.
    std::fs::write(&shim, "#!/bin/sh\nexit 1\n").expect("a failing rustc");
    let shared = dir.join("shared-target").display().to_string();
    let moved = |name: &str| (name == "CARGO_TARGET_DIR").then(|| shared.clone().into());
    assert_eq!(
        runner.library_roots(&dir.path(), &moved),
        crate::LibraryRoots {
            under: vec![resolved("shared-target")],
            cargo_fallbacks: vec![PathBuf::from("/usr/local/lib"), PathBuf::from("/usr/lib")],
        }
    );
    // A home that gives no `$HOME/lib`: empty (cargo appends none either) or relative (each
    // program would resolve it in its own working directory).
    for given in ["", ".", "home/someone"] {
        let homed = |name: &str| (name == "HOME").then(|| OsString::from(given));
        assert_eq!(
            runner.library_roots(&dir.path(), &homed).cargo_fallbacks,
            vec![PathBuf::from("/usr/local/lib"), PathBuf::from("/usr/lib")],
            "{given:?}"
        );
    }
    let empty = |name: &str| (name == "CARGO_TARGET_DIR").then(OsString::new);
    assert_eq!(
        runner.library_roots(&dir.path(), &empty).under,
        vec![resolved("target")]
    );
    let missing = |name: &str| (name == "CARGO_TARGET_DIR").then(|| "/no/such/target".into());
    assert_eq!(
        runner.library_roots(&dir.path(), &missing).under,
        Vec::<PathBuf>::new()
    );
}

#[test]
fn starts_git_without_the_variables_that_change_its_pathspecs_and_its_diffs() {
    let git = crate::runner::command("git", Path::new("."), &[]);
    for variable in [
        "GIT_LITERAL_PATHSPECS",
        "GIT_GLOB_PATHSPECS",
        "GIT_NOGLOB_PATHSPECS",
        "GIT_ICASE_PATHSPECS",
        "GIT_DIFF_OPTS",
    ] {
        assert!(
            git.get_envs()
                .any(|(name, value)| name == variable && value.is_none()),
            "{variable}"
        );
    }
}

#[test]
fn the_system_clock_advances_across_a_command() {
    let mut runner = system(fixture("coverage-locality"));
    let before = runner.clock();
    let _version = runner
        .capture(&Cmd::new("git", &["--version"], Dir::Root))
        .expect("git answers");
    let after = runner.clock();
    assert!(
        after > before,
        "starting a process takes time: {before:?}, then {after:?}"
    );
}

#[test]
fn system_runner_runs_commands_and_reads_files() {
    let mut runner = system(fixture("coverage-locality"));
    let missing = Cmd {
        program: "no-such-program-xyz",
        args: vec![],
        dir: Dir::Root,
        env: Vec::new(),
        sizing: crate::Sizing::Plain,
    };
    assert_eq!(
        runner.run(&missing).map_err(|failure| format!(
            "{} {}",
            matches!(failure.failed, Failed::NotStarted(_)),
            failure
        )),
        Err(
            "true cannot run `no-such-program-xyz`: No such file or directory (os error 2)"
                .to_owned()
        ),
        "a program that cannot start"
    );
    // Commands that print nothing, so that the checks' output holds no line of a test.
    #[cfg(unix)]
    {
        let shell = |script: &str| Cmd {
            program: "sh",
            args: vec!["-c".to_owned(), script.to_owned()],
            dir: Dir::Root,
            env: Vec::new(),
            sizing: crate::Sizing::Plain,
        };
        assert_eq!(runner.run(&shell("true")), Ok(()), "a successful command");
        assert_eq!(
            runner
                .run(&shell("exit 101"))
                .map_err(|failure| failure.failed),
            Err(Failed::Ended {
                exit: Exit::Code(101_i32),
                reason: None
            }),
            "a failing command and its code, its error output left on the terminal"
        );
        let killed = Cmd {
            program: "sh",
            args: vec!["-c".to_owned(), "kill -9 $$".to_owned()],
            dir: Dir::Root,
            env: Vec::new(),
            sizing: crate::Sizing::Plain,
        };
        assert_eq!(
            runner.run(&killed).map_err(|failure| failure.to_string()),
            Err("`sh -c kill -9 $$` was stopped by signal 9 (SIGKILL)".to_owned()),
            "a command a signal stopped, named"
        );
    }
    assert!(
        runner
            .read("Cargo.toml")
            .is_ok_and(|text| text.contains("[workspace]")),
        "reads below the root"
    );
    assert_eq!(
        runner
            .read("no-such-file")
            .map_err(|failure| failure.to_string()),
        Err("No such file or directory (os error 2)".to_owned()),
        "missing file"
    );
}

#[test]
fn system_runner_writes_files_and_counts_threads() {
    let root = scratch("write");
    let mut runner = system(root.path());
    assert!(runner.write("a/b/c.diff", "text\n").is_ok(), "written");
    assert_eq!(
        std::fs::read_to_string(root.join("a/b/c.diff")).expect("readable"),
        "text\n",
        "its directory created"
    );
    assert!(runner.write("a/b/c.diff", "new\n").is_ok(), "rewritten");
    assert_eq!(
        std::fs::read_to_string(root.join("a/b/c.diff")).expect("readable"),
        "new\n",
        "replaced"
    );
    assert_eq!(
        runner
            .write("a/b/c.diff/d", "")
            .map_err(|failure| failure.to_string()),
        Err("File exists (os error 17)".to_owned()),
        "cannot create a directory where a file is"
    );
    assert_eq!(
        runner
            .write("a/b", "")
            .map_err(|failure| failure.to_string()),
        Err("Is a directory (os error 21)".to_owned()),
        "cannot write a directory"
    );
    // Bytes that are no UTF-8 text, which `read` refuses, read whole, below the root.
    std::fs::write(root.join("a/module.wasm"), [0, 0xff, b'a', 0x80]).expect("writable");
    assert_eq!(
        runner.read_bytes("a/module.wasm").ok(),
        Some(vec![0, 0xff, b'a', 0x80])
    );
    assert_eq!(
        runner
            .read("a/module.wasm")
            .map_err(|failure| failure.to_string()),
        Err("stream did not contain valid UTF-8".to_owned()),
        "no text"
    );
    assert_eq!(
        runner
            .read_bytes("a/no-such-file")
            .map_err(|failure| failure.to_string()),
        Err("No such file or directory (os error 2)".to_owned()),
        "missing file, as bytes"
    );
    assert_eq!(
        runner.parallelism(),
        std::thread::available_parallelism().expect("known here"),
        "the machine's"
    );
}

#[test]
fn system_runner_empties_fresh_directories() {
    let root = scratch("fresh");
    let mut runner = system(root.path());
    assert!(runner.fresh_dir("out/wav").is_ok(), "created when missing");
    std::fs::write(root.join("out/wav/stale.wav"), b"old").expect("stale file");
    assert!(runner.fresh_dir("out/wav").is_ok(), "emptied when present");
    assert_eq!(
        std::fs::read_dir(root.join("out/wav"))
            .expect("still a directory")
            .count(),
        0,
        "the stale file is gone"
    );
    std::fs::write(root.join("file"), b"").expect("a plain file");
    assert_eq!(
        runner
            .fresh_dir("file/below")
            .map_err(|failure| failure.to_string()),
        Err("Not a directory (os error 20)".to_owned()),
        "cannot create under a file"
    );
    // A path that exists but cannot be emptied as a directory (a file): emptying it fails
    // with the reason of the removal, not of the creation that would follow (the file is
    // already there), and with no permission bit involved, so that it fails for root too.
    std::fs::write(root.join("plain"), b"kept").expect("a plain file");
    assert_eq!(
        runner.fresh_dir("plain").map_err(|error| error.kind()),
        Err(io::ErrorKind::NotADirectory),
        "a path that cannot be emptied is an error, said by its removal"
    );
    assert_eq!(
        std::fs::read(root.join("plain")).expect("still there"),
        b"kept",
        "and is left as it was"
    );
}

#[test]
fn system_runner_lists_the_tracked_typescript_files() {
    // A repository of its own: the tests also run from copies without git history.
    let root = scratch("git");
    std::fs::create_dir_all(root.join("src")).expect("temporary repository");
    for (file, text) in [
        ("src/a.ts", "a"),
        ("src/b.tsx", "b"),
        ("src/c.js", "c"),
        ("d.ts", "d"),
        ("src/naïve.ts", "n"),
        ("src/gone e.ts", "g"),
    ] {
        std::fs::write(root.join(file), text).expect("source file");
    }
    std::fs::write(root.join("untracked.ts"), "u").expect("untracked file");
    let _init = hermetic_git(&root, &["init", "--quiet"]);
    let _add = hermetic_git(&root, &["add", "src", "d.ts"]);
    std::fs::remove_file(root.join("src/gone e.ts")).expect("deleted, not staged");
    let files = system(root.path()).tracked(&["*.ts", "*.tsx"]);
    assert_eq!(
        files.expect("git lists the files"),
        vec![
            "d.ts".to_owned(),
            "src/a.ts".to_owned(),
            "src/b.tsx".to_owned(),
            "src/naïve.ts".to_owned()
        ],
        "tracked TypeScript only, a name out of ASCII as it is (git quotes it by default), \
         none deleted from the work tree"
    );
    let outside = scratch("no-git");
    let error = system(outside.path()).tracked(&["*.ts", "*.tsx"]);
    assert!(
        error.is_err_and(|failure| failure
            .to_string()
            .contains("exited with code 128: fatal: not a git repository")),
        "not a repository, in git's words"
    );
}

#[test]
fn runs_a_real_command_for_its_stdout_and_its_stderr() {
    let mut runner = system(fixture("coverage-locality"));
    let shown = |ran: Ran| {
        (
            ran.stdout,
            ran.stderr,
            ran.ended.map_err(|failure| failure.to_string()),
        )
    };
    let script = "echo result; echo 'note: first' >&2; echo 'error: why' >&2; exit 2";
    assert_eq!(
        shown(runner.run_for_stdout(&Cmd::new("sh", &["-c", script], Dir::Root))),
        (
            "result\n".to_owned(),
            "note: first\nerror: why\n".to_owned(),
            Err(format!("`sh -c {script}` exited with code 2: error: why"))
        ),
        "both streams kept, the reason of the failure from its stderr"
    );
    assert_eq!(
        shown(runner.run_for_stdout(&Cmd::new("sh", &["-c", "exit 3"], Dir::Root))),
        (
            String::new(),
            String::new(),
            Err("`sh -c exit 3` exited with code 3".to_owned())
        ),
        "a failure that says nothing"
    );
    assert_eq!(
        shown(runner.run_for_stdout(&Cmd::new("sh", &["-c", "printf '\\377' >&2"], Dir::Root))),
        (String::new(), "\u{fffd}".to_owned(), Ok(())),
        "a stderr that is not text, replaced"
    );
    let missing = runner.run_for_stdout(&Cmd::new("no-such-program-xtask", &[], Dir::Root));
    assert_eq!(
        shown(missing),
        (
            String::new(),
            String::new(),
            Err(
                "cannot run `no-such-program-xtask`: No such file or directory (os error 2)"
                    .to_owned()
            )
        ),
        "a program that does not start"
    );
    assert_eq!(
        shown(runner.run_for_stdout(&Cmd::new(
            "sh",
            &["-c", "printf '\\377'; echo 'error: kept' >&2"],
            Dir::Root
        ))),
        (
            String::new(),
            "error: kept\n".to_owned(),
            Err("`sh -c printf '\\377'; echo 'error: kept' >&2` wrote output that is not UTF-8 text"
                .to_owned())
        ),
        "stdout that is not text"
    );
    let failed = "printf '\\377'; echo 'error: why' >&2; exit 4";
    assert_eq!(
        shown(runner.run_for_stdout(&Cmd::new("sh", &["-c", failed], Dir::Root))),
        (
            "\u{fffd}".to_owned(),
            "error: why\n".to_owned(),
            Err(format!("`sh -c {failed}` exited with code 4: error: why"))
        ),
        "a failure that wrote output that is not text: its exit, its stdout replaced"
    );
}

#[test]
fn system_runner_captures_output_and_failures() {
    let mut runner = system(fixture("coverage-locality"));
    let echo = Cmd {
        program: "cargo",
        args: vec!["--version".to_owned()],
        dir: Dir::Root,
        env: Vec::new(),
        sizing: crate::Sizing::Plain,
    };
    assert!(
        runner
            .capture(&echo)
            .is_ok_and(|out| out.starts_with("cargo ")),
        "stdout captured"
    );
    let failing = Cmd {
        program: "cargo",
        args: vec!["no-such-command".to_owned()],
        dir: Dir::Root,
        env: Vec::new(),
        sizing: crate::Sizing::Plain,
    };
    assert_eq!(
        runner.capture(&failing).map_err(|failure| failure.to_string()),
        Err("`cargo no-such-command` exited with code 101: error: no such command: `no-such-command`".to_owned()),
        "a failing command, its code and its own reason"
    );
    let unknown = Cmd {
        program: "git",
        args: vec!["log".to_owned(), "deadbeefdeadbeef..HEAD".to_owned()],
        dir: Dir::Root,
        env: Vec::new(),
        sizing: crate::Sizing::Plain,
    };
    assert!(
        runner.capture(&unknown).is_err_and(|failure| {
            let text = failure.to_string();
            text.starts_with("`git log deadbeefdeadbeef..HEAD` exited with code 128: fatal: ")
                && text.matches("git log").count() == 1
        }),
        "git's own reason, the command named once"
    );
    let missing = Cmd {
        program: "no-such-program-xyz",
        args: vec![],
        dir: Dir::Root,
        env: Vec::new(),
        sizing: crate::Sizing::Plain,
    };
    assert_eq!(
        runner.capture(&missing).map_err(|failure| format!(
            "{} {}",
            matches!(failure.failed, Failed::NotStarted(_)),
            failure
        )),
        Err(
            "true cannot run `no-such-program-xyz`: No such file or directory (os error 2)"
                .to_owned()
        ),
        "a program that cannot start"
    );
    let binary = Cmd {
        program: "printf",
        args: vec!["\\377".to_owned()],
        dir: Dir::Root,
        env: Vec::new(),
        sizing: crate::Sizing::Plain,
    };
    assert_eq!(
        runner
            .capture(&binary)
            .map_err(|failure| failure.to_string()),
        Err("`printf \\377` wrote output that is not UTF-8 text".to_owned()),
        "output that is not text"
    );
}

#[test]
fn explains_why_a_command_failed() {
    let reason = |stderr: &str| crate::error_reason(stderr.as_bytes());
    assert_eq!(
        reason(
            "error: no such command: `mutants`\n\nhelp: view all installed commands with `cargo --list`\n"
        ),
        Some("error: no such command: `mutants`".to_owned()),
        "cargo: the error, not the help after it"
    );
    assert_eq!(
        reason(
            "info: syncing channel updates for 'nightly-2026-11-01'\nerror: toolchain 'nightly-2026-11-01' is not installed\n"
        ),
        Some("error: toolchain 'nightly-2026-11-01' is not installed".to_owned()),
        "rustup: the error, not the information before it"
    );
    assert_eq!(
        reason(
            "\n  fatal: ambiguous argument 'x..HEAD': unknown revision\nUse '--' to separate paths\n"
        ),
        Some("fatal: ambiguous argument 'x..HEAD': unknown revision".to_owned()),
        "git: the fatal line, trimmed"
    );
    assert_eq!(
        reason("\nsomething went wrong\nthen more\n"),
        Some("something went wrong".to_owned()),
        "otherwise the first line said"
    );
    assert_eq!(reason(" \n\n"), None, "nothing said");
    let failure = |exit: Exit, said: Option<&str>| {
        CommandFailure {
            line: "x y".to_owned(),
            failed: Failed::Ended {
                exit,
                reason: said.map(str::to_owned),
            },
        }
        .to_string()
    };
    for exit in [
        Exit::Code(3_i32),
        Exit::Signal(11_i32),
        Exit::Signal(64_i32),
    ] {
        crate::tests::stops_at_a_refused_write(&CommandFailure {
            line: "x y".to_owned(),
            failed: Failed::Ended {
                exit,
                reason: Some("said".to_owned()),
            },
        });
    }
    assert_eq!(
        failure(Exit::Signal(11_i32), Some("core dumped")),
        "`x y` was stopped by signal 11 (SIGSEGV): core dumped",
        "a named signal and a reason"
    );
    assert_eq!(
        failure(Exit::Signal(31_i32), None),
        "`x y` was stopped by signal 31",
        "a signal without a portable name"
    );
    assert_eq!(
        failure(Exit::Code(2_i32), None),
        "`x y` exited with code 2",
        "a code alone"
    );
}

#[test]
fn starts_commands_with_no_input_and_git_untranslated() {
    let locale = |program: &str| {
        crate::runner::command(program, Path::new("."), &[])
            .get_envs()
            .find(|(name, _)| *name == "LC_ALL")
            .map(|(_, value)| value.map(OsString::from))
    };
    assert_eq!(
        locale("git"),
        Some(Some(OsString::from("C"))),
        "git's messages in English, which error_reason reads"
    );
    assert_eq!(locale("cargo"), None, "the other commands keep the locale");
    let mut runner = system(fixture("coverage-locality"));
    let reads = Cmd::new(
        "sh",
        &["-c", "if read line; then echo read; else echo none; fi"],
        Dir::Root,
    );
    assert_eq!(
        runner.capture(&reads),
        Ok("none\n".to_owned()),
        "a command waiting for input finds none, instead of blocking"
    );
    let terminal = Cmd::new("sh", &["-c", "test ! -t 0"], Dir::Root);
    assert_eq!(
        runner.run(&terminal),
        Ok(()),
        "a command run, its output on the terminal, does not read the terminal"
    );
}

#[test]
fn gives_a_command_its_own_variables_alone() {
    let mut runner = system(fixture("coverage-locality"));
    let shown = Cmd::new(
        "sh",
        &["-c", "printf '%s' \"${POYETIK_PROBE-unset}\""],
        Dir::Root,
    );
    let set = shown
        .clone()
        .with_env("POYETIK_PROBE", "one".to_owned())
        .with_env("POYETIK_OTHER", "two".to_owned());
    assert_eq!(
        set.line(),
        "POYETIK_PROBE=one POYETIK_OTHER=two sh -c printf '%s' \"${POYETIK_PROBE-unset}\"",
        "its variables shown before the program, in order"
    );
    assert_eq!(runner.capture(&set), Ok("one".to_owned()), "captured: set");
    assert_eq!(
        runner.capture(&shown),
        Ok("unset".to_owned()),
        "for that command alone"
    );
    let ran = runner.run_for_stdout(&set);
    assert_eq!(
        (ran.stdout.as_str(), ran.ended.is_ok()),
        ("one", true),
        "run for its output: set"
    );
    let failing = Cmd::new("sh", &["-c", "test \"$POYETIK_PROBE\" = one"], Dir::Root);
    assert_eq!(
        runner.run(&failing).map_err(|failure| failure.to_string()),
        Err("`sh -c test \"$POYETIK_PROBE\" = one` exited with code 1".to_owned()),
        "run: unset, it fails"
    );
    assert_eq!(
        runner.run(&failing.with_env("POYETIK_PROBE", "one".to_owned())),
        Ok(()),
        "run: set"
    );
}

/// A value of each setting of [`crate::NEUTRAL_GIT_CONFIG`] that changes what git prints,
/// as a user's configuration may hold it.
const HOSTILE_GIT_CONFIG: [(&str, &str); 45] = [
    ("grep.lineNumber", "true"),
    ("grep.column", "true"),
    ("grep.fullName", "true"),
    ("grep.extendedRegexp", "true"),
    ("grep.patternType", "perl"),
    ("color.ui", "always"),
    ("color.diff", "always"),
    ("color.status", "always"),
    ("color.branch", "always"),
    ("color.grep", "always"),
    ("color.showBranch", "always"),
    ("color.interactive", "always"),
    ("diff.colorMoved", "zebra"),
    ("log.decorate", "full"),
    ("log.date", "iso"),
    ("log.mailmap", "false"),
    ("format.pretty", "oneline"),
    ("status.short", "true"),
    ("status.branch", "true"),
    ("log.showSignature", "true"),
    ("log.abbrevCommit", "true"),
    ("log.follow", "true"),
    ("log.showRoot", "false"),
    ("diff.noprefix", "true"),
    ("diff.mnemonicPrefix", "true"),
    ("diff.suppressBlankEmpty", "true"),
    ("diff.relative", "true"),
    ("diff.renames", "copies"),
    ("diff.context", "0"),
    ("diff.interHunkContext", "9"),
    ("diff.algorithm", "histogram"),
    ("diff.indentHeuristic", "false"),
    ("core.quotePath", "false"),
    ("status.showUntrackedFiles", "no"),
    ("status.relativePaths", "false"),
    // Finding H11-1 of the fifth deep review of visual block 2 (#34): a user's attributes
    // marking Markdown binary turned the breaking log of the changelog into one line, which
    // the bang gate passed, and the release search's words into `Binary file … matches`.
    ("core.attributesFile", HOSTILE_ATTRIBUTES),
    // Findings H1-3, H11-4 and H17-9 of the fifth deep review of visual block 2 (#34): a log
    // printed in another encoding (the history gate's own format), abbreviated hashes, a
    // long status's comment marks and hints, and the prefixes of newer gits.
    ("i18n.logOutputEncoding", "ISO-8859-1"),
    ("core.abbrev", "12"),
    ("status.displayCommentPrefix", "true"),
    ("status.aheadBehind", "false"),
    ("advice.statusHints", "false"),
    ("color.advice", "always"),
    ("diff.srcPrefix", "x/"),
    ("diff.dstPrefix", "y/"),
    // Finding MJ-1 of the seventh deep review of visual block 2 (#34): git 2.54 compares the
    // long status with the push branch too.
    ("status.compareBranches", "@{push}"),
];

/// The user's attributes file of [`HOSTILE_GIT_CONFIG`], relative to the repository's root
/// where the reads run, in git's own directory, so that no read lists it: Markdown binary.
const HOSTILE_ATTRIBUTES: &str = ".git/hostile-attributes";

#[test]
fn reads_git_whatever_the_user_s_configuration() {
    assert_eq!(
        HOSTILE_GIT_CONFIG.map(|(key, _)| key),
        crate::NEUTRAL_GIT_CONFIG.map(|(key, _)| key),
        "a hostile value for every setting neutralized, in its order"
    );
    let dir = scratch("neutral-git");
    std::fs::create_dir_all(dir.join("sub")).expect("a directory");
    std::fs::write(dir.join("sub/a.rs"), "fn Foo() {}\n\n\nx\n").expect("a file");
    std::fs::write(dir.join("sub/a.md"), "Foo\n").expect("a Markdown file");
    let _init = hermetic_git(&dir, &["init", "--quiet", "--initial-branch=main"]);
    let _add = hermetic_git(&dir, &["add", "."]);
    let _first = hermetic_git(&dir, &["commit", "--quiet", "-m", "first"]);
    std::fs::write(dir.join("sub/a.rs"), "fn Foo() {}\n\n\ny\n").expect("a change");
    std::fs::write(dir.join("sub/a.md"), "Foo, changed\n").expect("a Markdown change");
    std::fs::write(dir.join("sub/é.rs"), "z\n").expect("a file named in UTF-8");
    let _second = hermetic_git(&dir, &["commit", "--quiet", "-am", "second, café ×"]);
    std::fs::write(dir.join("new.rs"), "n\n").expect("an untracked file");
    // Each read in git's plainest form, none of the options xtask's own reads add.
    let reads: [&[&str]; 11] = [
        &["grep", "-h", "--only-matching", "-e", "Foo", "HEAD", "--"],
        &["log", "--format=%H %s", "HEAD"],
        &["log", "--patch", "--format=%H", "HEAD"],
        &["log", "HEAD"],
        &["show", "HEAD"],
        &["diff", "HEAD~1", "HEAD"],
        &["status", "--short", "--untracked-files"],
        &["status"],
        &["branch"],
        &["grep", "-n", "-e", "Foo", "HEAD", "--"],
        &["ls-files", "--others", "--cached"],
    ];
    let read_all = || -> Vec<String> {
        let mut runner = system(dir.path());
        reads
            .iter()
            .map(|args| {
                runner
                    .capture(&Cmd::new("git", args, Dir::Root))
                    .expect("git reads")
            })
            .collect()
    };
    let plain = read_all();
    let raw_grep = hermetic_git(&dir, reads[0]);
    // Finding F11-1 of the fourth deep review of visual block 2 (#34): `color.ui` alone left
    // `color.diff=always` coloring a diff, and `log.decorate` and `format.pretty` changed a
    // log read without its own format.
    let raw_log = hermetic_git(&dir, reads[3]);
    let raw_diff = hermetic_git(&dir, reads[5]);
    // The log's encoding last, after the raw reads below, which read UTF-8.
    let (encoding, others): (Vec<_>, Vec<_>) = HOSTILE_GIT_CONFIG
        .into_iter()
        .partition(|(key, _)| *key == "i18n.logOutputEncoding");
    for (key, value) in others {
        let _set = hermetic_git(&dir, &["config", key, value]);
    }
    std::fs::write(dir.join(HOSTILE_ATTRIBUTES), "*.md binary\n").expect("the attributes");
    assert_ne!(
        hermetic_git(&dir, reads[0]),
        raw_grep,
        "the hostile configuration changes what git prints without xtask's settings"
    );
    assert_ne!(
        hermetic_git(&dir, reads[3]),
        raw_log,
        "a log without a format"
    );
    assert_ne!(hermetic_git(&dir, reads[5]), raw_diff, "a diff colored");
    assert!(
        hermetic_git(&dir, reads[2]).contains("Binary files "),
        "Markdown binary"
    );
    for (key, value) in encoding {
        let _set = hermetic_git(&dir, &["config", key, value]);
    }
    let mut latin = hermetic_git_command(&dir, &["log", "-1", "--format=%s"]);
    assert_eq!(
        String::from_utf8(latin.output().expect("git runs").stdout)
            .map_err(|error| error.to_string()),
        Err("invalid utf-8 sequence of 1 bytes from index 11".to_owned()),
        "a message printed in ISO-8859-1"
    );
    assert_eq!(
        read_all(),
        plain,
        "every read as with no configuration of the user's"
    );
}

/// Whether `key` is a setting of a family of [`crate::GIT_OUTPUT_FAMILIES`]: a name of one
/// of its prefixes with no slot nor subsection, or the family's own name, in any case, as
/// git reads names.
fn of_a_family(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    crate::GIT_OUTPUT_FAMILIES.iter().any(|family| {
        key.strip_prefix(&family.to_ascii_lowercase())
            .is_some_and(|rest| {
                family.ends_with('.') && !rest.contains(['.', '<']) || rest.is_empty()
            })
    })
}

/// How many rows of [`crate::NEUTRAL_GIT_CONFIG`] and [`crate::GIT_KEYS_NO_GATE_READS`]
/// name `key`, compared ASCII-case-insensitively, as git compares the names of settings.
fn rows_naming(key: &str) -> usize {
    crate::NEUTRAL_GIT_CONFIG
        .iter()
        .chain(&crate::GIT_KEYS_NO_GATE_READS)
        .filter(|(row, _)| row.eq_ignore_ascii_case(key))
        .count()
}

/// The settings of a family that `listed` (one per line, as `git help --config` prints
/// them) holds and neither table classes.
fn unclassed(listed: &str) -> Vec<&str> {
    listed
        .lines()
        .filter(|key| of_a_family(key))
        .filter(|key| rows_naming(key) == 0)
        .collect()
}

#[test]
fn classes_a_setting_in_any_case_as_git_does() {
    // Finding MJ-1 of the seventh deep review of visual block 2 (#34): git 2.45 lists
    // `diff.noPrefix` where 2.39 listed `diff.noprefix`, and git reads both as one name.
    let listed = "diff.noPrefix\nCOLOR.UI\nlog.graphIndent\nlog.unknownProbe\ncore.abbrev\n";
    assert_eq!(unclassed(listed), ["log.unknownProbe"]);
}

#[test]
fn classes_every_output_setting_git_lists() {
    // Findings H1-3, H11-4 and H17-9 of the fifth deep review of visual block 2 (#34): the
    // neutral settings missed some the claimed reads show. Every setting of the families
    // that change git's output, as this machine's git lists them, is neutralized or
    // reviewed as changing no read of a gate.
    let dir = scratch("git-settings");
    let listed = hermetic_git(&dir, &["help", "--config"]);
    assert_eq!(
        unclassed(&listed),
        Vec::<&str>::new(),
        "every listed setting classed"
    );
    // What git lists is read, its families found in it: keys every git since 2.30 lists, and a
    // floor under the 70 of git 2.39.2, which this was written with.
    for key in ["color.ui", "log.date", "diff.noprefix"] {
        assert!(of_a_family(key), "{key}");
        assert!(
            listed.lines().any(|line| line.eq_ignore_ascii_case(key)),
            "{key} listed"
        );
    }
    // Git 2.48 and 2.49 list no backticked name of their documentation, `diff.*` among them
    // (git's generator, fixed in 2.50 by e1b81f54d): neither passes this floor.
    assert!(
        listed.lines().filter(|key| of_a_family(key)).count() > 60,
        "the families hold the settings git lists"
    );
    for (key, reason) in crate::GIT_KEYS_NO_GATE_READS {
        assert!(of_a_family(key) && rows_naming(key) == 1, "{key}");
        assert!(!reason.is_empty(), "{key}");
    }
    for (key, _) in crate::NEUTRAL_GIT_CONFIG {
        assert!(of_a_family(key), "{key}: a neutral setting of a family");
        assert_eq!(rows_naming(key), 1, "{key}: one row");
    }
    assert!(
        !of_a_family("color.diff.meta"),
        "a color's slot is no setting of its own"
    );
    assert!(
        !of_a_family("diff.<driver>.binary"),
        "a driver's setting neither"
    );
    assert!(
        !of_a_family("core.abbreviation"),
        "a name only, never its prefix"
    );
}

#[test]
fn ignores_the_user_s_git_configuration() {
    // Finding H11-3 of the fifth deep review of visual block 2 (#34): `GIT_CONFIG_GLOBAL`,
    // which keeps the tests from the user's configuration, needs git 2.32; an older git
    // ignores it silently. The git that runs is asked for a setting of a user's
    // configuration it must not read.
    let home = scratch("git-home");
    std::fs::write(home.join(".gitconfig"), "[poyetik]\n\tprobe = user\n").expect("a config");
    let probe = |hermetic: bool| {
        let mut git = hermetic_git_command(&home, &["config", "--get", "poyetik.probe"]);
        let _home = git.env("HOME", home.path());
        if !hermetic {
            let _user = git
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("GIT_CONFIG_GLOBAL");
        }
        String::from_utf8(git.output().expect("git runs").stdout).expect("UTF-8")
    };
    assert_eq!(
        probe(false),
        "user\n",
        "the user's file, read without the variables"
    );
    assert_eq!(probe(true), "", "none read under them");
}

#[test]
fn system_runner_hashes_files_with_sha256() {
    // FIPS 180-4's examples: the empty message and "abc".
    let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(crate::runner::sha256_hex(b""), empty, "the empty message");
    assert_eq!(crate::runner::sha256_hex(b"abc"), abc, "abc");
    let root = scratch("sha256");
    let mut runner = system(root.path());
    std::fs::write(root.join("abc.txt"), b"abc").expect("a file");
    assert_eq!(
        runner.sha256("abc.txt").ok(),
        Some(abc.to_owned()),
        "a file"
    );
    assert_eq!(
        runner.sha256("missing.txt").map_err(|error| error.kind()),
        Err(io::ErrorKind::NotFound),
        "no file"
    );
}

#[test]
fn system_runner_walks_regular_files_and_refuses_links() {
    let root = scratch("walk");
    let mut runner = system(root.path());
    std::fs::create_dir_all(root.join("tree/a/deep")).expect("directories");
    std::fs::create_dir_all(root.join("tree/empty")).expect("an empty directory");
    for file in ["tree/c.txt", "tree/a/b.txt", "tree/a/deep/z.txt"] {
        std::fs::write(root.join(file), b"").expect("a file");
    }
    assert_eq!(
        runner.files_below("tree").ok(),
        Some(vec![
            "a/b.txt".to_owned(),
            "a/deep/z.txt".to_owned(),
            "c.txt".to_owned()
        ]),
        "every regular file, relative, sorted"
    );
    for (link, target) in [("tree/a/to-file", "../c.txt"), ("tree/to-dir", "a")] {
        std::os::unix::fs::symlink(target, root.join(link)).expect("a link");
        let refused = runner
            .files_below("tree")
            .map_err(|error| error.to_string());
        assert_eq!(
            refused,
            Err(format!(
                "{}: neither a regular file nor a directory, or not named in UTF-8",
                root.join(link).display()
            )),
            "{link}"
        );
        std::fs::remove_file(root.join(link)).expect("unlinked");
    }
    // A socket: neither a link, a directory nor a regular file.
    let socket = root.join("tree/a/socket");
    let listening = std::os::unix::net::UnixListener::bind(&socket).expect("a socket");
    assert_eq!(
        runner
            .files_below("tree")
            .map_err(|error| error.to_string()),
        Err(format!(
            "{}: neither a regular file nor a directory, or not named in UTF-8",
            socket.display()
        )),
        "a socket"
    );
    drop(listening);
    std::fs::remove_file(&socket).expect("removed");
    assert_eq!(
        runner.files_below("missing").map_err(|error| error.kind()),
        Err(io::ErrorKind::NotFound),
        "no directory"
    );
}

/// A machine of `threads` threads, for [`crate::jobs_cap`].
fn threads(threads: usize) -> core::num::NonZeroUsize {
    core::num::NonZeroUsize::new(threads).expect("a test's machine has threads")
}

#[test]
fn reads_a_cap_of_the_threads_as_a_whole_number_up_to_the_machine_s_alone() {
    use std::os::unix::ffi::OsStrExt as _;
    let cap = |value: &str| crate::jobs_cap(Some(std::ffi::OsStr::new(value)), threads(8));
    assert_eq!(crate::jobs_cap(None, threads(8)), Ok(None), "unset: no cap");
    assert_eq!(cap("1"), Ok(Some(threads(1))), "the least");
    assert_eq!(cap("3"), Ok(Some(threads(3))), "between");
    assert_eq!(cap("8"), Ok(Some(threads(8))), "the machine's threads");
    assert_eq!(
        crate::jobs_cap(Some(std::ffi::OsStr::new("1")), threads(1)),
        Ok(Some(threads(1))),
        "a machine of one thread"
    );
    for refused in [
        "9",
        "0",
        "",
        " 3",
        "3 ",
        "+3",
        "-3",
        "03",
        "3.0",
        "3e0",
        "x",
        "٣",
        "18446744073709551616",
    ] {
        assert_eq!(
            cap(refused),
            Err(format!(
                "XTASK_JOBS=\"{refused}\" is not a whole number from 1 to 8 (the machine's threads) \
                 written in decimal digits alone, with no sign, space or leading zero"
            )),
            "{refused:?}"
        );
    }
    assert_eq!(
        crate::jobs_cap(Some(std::ffi::OsStr::from_bytes(b"3\xff")), threads(8)),
        Err(
            "XTASK_JOBS=\"3\u{fffd}\" is not a whole number from 1 to 8 (the machine's threads) \
             written in decimal digits alone, with no sign, space or leading zero"
                .to_owned()
        ),
        "not UTF-8"
    );
}

#[test]
fn shares_a_cap_among_the_jobs_of_a_mutation_run_alone() {
    let cap = threads(6);
    let width = |cmd: &Cmd| crate::width(cmd, cap).get();
    // The job count is the command's data, set where it is built, never read from its text:
    // no spelling of an argument (`--jobs=4`) can escape the share.
    for text in [
        &["mutants", "--jobs", "3"][..],
        &["mutants", "--jobs=4"][..],
        &["mutants", "-j", "3"][..],
    ] {
        assert_eq!(
            width(&Cmd::new("cargo", text, Dir::Root)),
            6,
            "{text:?}: text alone sizes nothing"
        );
    }
    // One job, which builds and tests in turn, tests on the whole cap; several share half
    // the cap among them, at least one each.
    for (jobs, share) in [(1, 6), (2, 1), (3, 1), (4, 1), (6, 1), (7, 1)] {
        assert_eq!(
            width(
                &Cmd::new("cargo", &["mutants"], Dir::Root)
                    .sized(crate::Sizing::Mutants(threads(jobs)))
            ),
            share,
            "a run of {jobs} jobs, whatever its text"
        );
    }
    // Under a cap of 12, half of it, 6, divided among the jobs, rounded down, at least one:
    // a cap of 6 gives every run of several jobs the floor of one, which another reading of
    // half the cap gives as well.
    for (jobs, share) in [
        (1, 12),
        (2, 3),
        (3, 2),
        (4, 1),
        (5, 1),
        (6, 1),
        (7, 1),
        (13, 1),
    ] {
        assert_eq!(
            crate::width(
                &Cmd::new("cargo", &["mutants"], Dir::Root)
                    .sized(crate::Sizing::Mutants(threads(jobs))),
                threads(12)
            )
            .get(),
            share,
            "a run of {jobs} jobs under a cap of 12"
        );
    }
    assert_eq!(
        width(&Cmd::new("cargo", &["test", "--jobs", "3"], Dir::Root)),
        6,
        "cargo, not mutants"
    );
    assert_eq!(
        width(&Cmd::new("pnpm", &["mutants", "--jobs", "3"], Dir::Root)),
        6,
        "another program"
    );
    assert_eq!(
        width(&Cmd::new("cargo", &["mutants", "--list"], Dir::Root)),
        6,
        "no jobs"
    );
    assert_eq!(
        width(&Cmd::new("cargo", &["mutants", "--jobs"], Dir::Root)),
        6,
        "no count"
    );
    assert_eq!(
        width(&Cmd::new("cargo", &["mutants", "--jobs", "x"], Dir::Root)),
        6,
        "no number"
    );
    assert_eq!(
        width(&Cmd::new(
            "cargo",
            &["x", "mutants", "--jobs", "3"],
            Dir::Root
        )),
        6,
        "mutants not first"
    );
    for (jobs, share) in [(1, 6), (2, 1), (3, 1), (4, 1), (6, 1), (7, 1)] {
        assert_eq!(
            width(&crate::changes_mutants_command(threads(jobs))),
            share,
            "the default check's mutants in {jobs} jobs"
        );
        assert_eq!(
            width(&crate::corpus_mutants_command(threads(jobs))),
            share,
            "the corpus's mutants in {jobs} jobs"
        );
        assert_eq!(
            width(&crate::workspace_mutants_command(threads(jobs), None)),
            share,
            "the full check's mutants in {jobs} jobs"
        );
    }
}

#[test]
fn gives_each_workspace_apart_s_mutants_the_whole_cap_as_one_job() {
    // One job each; the GPU workspace's tests take the whole cap, the WGSL tools' one thread
    // (finding C4b-17 of pass 4b of the fourth deep review of the WGSL proof suite's catch-up).
    let width = |cmd: &Cmd| crate::width(cmd, threads(6)).get();
    for (workspace, tests) in [
        (crate::ApartWorkspace::Gpu, 6),
        (crate::ApartWorkspace::Wgsl, 1),
    ] {
        assert_eq!(
            width(&crate::apart_mutants_command(workspace)),
            tests,
            "the mutants of {}, one job",
            workspace.name()
        );
    }
}

#[test]
fn runs_the_wgsl_tools_mutants_one_test_at_a_time_at_every_cap_and_uncapped() {
    // Each test program of the WGSL tools' mutants may take `WGSL_MUTANT_MEMORY_LIMIT`, which
    // two at once exceed on CI's runner: their tests run one at a time, under every cap, the
    // threads a cap gives the tests one, and, uncapped, nextest told so on the command line,
    // where no variable of the machine can change it. The GPU workspace's take the cap.
    for scope in [
        Vec::new(),
        vec!["--file".to_owned(), "wgsl-test/src/depth.rs".to_owned()],
    ] {
        let wgsl = crate::scoped_apart_mutants_command(crate::ApartWorkspace::Wgsl, &scope);
        let gpu = crate::scoped_apart_mutants_command(crate::ApartWorkspace::Gpu, &scope);
        for cap in 1..=256_usize {
            assert_eq!(
                crate::width(&wgsl, threads(cap)).get(),
                1,
                "WGSL, a cap of {cap}"
            );
            assert_eq!(
                crate::width(&gpu, threads(cap)).get(),
                cap,
                "GPU, a cap of {cap}"
            );
            let capped = crate::capped_args(&wgsl, threads(cap));
            assert_eq!(
                capped
                    .iter()
                    .filter(|arg| *arg == "--cargo-test-arg=--test-threads=1")
                    .count(),
                1,
                "{capped:?}"
            );
            // One program at once: one test thread and cargo-mutants' one job, no `--jobs`
            // given (the targeted review of the fixes of the fourth deep review of the WGSL
            // proof suite found the jobs unheld).
            assert_eq!(
                crate::tests::programs_at_once(&capped),
                Some(1),
                "{capped:?}"
            );
        }
        assert_eq!(
            wgsl.args
                .iter()
                .filter(|arg| *arg == "--cargo-test-arg=--test-threads=1")
                .count(),
            1,
            "given to nextest's test runs, uncapped: {:?}",
            wgsl.args
        );
        assert_eq!(
            crate::tests::programs_at_once(&wgsl.args),
            Some(1),
            "uncapped: {:?}",
            wgsl.args
        );
        assert!(
            !gpu.args.iter().any(|arg| arg.starts_with("--test-threads")),
            "{:?}",
            gpu.args
        );
    }
}

#[test]
fn gives_the_builds_of_a_mutation_run_what_its_tests_leave_of_the_cap() {
    let pool = |jobs: usize, cap: usize| crate::jobserver_tasks(threads(jobs), threads(cap)).get();
    // A cap of 6: one job, which never builds while it tests, builds on all but the implicit
    // token; several jobs' tests take one thread a job, their builds the rest, never less
    // than one task.
    for (jobs, tasks) in [(1, 5), (2, 4), (3, 3), (4, 2), (6, 1), (7, 1)] {
        assert_eq!(pool(jobs, 6), tasks, "{jobs} jobs under a cap of 6");
    }
    // A cap of 1 cannot leave one task to a job that builds: the floor of one task.
    assert_eq!(pool(1, 1), 1, "a cap of 1");
    // The law, from the threads a run can hold at once: each building cargo runs one compiler
    // on its implicit token beside the pool's tokens, each testing job runs its test threads,
    // and the pool holds nothing once every job tests. With the jobs the checks run
    // (`mutation_jobs`, half the cap) and with one job (the GPU's, and every run under a cap
    // of 2 or 3), the most is the cap
    // itself, every cap from 2 on, and 2 under a cap of 1.
    for cap in 1..=256_usize {
        for jobs in [crate::mutation_jobs(threads(cap)).get(), 1] {
            let tests = crate::width(
                &Cmd::new("cargo", &["mutants"], Dir::Root)
                    .sized(crate::Sizing::Mutants(threads(jobs))),
                threads(cap),
            )
            .get();
            let most = (0..=jobs)
                .map(|testing| {
                    let building = jobs.saturating_sub(testing);
                    let pool = if building == 0 { 0 } else { pool(jobs, cap) };
                    testing
                        .saturating_mul(tests)
                        .saturating_add(building)
                        .saturating_add(pool)
                })
                .max();
            let cap_or_two = if cap == 1 { 2 } else { cap };
            assert_eq!(most, Some(cap_or_two), "{jobs} jobs under a cap of {cap}");
        }
    }
}

#[test]
fn sizes_every_command_it_starts_under_a_cap_and_none_without_one() {
    let shown = Cmd::new(
        "sh",
        &[
            "-c",
            "printf '%s %s %s %s' \"${CARGO_BUILD_JOBS-unset}\" \"${RUST_TEST_THREADS-unset}\" \"${NEXTEST_TEST_THREADS-unset}\" \"${VITEST_MAX_WORKERS-unset}\"",
        ],
        Dir::Root,
    );
    let runner = |jobs: Result<Option<core::num::NonZeroUsize>, String>| SystemRunner {
        jobs,
        ..system(fixture("coverage-locality"))
    };
    // The cap is held as read, so any width holds on any machine, one of one thread too.
    assert_eq!(
        runner(Ok(Some(threads(2)))).capture(&shown),
        Ok("2 2 2 2".to_owned()),
        "each variable at the cap"
    );
    assert_eq!(
        runner(Ok(Some(threads(2)))).parallelism().get(),
        2,
        "the cap is the threads of the checks"
    );
    // Without a cap, or with one it could not read (under which only a command that starts
    // no tool of the checks runs), each variable is whatever this test's own process holds:
    // a check run under a cap passes them to its tests.
    let inherited = crate::WIDTH_VARIABLES
        .map(|name| std::env::var(name).unwrap_or_else(|_| "unset".to_owned()))
        .join(" ");
    for jobs in [Ok(None), Err("refused".to_owned())] {
        assert_eq!(
            runner(jobs.clone()).capture(&shown),
            Ok(inherited.clone()),
            "{jobs:?}"
        );
        assert_eq!(
            runner(jobs.clone()).parallelism(),
            std::thread::available_parallelism().expect("the machine's threads"),
            "{jobs:?}: the machine's threads"
        );
        assert_eq!(
            runner(jobs.clone()).jobs_cap(),
            jobs,
            "as read, for the cli"
        );
    }
}

#[test]
fn reads_a_cap_at_the_machine_s_threads() {
    let machine = std::thread::available_parallelism().expect("the machine's threads");
    assert_eq!(
        crate::read_jobs_cap(Some(std::ffi::OsStr::new("0"))),
        Err(format!(
            "XTASK_JOBS=\"0\" is not a whole number from 1 to {machine} (the machine's threads) \
             written in decimal digits alone, with no sign, space or leading zero"
        )),
        "the machine's threads in the reason"
    );
    assert_eq!(
        crate::read_jobs_cap(Some(std::ffi::OsStr::new("1"))),
        Ok(Some(core::num::NonZeroUsize::MIN)),
        "one thread, on any machine"
    );
    assert_eq!(crate::read_jobs_cap(None), Ok(None), "unset");
}

#[test]
fn caps_stryker_by_its_concurrency_and_nothing_else_by_an_argument() {
    let two = threads(2);
    let args = |cmd: &Cmd| crate::width_args(cmd, two);
    let concurrency = vec!["--concurrency".to_owned(), "2".to_owned()];
    for mode in [
        crate::Mode::Changes { jobs: two },
        crate::Mode::Full { jobs: two },
    ] {
        assert_eq!(
            args(&crate::stryker_command("apps/roadmap", mode)),
            concurrency,
            "{mode:?}"
        );
    }
    assert_eq!(
        args(&Cmd::new("pnpm", &["x"], Dir::Root).sized(crate::Sizing::Stryker)),
        concurrency,
        "a Stryker run, whatever its text"
    );
    for other in [
        Cmd::new(
            "pnpm",
            &["exec", "stryker", "run", "stryker.config.json"],
            Dir::Root,
        ),
        Cmd::new("pnpm", &["run", "test"], Dir::Root),
        Cmd::new("pnpm", &["exec", "stryker"], Dir::Root),
        Cmd::new("pnpm", &["exec", "vitest", "run"], Dir::Root),
        Cmd::new("npx", &["exec", "stryker", "run"], Dir::Root),
        Cmd::new("cargo", &["test"], Dir::Root),
    ] {
        assert_eq!(args(&other), Vec::<String>::new(), "{}", other.line());
    }
}

#[test]
fn gives_every_cargo_mutants_run_its_pool_as_its_jobserver_s_tasks_before_its_first_separator() {
    let six = threads(6);
    let owned = |args: &[&str]| args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
    // What the tests leave of the cap, never one job's share: the jobserver is one pool for
    // every job's builds.
    assert_eq!(
        crate::capped_args(
            &Cmd::new(
                "cargo",
                &["mutants", "--jobs", "3", "--", "--", "--include-ignored"],
                Dir::Root
            )
            .sized(crate::Sizing::Mutants(threads(3))),
            six
        ),
        owned(&[
            "mutants",
            "--jobs",
            "3",
            "--jobserver-tasks",
            "3",
            "--",
            "--",
            "--include-ignored"
        ]),
        "before the separator, which hands what follows to the tests"
    );
    assert_eq!(
        crate::capped_args(
            &Cmd::new("cargo", &["mutants", "--list"], Dir::Root)
                .sized(crate::Sizing::Mutants(threads(1))),
            six
        ),
        owned(&["mutants", "--list", "--jobserver-tasks", "5"]),
        "at the end when there is no separator"
    );
    // Every cargo-mutants command the checks build, each with its own arguments kept in
    // order around the two it gains, right before its first separator if it has one: three
    // tasks for 3 jobs, five for each workspace apart's one job.
    for (cmd, tasks) in [
        (crate::changes_mutants_command(threads(3)), "3"),
        (crate::workspace_mutants_command(threads(3), None), "3"),
        (
            crate::apart_mutants_command(crate::ApartWorkspace::Gpu),
            "5",
        ),
        (
            crate::apart_mutants_command(crate::ApartWorkspace::Wgsl),
            "5",
        ),
        (crate::corpus_mutants_command(threads(3)), "3"),
    ] {
        let capped = crate::capped_args(&cmd, six);
        let at = capped
            .iter()
            .position(|arg| arg == "--jobserver-tasks")
            .expect("the option");
        assert_eq!(
            capped.get(at.saturating_add(1)).map(String::as_str),
            Some(tasks),
            "{}",
            cmd.line()
        );
        assert!(
            !capped.iter().take(at).any(|arg| arg == "--"),
            "no separator before it: {}",
            cmd.line()
        );
        let mut kept = capped.clone();
        drop(kept.drain(at..at.saturating_add(2)));
        assert_eq!(kept, cmd.args, "{}", cmd.line());
        assert_eq!(
            capped.get(at.saturating_add(2)).map(String::as_str),
            cmd.args.iter().find(|arg| *arg == "--").map(String::as_str),
            "right before the first separator: {}",
            cmd.line()
        );
    }
    // Stryker keeps its concurrency at the end, any other command its own arguments.
    assert_eq!(
        crate::capped_args(
            &crate::stryker_command("apps/roadmap", crate::Mode::Changes { jobs: six }),
            six
        ),
        [
            crate::stryker_command("apps/roadmap", crate::Mode::Changes { jobs: six }).args,
            owned(&["--concurrency", "6"])
        ]
        .concat(),
        "Stryker"
    );
    for other in [
        Cmd::new("cargo", &["test", "--", "--include-ignored"], Dir::Root),
        Cmd::new("cargo", &["xtask", "mutants", "audio-core"], Dir::Root),
        Cmd::new("cargo", &["mutants", "--", "--include-ignored"], Dir::Root),
    ] {
        assert_eq!(
            crate::capped_args(&other, six),
            other.args,
            "{}",
            other.line()
        );
    }
}

#[test]
fn starts_a_mutation_run_and_a_stryker_run_with_what_the_cap_adds_to_them() {
    let shown = |sizing| {
        Cmd::new(
            "sh",
            &[
                "-c",
                "printf '%s|' \"$@\"; printf '%s %s %s %s' \"${CARGO_BUILD_JOBS-unset}\" \"${RUST_TEST_THREADS-unset}\" \"${NEXTEST_TEST_THREADS-unset}\" \"${VITEST_MAX_WORKERS-unset}\"",
                "sh",
                "a",
                "--",
                "b",
            ],
            Dir::Root,
        )
        .sized(sizing)
    };
    let mut capped = SystemRunner {
        jobs: Ok(Some(threads(6))),
        ..system(fixture("coverage-locality"))
    };
    assert_eq!(
        capped.capture(&shown(crate::Sizing::Mutants(threads(3)))),
        Ok("a|--jobserver-tasks|3|--|b|1 1 1 1".to_owned()),
        "a mutation run of three jobs: the pool before its separator, one test thread a job"
    );
    assert_eq!(
        capped.capture(&shown(crate::Sizing::Stryker)),
        Ok("a|--|b|--concurrency|6|6 6 6 unset".to_owned()),
        "a Stryker run: its concurrency at the end, and no Vitest workers, under which some \
         mutants ran where the tests did not see them, and survived (observed 2026-12-15)"
    );
    let mut uncapped = SystemRunner {
        jobs: Ok(None),
        ..system(fixture("coverage-locality"))
    };
    // Its arguments alone: the width variables it inherits are the test run's own.
    let arguments = Cmd::new(
        "sh",
        &["-c", "printf '%s|' \"$@\"", "sh", "a", "--", "b"],
        Dir::Root,
    )
    .sized(crate::Sizing::Mutants(threads(3)));
    assert_eq!(
        uncapped.capture(&arguments),
        Ok("a|--|b|".to_owned()),
        "no cap, nothing added"
    );
}

#[test]
fn starts_a_stryker_run_without_vitest_workers_inherited_or_capped() {
    // Vitest's workers, as xtask's own environment may hold them (the preflight accepts the
    // variable): the runner's variables stand for it, set on every command it starts.
    const INHERITED: [(&str, &str); 1] = [("VITEST_MAX_WORKERS", "5")];
    let shown = |sizing| {
        Cmd::new(
            "sh",
            &[
                "-c",
                "printf '%s %s' \"${VITEST_MAX_WORKERS-unset}\" \"${CARGO_BUILD_JOBS-unset}\"",
            ],
            Dir::Root,
        )
        .sized(sizing)
    };
    for jobs in [Ok(None), Ok(Some(threads(3)))] {
        let mut runner = SystemRunner {
            env: &INHERITED,
            jobs: jobs.clone(),
            ..system(fixture("coverage-locality"))
        };
        let builds = if jobs == Ok(None) {
            std::env::var("CARGO_BUILD_JOBS").unwrap_or_else(|_| "unset".to_owned())
        } else {
            "3".to_owned()
        };
        assert_eq!(
            runner.capture(&shown(crate::Sizing::Stryker)),
            Ok(format!("unset {builds}")),
            "{jobs:?}: a Stryker run, its other width variables kept"
        );
        let workers = if jobs == Ok(None) { "5" } else { "3" };
        assert_eq!(
            runner.capture(&shown(crate::Sizing::Plain)),
            Ok(format!("{workers} {builds}")),
            "{jobs:?}: any other command keeps them, the control that the variable reaches it"
        );
    }
}

#[test]
fn adds_no_argument_to_a_command_other_than_stryker_under_a_cap() {
    let shown = Cmd::new("sh", &["-c", "printf '%s|' \"$@\"", "sh", "a"], Dir::Root);
    let mut capped = SystemRunner {
        jobs: Ok(Some(threads(3))),
        ..system(fixture("coverage-locality"))
    };
    assert_eq!(
        capped.capture(&shown),
        Ok("a|".to_owned()),
        "its own arguments alone"
    );
}

#[test]
fn counts_the_programs_a_mutation_command_runs_at_once() {
    // The cheat the count must see: the WGSL tools' mutation command given two jobs, in each
    // spelling cargo-mutants reads, runs two test programs at once, one test thread each.
    let wgsl = crate::scoped_apart_mutants_command(crate::ApartWorkspace::Wgsl, &[]).args;
    for jobs in [
        vec!["--jobs".to_owned(), "2".to_owned()],
        vec!["-j".to_owned(), "2".to_owned()],
        vec!["--jobs=2".to_owned()],
    ] {
        let cheat = [wgsl.clone(), jobs].concat();
        assert_eq!(crate::tests::programs_at_once(&cheat), Some(2), "{cheat:?}");
    }
    let threads = ["--cargo-test-arg=--test-threads=3".to_owned()];
    assert_eq!(
        crate::tests::programs_at_once(&threads),
        Some(3),
        "three threads"
    );
    assert_eq!(
        crate::tests::programs_at_once(&[]),
        None,
        "threads not given"
    );
    let unread = ["--cargo-test-arg=--test-threads=many".to_owned()];
    assert_eq!(
        crate::tests::programs_at_once(&unread),
        None,
        "threads unread"
    );
}
