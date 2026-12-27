//! Runs the real `xtask` binary: the command-line contract of every tool of the repository
//! (exit codes 0, 1 and 2; one `error:` line on stderr; a closed stdout is not an error), and
//! the git hooks through real git (on Unix). One test target, so that every build of a
//! mutant compiles and links one test binary for both.

#![forbid(unsafe_code)]

/// The command-line contract of the binary.
#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    /// The first line of the usage.
    const USAGE: &str = "usage: cargo xtask <check [--full [--part <part>]|--part <part>|--gates|--native|--light]|list [--full [--parts]]|mutants <target>|bless [<option>...]|bless-benchmarks|commit-msg <file>|pre-push [pair...]|ci-parts <arg>...|apt-install|help>\n";

    /// Runs the binary with `args`, its stdout and stderr captured.
    fn xtask(args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(args)
            .output()
            .expect("the binary runs")
    }

    /// Reads an output as text.
    fn text(bytes: &[u8]) -> String {
        String::from_utf8(bytes.to_vec()).expect("UTF-8")
    }

    /// A directory of one test below the system's temporary directory, removed with
    /// everything in it when the guard is dropped: when the test returns or unwinds, a failing
    /// test or a panicking mutant included. A test process killed (a mutant stopped at its
    /// timeout) or aborted runs no drop and leaves it; the next test of the same name in a
    /// process of the same id removes it when it starts.
    #[derive(Debug)]
    #[must_use = "the directory is removed when the guard is dropped"]
    pub(super) struct Scratch(PathBuf);

    impl AsRef<Path> for Scratch {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    impl core::ops::Deref for Scratch {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // Nothing better can be done in a drop: a directory a test removed itself is gone.
            drop(std::fs::remove_dir_all(&self.0));
        }
    }

    /// A fresh, empty directory for one test, `xtask-binary-<name>-<test>-<process id>`
    /// ([`Scratch`]): `<test>` is a hash of the name of the thread asking, which libtest
    /// names after its test, so that two tests asking for one name at once in one process
    /// never share it.
    #[expect(
        clippy::disallowed_methods,
        reason = "the one place xtask's binary tests name the temporary directory: the guard removes what it \
                  creates"
    )]
    pub(super) fn scratch(name: &str) -> Scratch {
        // FNV-1a over the thread's name: short enough for a socket's path below the directory.
        let test = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            });
        let dir = std::env::temp_dir().join(format!(
            "xtask-binary-{name}-{test:016x}-{}",
            std::process::id()
        ));
        if let Err(error) = std::fs::remove_dir_all(&dir) {
            assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "clean start");
        }
        std::fs::create_dir_all(&dir).expect("scratch directory");
        Scratch(dir)
    }

    #[test]
    fn gives_two_tests_of_one_name_two_directories() {
        // Two
        // tests asking for the same name, threads of one libtest process, shared one
        // directory. The directory is the test's own, named after its thread.
        let (first, second) = std::thread::scope(|scope| {
            let named = |test: &str| {
                std::thread::Builder::new()
                    .name(test.to_owned())
                    .spawn_scoped(scope, || scratch("shared"))
                    .expect("a thread")
            };
            let (one, two) = (named("a::one"), named("a::two"));
            (one.join().expect("one"), two.join().expect("two"))
        });
        assert_ne!(first.to_path_buf(), second.to_path_buf());
        std::fs::write(first.join("a.txt"), "one").expect("written");
        std::fs::write(second.join("a.txt"), "two").expect("written");
        assert_eq!(
            (
                std::fs::read_to_string(first.join("a.txt")).expect("read"),
                std::fs::read_to_string(second.join("a.txt")).expect("read")
            ),
            ("one".to_owned(), "two".to_owned()),
            "each keeps its own files"
        );
    }

    #[test]
    fn removes_a_scratch_directory_whatever_the_test_does() {
        let kept = scratch("guard");
        let dropped = kept.to_path_buf();
        std::fs::write(kept.join("a.txt"), "a").expect("written");
        drop(kept);
        assert!(!dropped.exists(), "removed with its files when dropped");
        let unwound = std::panic::catch_unwind(|| {
            let held = scratch("guard-unwound");
            let inside = held.to_path_buf();
            std::fs::write(held.join("a.txt"), "a").expect("written");
            std::panic::panic_any(inside);
        });
        let left = unwound
            .expect_err("the test panicked")
            .downcast::<PathBuf>()
            .expect("the path");
        assert!(!left.exists(), "removed when the test unwinds");
    }

    /// A file of this test, `message` in a scratch directory holding `content`, with its
    /// directory, which removes it when dropped.
    fn file(name: &str, content: &str) -> (Scratch, PathBuf) {
        let dir = scratch(name);
        let path = dir.join("message");
        std::fs::write(&path, content).expect("file written");
        (dir, path)
    }

    #[test]
    fn refuses_a_missing_command_in_one_line() {
        let output = xtask(&[]);
        assert_eq!(output.status.code(), Some(2_i32), "a usage error");
        assert_eq!(
            text(&output.stderr),
            "error: no command given (see: cargo xtask help)\n",
            "one line on stderr"
        );
        assert!(output.stdout.is_empty(), "nothing on stdout");
    }

    #[test]
    fn refuses_an_unknown_command_in_one_line() {
        let output = xtask(&["chek"]);
        assert_eq!(output.status.code(), Some(2_i32), "a usage error");
        assert_eq!(
            text(&output.stderr),
            "error: unknown command \"chek\" (see: cargo xtask help)\n",
            "one line on stderr, naming the command"
        );
        assert!(output.stdout.is_empty(), "nothing on stdout");
    }

    #[test]
    fn refuses_a_cap_of_its_threads_that_is_no_whole_number_in_one_line() {
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .arg("check")
            .env("XTASK_JOBS", "0")
            .output()
            .expect("the binary runs");
        assert_eq!(output.status.code(), Some(2_i32), "a usage error");
        let machine = std::thread::available_parallelism().expect("the machine's threads");
        assert_eq!(
            text(&output.stderr),
            format!(
                "error: XTASK_JOBS=\"0\" is not a whole number from 1 to {machine} (the machine's threads) written in decimal digits alone, with no sign, space or leading zero (see: cargo xtask help)\n"
            ),
            "one line on stderr, naming the variable and its value"
        );
        assert!(output.stdout.is_empty(), "nothing on stdout");
    }

    #[test]
    fn prints_its_usage_under_a_cap_of_its_threads_it_cannot_read() {
        // The refusal's hint, `cargo xtask help`, runs in the state that gives the refusal.
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .arg("help")
            .env("XTASK_JOBS", "0")
            .output()
            .expect("the binary runs");
        assert_eq!(output.status.code(), Some(0_i32), "the usage prints");
        assert_eq!(
            text(&output.stdout),
            format!("{}\n", xtask::USAGE),
            "the usage, whole"
        );
        assert!(output.stderr.is_empty(), "nothing on stderr");
    }

    #[test]
    fn refuses_the_record_spent_given_to_bless_before_any_work() {
        let output = xtask(&["bless", "--spent", "x"]);
        assert_eq!(output.status.code(), Some(2_i32), "a usage error");
        assert_eq!(
            text(&output.stderr),
            "error: `bless` gives `--spent` itself: the spent record (see: cargo xtask \
             help)\n",
            "one line on stderr, naming the option"
        );
        assert!(output.stdout.is_empty(), "nothing on stdout: no step ran");
    }

    #[cfg(unix)]
    #[test]
    fn refuses_an_argument_that_is_not_text_without_panicking() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt as _;
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .arg(OsStr::from_bytes(b"\xff"))
            .output()
            .expect("the binary runs");
        assert_eq!(
            output.status.code(),
            Some(2_i32),
            "a usage error, not a panic"
        );
        assert_eq!(
            text(&output.stderr),
            "error: argument is not valid UTF-8: \u{fffd} (see: cargo xtask help)\n",
            "one line on stderr"
        );
    }

    #[test]
    fn prints_help_and_succeeds() {
        let output = xtask(&["help"]);
        assert!(output.status.success(), "help succeeds");
        assert!(text(&output.stdout).starts_with(USAGE), "usage on stdout");
        assert!(output.stderr.is_empty(), "nothing on stderr");
    }

    #[test]
    fn prints_the_parts_a_run_of_the_workflow_checks() {
        let refused = xtask(&["ci-parts", "push", "ci: x\n\n[ci gates coverage]\n", "", ""]);
        assert_eq!(refused.status.code(), Some(1_i32), "a marker out of order");
        assert!(refused.stdout.is_empty(), "nothing on stdout");
        assert!(
            text(&refused.stderr).starts_with("error: invalid commit message: [ci] asks CI to run"),
            "one line on stderr"
        );
        let asked = xtask(&["ci-parts", "push", "ci: x\n\n[ci coverage gates]\n", "", ""]);
        assert!(asked.status.success(), "the parts asked for");
        assert_eq!(
            text(&asked.stdout),
            "parts=[\"coverage\",\"gates\"]\nfull=false\nwindows=false\nmode=full\n",
            "as the outputs of the workflow's first job"
        );
        assert!(asked.stderr.is_empty(), "nothing on stderr");
        let into_dev = xtask(&["ci-parts", "pull_request", "", "", "dev"]);
        assert!(
            into_dev.status.success() && into_dev.stderr.is_empty(),
            "a pull request into the integration branch"
        );
        assert!(
            text(&into_dev.stdout).ends_with("\nfull=true\nwindows=true\nmode=default\n"),
            "every part, in the default mode"
        );
    }

    #[test]
    fn refuses_a_commit_message_in_one_line_with_the_form_on_stdout() {
        let (_dir, path) = file("message", "Update stuff\n");
        let output = xtask(&["commit-msg", path.to_str().expect("UTF-8 path")]);
        assert_eq!(output.status.code(), Some(1_i32), "the check failed");
        assert_eq!(
            text(&output.stderr),
            "error: invalid commit message: missing \"<type>: \" prefix\n",
            "one line on stderr"
        );
        assert!(
            text(&output.stdout).starts_with("expected: <type>(<scope>)!: <summary>"),
            "the expected form on stdout"
        );
    }

    #[test]
    fn names_a_commit_message_file_it_cannot_read() {
        let output = xtask(&["commit-msg", "/no/such/message"]);
        assert_eq!(output.status.code(), Some(1_i32), "the check failed");
        let stderr = text(&output.stderr);
        assert!(
            stderr.starts_with("error: cannot read /no/such/message: ")
                && stderr.ends_with('\n')
                && stderr.lines().count() == 1,
            "one line naming the file: {stderr}"
        );
    }

    #[test]
    fn ignores_a_closed_stdout() {
        let (reader, writer) = std::io::pipe().expect("a pipe");
        drop(reader);
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .arg("list")
            .stdout(writer)
            .stderr(Stdio::piped())
            .output()
            .expect("the binary runs");
        assert_eq!(output.status.code(), Some(0_i32), "listing succeeds");
        assert!(output.stderr.is_empty(), "nothing on stderr");
    }

    /// A closed stdout stops no command xtask starts: a stand-in for `pnpm`, the first
    /// command `bless-benchmarks` runs after the preflight, writes lines on its stdout, then
    /// records that it finished and fails, so that nothing runs after it. Before the
    /// children's stdout went to xtask's stderr, the first line killed it (SIGPIPE). The
    /// contract holds while stderr stays open: with both streams closed (`2>&1 | head`),
    /// the commands' own output has nowhere to go, which no tool can keep from failing.
    #[cfg(unix)]
    #[test]
    fn keeps_the_commands_it_runs_alive_on_a_closed_stdout() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = scratch("pipe");
        let record = dir.join("record.txt");
        let stub = dir.join("pnpm");
        // The stub answers the release the root manifest names, as corepack does: read from
        // the manifest in the directory xtask runs it from, the repository's root.
        std::fs::write(
            &stub,
            format!(
                "#!/bin/sh\nif [ \"$1\" = --version ]; then sed -n 's/.*\"pnpm@\\([0-9.]*\\)+.*/\\1/p' package.json; exit 0; fi\ni=0\nwhile [ $i -lt 1000 ]; do echo \"line $i\"; i=$((i+1)); done\necho finished > '{}'\nexit 3\n",
                record.display()
            ),
        )
        .expect("stub written");
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755))
            .expect("stub executable");
        let path = format!(
            "{}:{}",
            dir.display(),
            std::env::var("PATH").expect("a PATH")
        );
        let (reader, writer) = std::io::pipe().expect("a pipe");
        drop(reader);
        let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
        // The variables a tool running these tests sets (cargo-mutants' lint cap, the
        // coverage's instrumentation), which the preflight would refuse before the command
        // (so the command runs in this test's directory, where an instrumented build writes
        // its profile under its default name, removed with it);
        // and the library paths, which hold, under `cargo xtask mutants`, the target directory
        // of the xtask that started the run, outside the copy these tests run in (the
        // preflight checks their entries).
        for (name, _) in std::env::vars_os() {
            if name.to_str().is_some_and(|name| {
                xtask::refused_variable(name) || xtask::LIBRARY_PATH_VARIABLES.contains(&name)
            }) {
                let _without = command.env_remove(name);
            }
        }
        // The directory the tests run in, the crate's, which a command started without a
        // directory of its own would write in: a build instrumented for the coverage, the
        // profile's file name removed above, writes its profile in its working directory.
        let here = std::env::current_dir().expect("the tests' directory");
        let entries = || {
            let mut names: Vec<std::ffi::OsString> = std::fs::read_dir(&here)
                .expect("the tests' directory is read")
                .map(|entry| entry.expect("an entry").file_name())
                .collect();
            names.sort();
            names
        };
        let before = entries();
        let output = command
            .arg("bless-benchmarks")
            .current_dir(&dir)
            .env("PATH", path)
            .stdout(writer)
            .stderr(Stdio::piped())
            .output()
            .expect("the binary runs");
        assert_eq!(
            entries(),
            before,
            "the command left nothing in {}",
            here.display()
        );
        let finished = std::fs::read_to_string(&record);
        let stderr = text(&output.stderr);
        assert_eq!(
            finished.ok().as_deref(),
            Some("finished\n"),
            "the command ran to its end: {stderr}"
        );
        assert!(
            stderr.contains("line 999\n"),
            "its output on xtask's stderr: {stderr}"
        );
        assert_eq!(
            stderr.lines().last(),
            Some("error: Build the engine module: `pnpm run build:wasm` exited with code 3"),
            "the failure the stand-in chose, not a signal"
        );
        assert_eq!(output.status.code(), Some(1_i32), "the work failed");
    }
}

