//! Runs the real `visual-cli` binary on the repository's visual conformance corpus.

#![forbid(unsafe_code)]

extern crate alloc;

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::Path;
    use std::process::{Command, Output, Stdio};

    use visual_testkit::matrix::{HINT_DIRECTORIES, HINT_REPOSITORY, HINT_STAGED};

    /// A directory of one test below the system's temporary directory, removed with
    /// everything in it when the guard is dropped: when the test returns or unwinds, a failing
    /// test or a panicking mutant included. A test process killed (a mutant stopped at its
    /// timeout) or aborted runs no drop and leaves it; the next test of the same name in a
    /// process of the same id removes it when it starts.
    #[derive(Debug)]
    #[must_use = "the directory is removed when the guard is dropped"]
    struct Scratch(std::path::PathBuf);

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

    /// A fresh, empty directory for one test, `visual-cli-<name>-<process id>` ([`Scratch`]).
    #[expect(
        clippy::disallowed_methods,
        reason = "the one place visual-cli's binary tests name the temporary directory: the \
                  guard removes what it creates"
    )]
    fn scratch(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("visual-cli-{name}-{}", std::process::id()));
        if let Err(error) = std::fs::remove_dir_all(&dir) {
            assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "clean start");
        }
        std::fs::create_dir_all(&dir).expect("scratch directory");
        Scratch(dir)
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
            .downcast::<std::path::PathBuf>()
            .expect("the path");
        assert!(!left.exists(), "removed when the test unwinds");
    }

    /// The repository's visual conformance corpus.
    fn corpus() -> String {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance/visual")
            .display()
            .to_string()
    }

    /// Runs the binary with `args`.
    fn visual_cli(args: &[&OsStr]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_visual-cli"))
            .args(args)
            .output()
            .expect("the binary runs")
    }

    /// Checks the command-line contract for an error: exit `code`, nothing on stdout, and
    /// exactly the line `expected` on stderr.
    fn assert_error(output: &Output, code: i32, expected: &str) {
        assert_eq!(output.status.code(), Some(code), "exit code of {expected}");
        assert!(output.stdout.is_empty(), "nothing on stdout for {expected}");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            format!("{expected}\n"),
            "one error line"
        );
    }

    #[test]
    fn checks_the_repository_corpus() {
        // Every case but the largest image, 2^25 pixels: unoptimized, as tests build, it costs
        // most of the corpus's time (about 15 s of 18); `cargo xtask check` checks the whole
        // corpus with an optimized build ("Visual conformance (native)").
        let largest = "square-largest-image-at-50";
        let dir = scratch("corpus");
        std::fs::create_dir_all(dir.join("cases")).expect("cases directory");
        for entry in std::fs::read_dir(Path::new(&corpus()).join("cases")).expect("the cases") {
            let path = entry.expect("an entry").path();
            // Only case files: a file manager's `.DS_Store`, which git ignores, is none.
            if path.extension() == Some(OsStr::new("json"))
                && path.file_stem() != Some(OsStr::new(largest))
            {
                let name = path.file_name().expect("a file name");
                let copied = std::fs::copy(&path, dir.join("cases").join(name)).expect("copied");
                assert!(copied > 0, "{} copied", path.display());
            }
        }
        let references = std::fs::read_to_string(Path::new(&corpus()).join("references.json"))
            .expect("the references");
        let (removed, kept): (Vec<&str>, Vec<&str>) = references
            .lines()
            .partition(|line| line.contains(&format!("\"{largest}\"")));
        let mut kept = kept.join("\n");
        kept.push('\n');
        assert!(
            matches!(removed.as_slice(), [line] if line.ends_with(',')),
            "one reference left out, the largest image's, not the last line (a comma after \
             it): {removed:?}"
        );
        std::fs::write(dir.join("references.json"), kept).expect("written");
        let display = std::fs::copy(
            Path::new(&corpus()).join("display.json"),
            dir.join("display.json"),
        )
        .expect("the display corpus copied");
        assert!(display > 0, "the display corpus copied");
        let output = visual_cli(&[OsStr::new("check"), dir.as_os_str()]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let said = String::from_utf8_lossy(&output.stdout);
        let mut cases: Vec<String> = std::fs::read_dir(Path::new(&corpus()).join("cases"))
            .expect("the cases")
            .filter_map(|entry| {
                let name = entry.expect("an entry").file_name();
                name.to_string_lossy()
                    .strip_suffix(".json")
                    .map(str::to_owned)
            })
            .collect();
        cases.sort();
        let reference_names: Vec<String> =
            serde_json::from_str::<alloc::collections::BTreeMap<String, String>>(&references)
                .expect("the references")
                .into_keys()
                .collect();
        assert_eq!(
            cases, reference_names,
            "every case of the corpus has its reference"
        );
        cases.retain(|name| name != largest);
        // Then the display corpus, the repository's file the native encoding gives.
        cases.push("display.json".to_owned());
        let checked: Vec<&str> = said
            .lines()
            .map(|line| {
                line.strip_prefix("ok       ")
                    .and_then(|rest| rest.split_once(' '))
                    .map_or("", |(name, _)| name)
            })
            .collect();
        assert_eq!(
            checked, cases,
            "every case passes, each once, in order: {said}"
        );
        assert!(output.stderr.is_empty(), "nothing on stderr");
    }

    #[test]
    fn fails_with_exit_code_1_and_one_line_when_a_reference_differs() {
        let dir = scratch("wrong");
        std::fs::create_dir_all(dir.join("cases")).expect("cases directory");
        let case = Path::new(&corpus()).join("cases/square-320x180-at-60.json");
        let copied = std::fs::copy(case, dir.join("cases/square.json")).expect("copied");
        assert!(copied > 0, "the case is copied");
        std::fs::write(dir.join("references.json"), "{\n  \"square\": \"0\"\n}\n")
            .expect("references");
        let display = std::fs::copy(
            Path::new(&corpus()).join("display.json"),
            dir.join("display.json"),
        )
        .expect("the display corpus copied");
        assert!(display > 0, "the display corpus copied");
        let output = visual_cli(&[OsStr::new("check"), dir.as_os_str()]);
        assert_eq!(output.status.code(), Some(1_i32), "a failure");
        let rendered = visual_cli(&[
            OsStr::new("render"),
            dir.join("cases/square.json").as_os_str(),
        ]);
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).lines().next(),
            Some(
                format!(
                    "MISMATCH square: {}, reference 0",
                    String::from_utf8_lossy(&rendered.stdout).trim_end()
                )
                .as_str()
            ),
            "the case named on stdout, with both hashes"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            format!(
                "error: 1 problem(s), listed above; when the renders are meant to change, \
                 bless rewrites the references and display.json (see: cargo run -p visual-cli -- bless {})\n",
                dir.display()
            ),
            "one error line, and how to accept the change if it is meant"
        );
    }

    /// What opens a runnable hint: written in two pieces, so that the hints gate reads no
    /// hint here.
    const HINT_OPENING: &str = concat!("(see", ": ");

    /// The command of every runnable hint in `text`, [`HINT_OPENING`] to its closing
    /// parenthesis: the paths it names hold none.
    fn hint_commands(text: &str) -> Vec<String> {
        text.split(HINT_OPENING)
            .skip(1)
            .map(|after| {
                let (command, _) = after.split_once(')').expect("the hint's end");
                command.to_owned()
            })
            .collect()
    }

    /// The command of the first runnable hint in `text`.
    fn hint_command(text: &str) -> String {
        hint_commands(text)
            .into_iter()
            .next()
            .expect("a runnable hint")
    }

    /// The variables under which a test runs git without the machine's or the user's
    /// configuration (a `core.autocrlf` of the user's would write the restored file with
    /// other line ends): a copy of xtask's `HERMETIC_GIT`, which its hermetic git gate holds
    /// this file to. `GIT_CONFIG_GLOBAL` needs git 2.32 or later, an older git ignoring it
    /// silently (the preflight's refusal of an older git is #24 step 153).
    const HERMETIC_GIT: [(&str, &str); 4] = [
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_ATTR_NOSYSTEM", "1"),
        ("XDG_CONFIG_HOME", "/dev/null"),
    ];

    /// The variables git sets for a hook that name one repository, removed so that the
    /// process running the tests (a hook's `GIT_DIR`) leaks none in: a copy of xtask's
    /// `LOCAL_GIT_VARIABLES`, which its hermetic git gate holds this file to.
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
    fn shell(dir: &Path, command: &str) -> Output {
        let mut sh = Command::new("sh");
        let _hermetic = sh.args(["-c", command]).current_dir(dir).envs(HERMETIC_GIT);
        for variable in LOCAL_GIT_VARIABLES {
            let _without = sh.env_remove(variable);
        }
        sh.output().expect("sh runs")
    }

    /// Runs the command of a hint in `dir` as a user types it ([`shell`]), `cargo run -p
    /// visual-cli --` being the binary tested: no scratch repository holds the workspace.
    fn follow(dir: &Path, command: &str) -> Output {
        shell(
            dir,
            &format!(
                "cargo() {{ [ \"$1 $2 $3 $4\" = 'run -p visual-cli --' ] && shift 4 && '{}' \"$@\"; }}; {command}",
                env!("CARGO_BIN_EXE_visual-cli")
            ),
        )
    }

    /// A repository ([`HINT_REPOSITORY`], `name` keeping tests run at once apart) holding
    /// `corpus/`, one case blessed, committed.
    fn committed_corpus(name: &str) -> Scratch {
        let root = scratch(&format!("{HINT_REPOSITORY} {name}"));
        let dir = root.join("corpus");
        std::fs::create_dir_all(dir.join("cases")).expect("cases directory");
        let case = Path::new(&corpus()).join("cases/square-one-column-at-1000.json");
        let copied = std::fs::copy(case, dir.join("cases/column.json")).expect("copied");
        assert!(copied > 0, "the case is copied");
        let blessed = follow(&root, "cargo run -p visual-cli -- bless corpus");
        assert!(blessed.status.success(), "{blessed:?}");
        let git = "git -c user.name=t -c user.email=t@t";
        let made = shell(
            &root,
            &format!("{git} init --quiet && {git} add corpus && {git} commit --quiet -m held"),
        );
        assert!(made.status.success(), "{made:?}");
        root
    }

    /// What `check` says of the corpus of `root`, its stdout then its stderr, and whether it
    /// passes.
    fn checked(root: &Path) -> (String, bool) {
        let output = follow(root, "cargo run -p visual-cli -- check corpus");
        let said = [output.stdout, output.stderr].concat();
        (
            String::from_utf8(said).expect("UTF-8"),
            output.status.success(),
        )
    }

    #[test]
    fn loses_no_untracked_file_by_a_hint() {
        // Findings H7-8 of the fifth deep review of visual block 2 (#34) and K13-3 of the
        // sixth: a directory in a file's place was told to be made readable, then to be
        // removed, with a restore which deletes the directory and what it holds. Every hint of
        // the output, followed, leaves the directory's untracked file; the directory moved
        // away, the hints lead to a passing check.
        let root = committed_corpus("untracked");
        for file in ["corpus/references.json", "corpus/display.json"] {
            let place = root.join(file);
            std::fs::remove_file(&place).expect("removed");
            std::fs::create_dir(&place).expect("a directory in its place");
            std::fs::write(place.join("untracked"), "kept").expect("written");
            let (said, passed) = checked(&root);
            assert!(!passed, "{said}");
            let hints = hint_commands(&said);
            assert!(!hints.is_empty(), "{said}");
            for hint in hints {
                let followed = follow(&root, &hint);
                assert!(
                    std::fs::read(place.join("untracked")).is_ok_and(|held| held == b"kept"),
                    "{hint}: {followed:?}"
                );
            }
            std::fs::rename(&place, root.join("moved away")).expect("moved away");
            let (missing, _) = checked(&root);
            let restored = follow(&root, &hint_command(&missing));
            assert!(restored.status.success(), "{missing}: {restored:?}");
            let (again, restored_passes) = checked(&root);
            assert!(restored_passes, "{file}: {again}");
            std::fs::remove_dir_all(root.join("moved away")).expect("removed");
        }
    }

    #[test]
    fn restores_a_corpus_file_by_the_hint_it_gives() {
        // Findings H1-1, H14-3 and H1-7 of the fifth deep review of visual block 2 (#34): the hint
        // restored from the index, from the root only. K5-5 of the sixth: the first hint of a
        // damaged file alone was followed. A repository whose path holds a space and a quote
        // holds a blessed corpus, each file then damaged or removed, staged or not: every hint
        // the check names, its status lines' and its summary's, run through a shell from every
        // directory of the shared test matrix, makes the check pass.
        let root = committed_corpus("restored");
        for directory in HINT_DIRECTORIES {
            let below = root.join(directory);
            std::fs::create_dir_all(&below).expect("a subdirectory");
            for stage in HINT_STAGED {
                for (file, removed) in [
                    ("corpus/references.json", false),
                    ("corpus/references.json", true),
                    ("corpus/display.json", false),
                    ("corpus/display.json", true),
                ] {
                    let damage = || {
                        if removed {
                            std::fs::remove_file(root.join(file)).expect("removed");
                        } else {
                            std::fs::write(root.join(file), "{}").expect("damaged");
                        }
                        if stage {
                            let added = shell(&root, "git add corpus");
                            assert!(added.status.success(), "{added:?}");
                        }
                        let (said, passed) = checked(&root);
                        assert!(!passed, "{said}");
                        hint_commands(&said)
                    };
                    let hints = damage();
                    assert!(
                        hints
                            .iter()
                            .any(|hint| hint.starts_with("git checkout HEAD -- '/"))
                            && hints.iter().any(|hint| hint.contains(" bless ")),
                        "{hints:?}"
                    );
                    for hint in &hints {
                        if checked(&root).1 {
                            assert_eq!(&damage(), &hints, "the same damage");
                        }
                        let done = follow(&below, hint);
                        assert!(done.status.success(), "{hint}: {done:?}");
                        let (said, passed) = checked(&root);
                        assert!(passed, "{hint}, from {directory:?}, staged {stage}: {said}");
                    }
                }
            }
        }
    }

    #[test]
    fn blesses_then_checks_a_copy_of_the_corpus() {
        let dir = scratch("bless");
        std::fs::create_dir_all(dir.join("cases")).expect("cases directory");
        let case = Path::new(&corpus()).join("cases/square-one-column-at-1000.json");
        let copied = std::fs::copy(case, dir.join("cases/column.json")).expect("copied");
        assert!(copied > 0, "the case is copied");
        let output = visual_cli(&[OsStr::new("bless"), dir.as_os_str()]);
        assert_eq!(output.status.code(), Some(0_i32), "blessed: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!(
                "wrote    1 reference(s) to {}\nwrote    {} pixel(s) to {}\n",
                dir.join("references.json").display(),
                visual_cli::display_corpus().len(),
                dir.join("display.json").display()
            ),
            "says what it wrote"
        );
        let checked = visual_cli(&[OsStr::new("check"), dir.as_os_str()]);
        assert_eq!(
            (
                checked.status.code(),
                String::from_utf8_lossy(&checked.stderr)
            ),
            (Some(0_i32), "".into()),
            "then checked"
        );
    }

    #[test]
    fn prints_the_hash_of_one_case() {
        let case = Path::new(&corpus()).join("cases/square-320x180-at-60.json");
        let output = visual_cli(&[OsStr::new("render"), case.as_os_str()]);
        assert_eq!(output.status.code(), Some(0_i32), "rendered: {output:?}");
        let said = String::from_utf8_lossy(&output.stdout);
        let references =
            std::fs::read_to_string(Path::new(&corpus()).join("references.json")).expect("read");
        let reference = references
            .lines()
            .find_map(|line| line.trim().strip_prefix("\"square-320x180-at-60\": \""))
            .and_then(|rest| rest.split_once('"'))
            .map(|(hash, _)| format!("{hash}\n"));
        assert_eq!(
            Some(said.into_owned()),
            reference,
            "the reference hash of that case, on one line"
        );
    }

    #[test]
    fn refuses_bad_command_lines_with_one_error_line_and_exit_code_2() {
        for (args, reason) in [
            (&[][..], "no command"),
            (&["chek"][..], "unknown command \"chek\""),
            (&["check"][..], "check expects <dir>"),
        ] {
            let os_args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
            assert_error(
                &visual_cli(&os_args),
                2,
                &format!("error: {reason} (see: cargo run -p visual-cli -- help)"),
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            assert_error(
                &visual_cli(&[OsStr::new("render"), OsStr::from_bytes(b"case\xff.json")]),
                2,
                "error: argument 2 is not valid UTF-8 (see: cargo run -p visual-cli -- help)",
            );
        }
    }

    #[test]
    fn reads_a_case_to_one_line_of_its_values_or_refuses_it_on_one_error_line() {
        let case = format!("{}/cases/square-320x180-at-60.json", corpus());
        let output = visual_cli(&[OsStr::new("read"), OsStr::new(&case)]);
        assert_eq!(output.status.code(), Some(0_i32), "a valid case is read");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "{\"rate\":[60,1],\"width\":320,\"height\":180,\"first\":0,\"images\":120,\"square\":{\"side\":21845,\"cycle\":[2,1]}}\n",
            "its values, on one line of stdout"
        );
        assert!(output.stderr.is_empty(), "nothing on stderr");
        let invalid = format!("{}/invalid/cases/cycle-0.json", corpus());
        let refused = visual_cli(&[OsStr::new("read"), OsStr::new(&invalid)]);
        assert_eq!(
            refused.status.code(),
            Some(1_i32),
            "an invalid case is refused"
        );
        assert!(refused.stdout.is_empty(), "nothing on stdout");
        assert_eq!(
            String::from_utf8_lossy(&refused.stderr),
            format!(
                "error: {invalid}: square: cycle: invalid duration 0/1 s: a reduced, nonzero \
                 fraction is required\n"
            ),
            "one error line naming the file and its fault"
        );
    }

    #[test]
    fn fails_with_exit_code_1_naming_the_file() {
        assert_error(
            &visual_cli(&[OsStr::new("render"), OsStr::new("missing.json")]),
            1,
            "error: cannot read missing.json: No such file or directory (os error 2)",
        );
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_device_as_a_case_file_instead_of_reading_it() {
        assert_error(
            &visual_cli(&[OsStr::new("render"), OsStr::new("/dev/zero")]),
            1,
            "error: cannot read /dev/zero: not a regular file",
        );
    }

    #[test]
    fn prints_the_usage_on_stdout_for_help() {
        let output = visual_cli(&[OsStr::new("help")]);
        assert!(output.status.success(), "help succeeds");
        assert!(
            String::from_utf8_lossy(&output.stdout).starts_with("usage: visual-cli <command>\n"),
            "the usage, on stdout"
        );
        assert!(output.stderr.is_empty(), "nothing on stderr");
    }

    /// A scratch corpus of the two small cases `succeeds_when_nobody_reads_its_output` uses.
    fn small_corpus(name: &str) -> Scratch {
        let dir = scratch(name);
        std::fs::create_dir_all(dir.join("cases")).expect("cases directory");
        for case in ["square-one-column-at-1000", "square-320x180-at-60"] {
            let from = Path::new(&corpus()).join(format!("cases/{case}.json"));
            let copied =
                std::fs::copy(from, dir.join(format!("cases/{case}.json"))).expect("copied");
            assert!(copied > 0, "the case is copied");
        }
        dir
    }

    #[test]
    fn exports_a_corpus_into_a_directory_it_creates() {
        let dir = small_corpus("export");
        let out = dir.join("missing").join("out");
        let output = visual_cli(&[OsStr::new("export"), dir.as_os_str(), out.as_os_str()]);
        assert_eq!(output.status.code(), Some(0_i32), "exported: exit code 0");
        assert!(output.stderr.is_empty(), "no error line");
        let said = String::from_utf8_lossy(&output.stdout).into_owned();
        for (case, images, width, height) in [
            ("square-one-column-at-1000", 50_u64, 1_u64, 64_u64),
            ("square-320x180-at-60", 120, 320, 180),
        ] {
            let file = out.join(format!("{case}.rgba32f"));
            assert_eq!(
                std::fs::metadata(&file).map(|meta| meta.len()).ok(),
                Some(images * width * height * 16),
                "{case}: every value of every image, 16 bytes a pixel"
            );
            assert!(
                said.contains(&format!(
                    "{case}: {images} image(s) of {width}x{height} to {}",
                    file.display()
                )),
                "{case}: its wrote line, in {said}"
            );
        }
        assert_eq!(said.lines().count(), 2, "one line per case");
        let invalid = dir.join("cases").join("square-zero.json");
        std::fs::write(&invalid, "{}").expect("an invalid case");
        let refused = visual_cli(&[OsStr::new("export"), dir.as_os_str(), out.as_os_str()]);
        assert_eq!(
            refused.status.code(),
            Some(1_i32),
            "an invalid case: exit code 1"
        );
        assert!(refused.stdout.is_empty(), "nothing written, nothing said");
        let error = String::from_utf8_lossy(&refused.stderr).into_owned();
        assert!(
            error.starts_with(&format!("error: {}: ", invalid.display()))
                && error.lines().count() == 1,
            "one error line naming the case: {error}"
        );
    }

    #[test]
    fn succeeds_when_nobody_reads_its_output() {
        // Two small cases, so that the check writes several lines: the whole corpus would
        // only cost time (`checks_the_repository_corpus` renders it).
        let dir = scratch("unread");
        std::fs::create_dir_all(dir.join("cases")).expect("cases directory");
        for name in ["square-one-column-at-1000", "square-320x180-at-60"] {
            let case = Path::new(&corpus()).join(format!("cases/{name}.json"));
            let copied =
                std::fs::copy(case, dir.join(format!("cases/{name}.json"))).expect("copied");
            assert!(copied > 0, "the case is copied");
        }
        assert!(
            visual_cli(&[OsStr::new("bless"), dir.as_os_str()])
                .status
                .success(),
            "blessed"
        );
        // The read end is closed before the binary writes: every write gets a broken pipe.
        let (reader, writer) = std::io::pipe().expect("a pipe");
        drop(reader);
        let output = Command::new(env!("CARGO_BIN_EXE_visual-cli"))
            .arg("check")
            .arg(dir.as_os_str())
            .stdout(writer)
            .stderr(Stdio::piped())
            .output()
            .expect("the binary runs");
        assert_eq!(
            output.status.code(),
            Some(0_i32),
            "the check passed: exit code 0"
        );
        assert!(output.stderr.is_empty(), "no error line");
        // And the export, whose lines say what it wrote.
        let (closed, export_writer) = std::io::pipe().expect("a pipe");
        drop(closed);
        let exported = Command::new(env!("CARGO_BIN_EXE_visual-cli"))
            .arg("export")
            .arg(dir.as_os_str())
            .arg(dir.join("out").as_os_str())
            .stdout(export_writer)
            .stderr(Stdio::piped())
            .output()
            .expect("the binary runs");
        assert_eq!(exported.status.code(), Some(0_i32), "exported: exit code 0");
        assert!(exported.stderr.is_empty(), "no error line from the export");
    }
}
