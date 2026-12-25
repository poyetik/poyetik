//! Runs the real `wgsl-test` binary: its usage, its exit codes, its problem lines and its
//! one error line, its usage hint followed as a user runs it, and a closed stdout.

#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    /// Runs the binary with `args` in the crate's `tests/fixtures/` directory, and returns
    /// its exit code, stdout and stderr.
    fn binary(args: &[&str]) -> (Option<i32>, String, String) {
        binary_in(&fixtures(), args)
    }

    /// Runs the binary with `args` in `dir`, and returns its exit code, stdout and stderr.
    fn binary_in(dir: &std::path::Path, args: &[&str]) -> (Option<i32>, String, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_wgsl-test"))
            .args(args)
            .current_dir(dir)
            .stdin(Stdio::null())
            .output()
            .expect("the binary runs");
        (
            output.status.code(),
            String::from_utf8(output.stdout).expect("UTF-8"),
            String::from_utf8(output.stderr).expect("UTF-8"),
        )
    }

    /// The directory of the fixtures.
    fn fixtures() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
    }

    /// The shared test matrix, a copy of the project's that xtask's copies gate keeps
    /// identical to it.
    // Unix only: read by the tests that follow a hint through a POSIX shell.
    #[cfg(unix)]
    const MATRIX: &str = include_str!("data/test-matrix.json");

    /// The matrix's value at `key`.
    // Unix only: read by the tests that follow a hint through a POSIX shell.
    #[cfg(unix)]
    fn matrix(key: &str) -> serde_json::Value {
        let matrix: serde_json::Value = serde_json::from_str(MATRIX).expect("valid JSON");
        matrix.get(key).expect("a key of the matrix").clone()
    }

    /// What opens a runnable hint: written in two pieces, so that the hints gate reads no
    /// hint here.
    // Unix only: read by the tests that follow a hint through a POSIX shell.
    #[cfg(unix)]
    const HINT_OPENING: &str = concat!("(see", ": ");

    /// The variables under which a test runs git without the machine's or the user's
    /// configuration: a copy of xtask's `HERMETIC_GIT`, which its hermetic git gate holds
    /// this file to. `GIT_CONFIG_GLOBAL` needs git 2.32 or later, an older git ignoring it
    /// silently (the preflight's refusal of an older git is #24 step 153).
    // Unix only: a POSIX shell, and `/dev/null` as git's configuration, which Windows lacks.
    #[cfg(unix)]
    const HERMETIC_GIT: [(&str, &str); 4] = [
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_ATTR_NOSYSTEM", "1"),
        ("XDG_CONFIG_HOME", "/dev/null"),
    ];

    /// The variables git sets for a hook that name one repository, removed so that the
    /// process running the tests leaks none in: a copy of xtask's `LOCAL_GIT_VARIABLES`,
    /// which its hermetic git gate holds this file to.
    // Unix only: a POSIX shell, and `/dev/null` as git's configuration, which Windows lacks.
    #[cfg(unix)]
    const LOCAL_GIT_VARIABLES: [&str; 14] = [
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

    /// Runs `command` in `dir` through a POSIX shell, as a user types it, git reading no
    /// configuration of the machine's or the user's ([`HERMETIC_GIT`]) and no setting of the
    /// process running the tests ([`LOCAL_GIT_VARIABLES`]).
    // Unix only: a POSIX shell, and `/dev/null` as git's configuration, which Windows lacks.
    #[cfg(unix)]
    fn shell(dir: &std::path::Path, command: &str) -> std::process::Output {
        let mut sh = Command::new("sh");
        let _hermetic = sh.args(["-c", command]).current_dir(dir).envs(HERMETIC_GIT);
        for variable in LOCAL_GIT_VARIABLES {
            let _without = sh.env_remove(variable);
        }
        sh.output().expect("sh runs")
    }

    /// A directory one test owns, removed with its files when dropped, whatever the test does.
    #[derive(Debug)]
    #[must_use = "the directory is removed when the guard is dropped"]
    struct Scratch(std::path::PathBuf);

    impl core::ops::Deref for Scratch {
        type Target = std::path::Path;

        fn deref(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // Nothing better can be done in a drop: a directory a test removed itself is gone.
            drop(std::fs::remove_dir_all(&self.0));
        }
    }

    /// A fresh, empty directory of its own outside the repository,
    /// `wgsl-test-<name>-<process id>` ([`Scratch`]): `name` keeps tests run at once apart.
    #[expect(
        clippy::disallowed_methods,
        reason = "the one place wgsl-test's binary tests name the temporary directory: the guard removes what it \
                  creates"
    )]
    fn scratch(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("wgsl-test-{name}-{}", std::process::id()));
        if let Err(error) = std::fs::remove_dir_all(&dir) {
            assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "clean start");
        }
        std::fs::create_dir_all(&dir).expect("a scratch directory");
        Scratch(dir)
    }

    #[test]
    fn removes_its_scratch_directory_whatever_the_test_does() {
        let kept = scratch("guard");
        std::fs::write(kept.join("file"), "kept").expect("a file in it");
        let dropped = kept.to_path_buf();
        drop(kept);
        assert!(!dropped.exists(), "removed with its files when dropped");
    }

    #[test]
    // Unix only: a POSIX shell, and `/dev/null` as git's configuration, which Windows lacks.
    #[cfg(unix)]
    fn follows_its_usage_hint_from_every_directory_of_a_repository() {
        // Finding A13-6 of the second deep review of WGSL block 1 (#46): the hint was only
        // compared as text. Followed here as a user runs it, from the root and from below it
        // of a repository whose path holds a space and a quote, `cargo run` standing for this
        // binary run where the hint runs.
        let repository = matrix("hint_repository");
        let root = scratch(repository.as_str().expect("a name"));
        let made = shell(&root, "git init --quiet");
        assert!(made.status.success(), "{made:?}");
        let (code, _, err) = binary_in(&root, &["run"]);
        assert_eq!(code, Some(2_i32), "{err}");
        let (_, hint) = err.split_once(HINT_OPENING).expect("a hint");
        // Up to the parenthesis that closes the hint, `$(…)` inside it kept.
        let mut depth = 0_i32;
        let end = hint
            .find(|character| {
                depth += i32::from(character == '(') - i32::from(character == ')');
                depth < 0_i32
            })
            .expect("its end");
        let command = hint.get(..end).expect("a command");
        let cargo = format!(
            "cargo() {{ [ \"$*\" = \"run --manifest-path $(git rev-parse --show-toplevel)/tooling/wgsl/wgsl-test/Cargo.toml -- help\" ] && '{}' help; }}; ",
            env!("CARGO_BIN_EXE_wgsl-test").replace('\'', r"'\''")
        );
        let directories = matrix("hint_directories");
        let directories = directories.as_array().expect("directories");
        assert!(!directories.is_empty(), "directories to run it from");
        for directory in directories {
            let below = root.join(directory.as_str().expect("a directory"));
            std::fs::create_dir_all(&below).expect("a subdirectory");
            let followed = shell(&below, &format!("{cargo}{command}"));
            let out = String::from_utf8(followed.stdout).expect("UTF-8");
            assert_eq!(
                (followed.status.code(), followed.stderr.as_slice()),
                (Some(0_i32), b"".as_slice()),
                "{directory}: {command}"
            );
            assert!(
                out.starts_with("usage: wgsl-test <command>\n"),
                "{directory}: {out}"
            );
        }
    }

    #[test]
    fn validates_every_fixture_its_tier_declared_but_the_two_invalid_on_purpose() {
        // The light review of the fixes of the fourth deep review of the WGSL proof suite: two
        // seeds of the fuzz corpus declared no tier, which only the full check's shader step
        // refused. Every fixture is read here, so that a file added without its tier fails the
        // crate's own tests.
        let mut names: Vec<String> = std::fs::read_dir(fixtures())
            .expect("the fixtures")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .into_string()
                    .expect("a UTF-8 name")
            })
            .filter(|name| {
                std::path::Path::new(name)
                    .extension()
                    .is_some_and(|extension| extension == "wgsl")
            })
            .collect();
        names.sort();
        for seed in [
            "let-chain.wgsl",
            "nested-index.wgsl",
            "valid.wgsl",
            "xid-word.wgsl",
        ] {
            assert!(
                names.iter().any(|name| name == seed),
                "{seed} read: {names:?}"
            );
        }
        // Each output whole: a valid fixture, its tier declared, prints nothing; each invalid
        // one its refusal, at its place, and the summary.
        let summary = "error: 1 of 1 file(s) refused, listed above\n";
        for name in &names {
            let expected = match name.as_str() {
                "endless.wgsl" => (
                    Some(1_i32),
                    "endless.wgsl:6:5: invalid: a loop with no way out (no break of its own, \
                     break if or return), which WGSL refuses as obviously infinite\n",
                    summary,
                ),
                "invalid.wgsl" => (
                    Some(1_i32),
                    "invalid.wgsl:5:12: invalid: Function [0] 'f' is invalid: The `return` \
                     expression Some([0]) does not match the declared return type Some([0]): at \
                     `1u`\n",
                    summary,
                ),
                _ => (Some(0_i32), "", ""),
            };
            let (code, out, err) = binary(&["validate", name]);
            assert_eq!((code, out.as_str(), err.as_str()), expected, "{name}");
        }
    }

    #[test]
    fn prints_its_usage_and_refuses_a_usage_error_with_code_2() {
        let (code, out, err) = binary(&["help"]);
        assert_eq!((code, err.as_str()), (Some(0_i32), ""), "help succeeds");
        assert!(out.starts_with("usage: wgsl-test <command>\n"), "{out}");
        assert_eq!(
            binary(&["run"]),
            (
                Some(2_i32),
                String::new(),
                "error: unknown command \"run\" (see: cargo run --manifest-path \"$(git rev-parse --show-toplevel)/tooling/wgsl/wgsl-test/Cargo.toml\" -- help)\n".to_owned()
            ),
            "one error line, exit code 2"
        );
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let output = Command::new(env!("CARGO_BIN_EXE_wgsl-test"))
                .arg("validate")
                .arg(std::ffi::OsStr::from_bytes(b"valid\xff.wgsl"))
                .current_dir(fixtures())
                .output()
                .expect("the binary runs");
            assert_eq!(
                (
                    output.status.code(),
                    String::from_utf8(output.stdout).expect("UTF-8"),
                    String::from_utf8(output.stderr).expect("UTF-8")
                ),
                (
                    Some(2_i32),
                    String::new(),
                    "error: argument 2 is not valid UTF-8 (see: cargo run --manifest-path \"$(git rev-parse --show-toplevel)/tooling/wgsl/wgsl-test/Cargo.toml\" -- help)\n".to_owned()
                ),
                "an argument that is not UTF-8, a usage error rather than another file read"
            );
        }
    }

    #[test]
    fn refuses_a_file_not_utf_8_and_one_too_large_each_on_its_line() {
        // The too-large file is sparse: refused by what its handle says, nothing of it read
        // (finding D13-n3 of the second deep review of WGSL block 1).
        let dir = scratch("unreadable");
        std::fs::write(dir.join("latin.wgsl"), b"fn f() {}\n// caf\xe9\n").expect("a file");
        std::fs::File::create(dir.join("large.wgsl"))
            .and_then(|file| file.set_len(4_294_967_296))
            .expect("a sparse file one byte past the bound");
        assert_eq!(
            binary_in(&dir, &["validate", "latin.wgsl", "large.wgsl"]),
            (
                Some(1_i32),
                "latin.wgsl: cannot read: not UTF-8: byte 0xe9 at line 2, column 7\n\
                 large.wgsl: cannot read: larger than 4294967295 bytes, more than naga's 32-bit \
                 positions address\n"
                    .to_owned(),
                "error: 2 of 2 file(s) refused, listed above\n".to_owned()
            ),
            "each refusal whole, in the tool's position"
        );
    }

    #[test]
    fn accepts_a_valid_file_silently() {
        assert_eq!(
            binary(&["validate", "valid.wgsl"]),
            (Some(0_i32), String::new(), String::new()),
            "nothing to say"
        );
    }

    #[test]
    fn says_each_refused_file_on_stdout_then_one_error_line_with_code_1() {
        let (code, out, err) = binary(&["validate", "invalid.wgsl", "valid.wgsl", "missing.wgsl"]);
        assert_eq!(code, Some(1_i32), "{out}{err}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2, "one line per refused file: {out}");
        assert_eq!(
            lines.first().copied(),
            Some(
                "invalid.wgsl:5:12: invalid: Function [0] 'f' is invalid: The `return` expression \
                 Some([0]) does not match the declared return type Some([0]): at `1u`"
            ),
            "the invalid file at the expression at fault, whole (finding A5-10 of the second \
             deep review of WGSL block 1)"
        );
        assert!(
            lines
                .get(1)
                .is_some_and(|line| line.starts_with("missing.wgsl: cannot read: ")),
            "the missing file: {out}"
        );
        assert_eq!(
            err, "error: 2 of 3 file(s) refused, listed above\n",
            "one summary line"
        );
    }

    /// A pipe in a scratch directory of its own, named for `name`: the directory, which
    /// removes it when dropped, and the pipe's path.
    #[cfg(unix)]
    fn a_pipe(name: &str) -> (Scratch, String) {
        let dir = scratch(name);
        let pipe = dir.join("p");
        let made = Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .expect("mkfifo runs");
        assert!(made.success(), "a pipe made");
        let path = pipe.to_str().expect("a path of UTF-8").to_owned();
        (dir, path)
    }

    #[cfg(unix)]
    #[test]
    fn opens_a_pipe_no_one_writes_to_at_once_and_refuses_it_by_its_handle() {
        // Opened as the command line opens a file: without waiting, so that a pipe with no
        // writer opens at once (a wait here would be the regression), then refused by what
        // the opened handle is (finding D5-n4 of the second deep review of WGSL block 1).
        let (_dir, path) = a_pipe("open");
        let file = wgsl_test::cli::opened(&path).expect("opened at once, with no writer");
        let found = file.metadata().expect("its handle's metadata");
        assert_eq!(
            wgsl_test::cli::readable(found.is_file(), found.len())
                .map_err(|refused| refused.to_string()),
            Err("not a regular file".to_owned()),
            "refused by its handle"
        );
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_pipe_by_its_handle_whoever_writes_to_it() {
        // A writer waits on the pipe whatever the binary does: released by the binary's open
        // or, after it, by this test's, which it keeps until the writer is done, so that the
        // test never waits for ever, an open that waits for a writer included.
        let (_dir, path) = a_pipe("refuse");
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                drop(
                    std::fs::OpenOptions::new()
                        .write(true)
                        .open(&path)
                        .expect("opened for writing"),
                );
            });
            assert_eq!(
                binary(&["validate", &path]),
                (
                    Some(1_i32),
                    format!("{path}: cannot read: not a regular file\n"),
                    "error: 1 of 1 file(s) refused, listed above\n".to_owned()
                ),
                "refused by what the opened handle is"
            );
            let reader = wgsl_test::cli::opened(&path).expect("opened for reading");
            writer.join().expect("the writer released");
            drop(reader);
        });
    }

    #[test]
    fn refuses_what_is_no_regular_file() {
        // On Windows the directory holds `cli::opened`'s `FILE_FLAG_BACKUP_SEMANTICS`: without
        // it, the open itself is refused ("Access is denied").
        let mut files = vec!["."];
        if cfg!(unix) {
            // Read, it would be an empty source, which is valid.
            files.push("/dev/null");
        }
        for file in files {
            assert_eq!(
                binary(&["validate", file]),
                (
                    Some(1_i32),
                    format!("{file}: cannot read: not a regular file\n"),
                    "error: 1 of 1 file(s) refused, listed above\n".to_owned()
                ),
                "{file}"
            );
        }
    }

    #[test]
    fn keeps_its_exit_code_when_stdout_is_closed() {
        // The read end is closed before the binary starts: every write it makes to stdout
        // gets a broken pipe, whichever process runs first.
        let (reader, writer) = std::io::pipe().expect("a pipe");
        drop(reader);
        let output = Command::new(env!("CARGO_BIN_EXE_wgsl-test"))
            .args(["validate", "invalid.wgsl", "invalid.wgsl", "invalid.wgsl"])
            .current_dir(fixtures())
            .stdin(Stdio::null())
            .stdout(writer)
            .stderr(Stdio::piped())
            .output()
            .expect("the binary runs");
        let err = String::from_utf8(output.stderr).expect("UTF-8");
        assert_eq!(
            output.status.code(),
            Some(1_i32),
            "the work's own code: {err}"
        );
        assert_eq!(
            err, "error: 3 of 3 file(s) refused, listed above\n",
            "the summary, the closed stdout no error"
        );
    }
}