/// The git hooks, run by real git: what reaches `cargo xtask` when a push or a commit
/// starts from a linked worktree, as the CI section of `CLAUDE.md` recommends.
#[cfg(test)]
#[cfg(unix)]
mod hooks {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;
    use std::process::Command;

    use xtask::{HERMETIC_GIT, LOCAL_GIT_VARIABLES};

    /// The variables of `received` (the stub's record, one `NAME=value` per line) that describe a
    /// repository: none may reach the check.
    fn local_variables(received: &str) -> Vec<&str> {
        received
            .lines()
            .filter_map(|line| line.split_once('=').map(|(name, _)| name))
            .filter(|name| LOCAL_GIT_VARIABLES.contains(name))
            .collect()
    }

    /// A fresh directory of this test, `xtask-binary-hooks-<name>-<test>-<process id>`, removed
    /// when dropped ([`super::tests::Scratch`]).
    fn scratch(name: &str) -> super::tests::Scratch {
        super::tests::scratch(&format!("hooks-{name}"))
    }

    /// Git run in `dir`, hermetically: no variable of an enclosing git process leaks in, nor
    /// the machine's configuration ([`HERMETIC_GIT`]), its home being `dir`.
    fn git_command(dir: &Path, args: &[&str], path: &str) -> Command {
        let mut command = Command::new("git");
        let _same = command
            .args(args)
            .current_dir(dir)
            .env("PATH", path)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .envs(HERMETIC_GIT)
            .env("HOME", dir);
        for variable in LOCAL_GIT_VARIABLES {
            let _without = command.env_remove(variable);
        }
        command
    }

    /// Runs git in `dir`, hermetically ([`git_command`]).
    fn git(dir: &Path, args: &[&str], path: &str) {
        let status = git_command(dir, args, path).status().expect("git runs");
        assert!(status.success(), "git {args:?} in {}", dir.display());
    }

    #[test]
    fn runs_the_hooks_git_without_the_machine_s_configuration() {
        let command = git_command(Path::new("."), &["status"], "/usr/bin");
        let set: Vec<(&std::ffi::OsStr, Option<&std::ffi::OsStr>)> = command.get_envs().collect();
        for (name, value) in HERMETIC_GIT {
            assert!(
                set.contains(&(
                    std::ffi::OsStr::new(name),
                    Some(std::ffi::OsStr::new(value))
                )),
                "{name}={value}: {set:?}"
            );
        }
    }

    /// A stand-in for `cargo` that writes the git variables it received to `record`.
    fn stub_cargo(bin: &Path, record: &Path) {
        fs::create_dir_all(bin).expect("bin created");
        let script = bin.join("cargo");
        let body = format!(
            "#!/bin/sh\nenv | grep '^GIT_' | grep -v -e '^GIT_AUTHOR' -e '^GIT_COMMITTER' -e '^GIT_CONFIG_NOSYSTEM=' -e '^GIT_CONFIG_GLOBAL=' -e '^GIT_ATTR_NOSYSTEM=' > '{record}'\necho \"ARGS $*\" >> '{record}'\nexit 0\n",
            record = record.display()
        );
        fs::write(&script, body).expect("stub written");
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("stub executable");
    }

    /// The repository's own hooks, committed in `repo` under `.githooks` and enabled through
    /// `core.hooksPath`, as in the project: a relative hooks path is resolved in each worktree.
    fn install_hooks(repo: &Path, path: &str) {
        let hooks = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.githooks");
        let installed = repo.join(".githooks");
        fs::create_dir_all(&installed).expect("hooks dir");
        for hook in ["pre-push", "commit-msg"] {
            let target = installed.join(hook);
            let _bytes = fs::copy(hooks.join(hook), &target).expect("hook copied");
            fs::set_permissions(&target, fs::Permissions::from_mode(0o755))
                .expect("hook executable");
        }
        git(repo, &["config", "core.hooksPath", ".githooks"], path);
    }

    #[test]
    fn a_push_from_a_linked_worktree_passes_no_git_variable_to_the_check() {
        let root = scratch("push");
        let record = root.join("record.txt");
        let bin = root.join("bin");
        stub_cargo(&bin, &record);
        let path = format!(
            "{}:/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin",
            bin.display()
        );
        let main = root.join("main");
        fs::create_dir_all(&main).expect("main created");
        git(&main, &["init", "-q", "-b", "main"], &path);
        install_hooks(&main, &path);
        fs::write(main.join("a.txt"), "a\n").expect("file written");
        git(&main, &["add", "a.txt", ".githooks"], &path);
        git(
            &main,
            &["commit", "-q", "--no-verify", "-m", "docs: start"],
            &path,
        );
        let remote = root.join("remote.git");
        git(
            &root,
            &["init", "-q", "--bare", remote.to_str().expect("utf-8")],
            &path,
        );
        let worktree = root.join("worktree");
        git(
            &main,
            &[
                "worktree",
                "add",
                "-q",
                worktree.to_str().expect("utf-8"),
                "-b",
                "work",
            ],
            &path,
        );
        git(
            &worktree,
            &["push", "-q", remote.to_str().expect("utf-8"), "work"],
            &path,
        );
        let received = fs::read_to_string(&record).expect("the hook ran cargo");
        assert_eq!(local_variables(&received), Vec::<&str>::new(), "{received}");
        assert!(
            received
                .lines()
                .any(|line| line.starts_with("ARGS xtask pre-push ")
                    && line.ends_with(" refs/heads/work")
                    && line.split(' ').count() == 5),
            "each pushed commit with the remote ref it updates: {received}"
        );
        git(&worktree, &["tag", "v1.0.0"], &path);
        git(
            &worktree,
            &["push", "-q", remote.to_str().expect("utf-8"), "v1.0.0"],
            &path,
        );
        let tagged = fs::read_to_string(&record).expect("the hook ran cargo");
        assert!(
            tagged
                .lines()
                .any(|line| line.starts_with("ARGS xtask pre-push ")
                    && line.ends_with(" refs/tags/v1.0.0")),
            "a pushed tag is named: {tagged}"
        );
    }

    #[test]
    fn a_commit_from_a_linked_worktree_passes_no_git_variable_to_the_message_check() {
        let root = scratch("commit");
        let record = root.join("record.txt");
        let bin = root.join("bin");
        stub_cargo(&bin, &record);
        let path = format!(
            "{}:/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin",
            bin.display()
        );
        let main = root.join("main");
        fs::create_dir_all(&main).expect("main created");
        git(&main, &["init", "-q", "-b", "main"], &path);
        install_hooks(&main, &path);
        fs::write(main.join("a.txt"), "a\n").expect("file written");
        git(&main, &["add", "a.txt", ".githooks"], &path);
        git(
            &main,
            &["commit", "-q", "--no-verify", "-m", "docs: start"],
            &path,
        );
        let worktree = root.join("worktree");
        git(
            &main,
            &[
                "worktree",
                "add",
                "-q",
                worktree.to_str().expect("utf-8"),
                "-b",
                "work",
            ],
            &path,
        );
        fs::write(worktree.join("b.txt"), "b\n").expect("file written");
        git(&worktree, &["add", "b.txt"], &path);
        git(&worktree, &["commit", "-q", "-m", "docs: more"], &path);
        let received = fs::read_to_string(&record).expect("the hook ran cargo");
        assert_eq!(local_variables(&received), Vec::<&str>::new(), "{received}");
    }
}
