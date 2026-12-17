//! Tests of the commands, with an in-memory file system, and of the real one.

use alloc::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::{
    BestEffort, CliError, Disk, Files, MAX_CASE_BYTES, MAX_MESSAGE_CHARS, MAX_REFERENCES_BYTES,
    USAGE, arguments, display_corpus, parse_case, run,
};
use crate::cli::Seams;
use crate::display::display_text;
use visual_core::{Holding, Image, ImageSize, VisualError};

/// A small valid case.
const SMALL: &str = r#"{"rate": [24000, 1001], "width": 17, "height": 9, "first": 3, "images": 5,
  "square": {"side": 40000, "cycle": [1001, 1000]}}"#;

/// Another valid case, at another rate and size.
const OTHER: &str = r#"{"rate": [60, 1], "width": 4, "height": 3, "first": 0, "images": 2,
  "square": {"side": 65536, "cycle": [1, 2]}}"#;

/// Files kept in memory.
#[derive(Debug, Default)]
struct Memory {
    /// The files, by path.
    files: BTreeMap<PathBuf, Vec<u8>>,
    /// A path whose reads fail.
    unreadable: Option<(PathBuf, io::ErrorKind)>,
    /// Whether every write fails.
    read_only: bool,
    /// A path whose writes fail.
    unwritable: Option<PathBuf>,
    /// A path whose appends fail, its writes taken.
    unappendable: Option<PathBuf>,
    /// The directories created, besides those that hold a file.
    dirs: BTreeSet<PathBuf>,
    /// Whether every directory's creation fails.
    no_dirs: bool,
    /// The length of every append, in order.
    appends: Vec<usize>,
    /// The length of every append refused, in order.
    refused_appends: Vec<usize>,
}

impl Memory {
    /// Files holding `entries`, each a path and its text.
    fn with(entries: &[(&str, &str)]) -> Self {
        let mut memory = Self::default();
        for (path, text) in entries {
            drop(
                memory
                    .files
                    .insert(PathBuf::from(path), text.as_bytes().to_vec()),
            );
        }
        memory
    }

    /// Whether `dir` is a directory the memory holds, as a real file system would: the current
    /// one (the empty path), one created, or one above a file or a directory it holds.
    fn holds_dir(&self, dir: &Path) -> bool {
        dir.as_os_str().is_empty()
            || self.dirs.iter().any(|held| held.starts_with(dir))
            || self
                .files
                .keys()
                .any(|file| file.parent().is_some_and(|parent| parent.starts_with(dir)))
    }

    /// The text of the file at `path`.
    fn text(&self, path: &str) -> String {
        String::from_utf8(self.files.get(Path::new(path)).cloned().expect("a file")).expect("UTF-8")
    }
}

impl Files for Memory {
    /// Refuses a file larger than `limit` like [`Disk`], with a message naming the limit.
    fn read(&mut self, path: &Path, limit: usize) -> io::Result<String> {
        if let Some((_, kind)) = self.unreadable.as_ref().filter(|(at, _)| at == path) {
            return Err(io::Error::new(*kind, "unreadable"));
        }
        let bytes = self
            .files
            .get(path)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such file"))?;
        if bytes.len() > limit {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                format!("larger than {limit} bytes"),
            ));
        }
        String::from_utf8(bytes.clone())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    /// Refuses a file whose directory the memory does not hold, as a real file system does.
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if self.read_only || self.unwritable.as_deref() == Some(path) {
            return Err(io::Error::other("read-only"));
        }
        if !self.holds_dir(path.parent().unwrap_or_else(|| Path::new(""))) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no such directory"));
        }
        drop(self.files.insert(path.to_path_buf(), bytes.to_vec()));
        Ok(())
    }

    /// Appends to a file the memory holds, refused as a write is, and for a file missing.
    fn append(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if self.read_only || self.unappendable.as_deref() == Some(path) {
            self.refused_appends.push(bytes.len());
            return Err(io::Error::other("read-only"));
        }
        self.files
            .get_mut(path)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such file"))?
            .extend_from_slice(bytes);
        self.appends.push(bytes.len());
        Ok(())
    }

    fn create_dir_all(&mut self, dir: &Path) -> io::Result<()> {
        if self.no_dirs {
            return Err(io::Error::other("read-only"));
        }
        let _: bool = self.dirs.insert(dir.to_path_buf());
        Ok(())
    }

    /// Stands every path on `/repo`, the repository's root of these tests.
    fn absolute(&mut self, path: &Path) -> PathBuf {
        Path::new("/repo").join(path)
    }

    /// Lists in reverse name order: a real directory has no order either.
    fn list(&mut self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        let entries: Vec<PathBuf> = self
            .files
            .keys()
            .rev()
            .filter(|path| path.parent() == Some(dir))
            .cloned()
            .collect();
        if entries.is_empty() {
            Err(io::Error::other("no such directory"))
        } else {
            Ok(entries)
        }
    }
}

/// A writer whose every write and flush fails with `kind`.
#[derive(Debug)]
struct Pipe(io::ErrorKind);

impl Write for Pipe {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::from(self.0))
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::from(self.0))
    }
}

/// The words of a command line.
fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

/// Runs `words` on `memory`, returning the outcome and what was written on stdout.
fn run_words(memory: &mut Memory, words: &[&str]) -> (Result<(), CliError>, String) {
    let mut out = Vec::new();
    let outcome = run(&args(words), memory, &mut out);
    (outcome, String::from_utf8(out).expect("UTF-8 output"))
}

/// The hash of a case's text, as the case module renders it.
fn hash(text: &str) -> String {
    parse_case(text)
        .expect("a valid case")
        .hash()
        .expect("room for the image")
        .to_string()
}

/// A corpus of two cases, `d/cases/small.json` and `d/cases/other.json`, and its references.
fn corpus(references: &str) -> Memory {
    Memory::with(&[
        ("d/cases/small.json", SMALL),
        ("d/cases/other.json", OTHER),
        ("d/references.json", references),
        (
            "d/display.json",
            &display_text(&display_corpus()).expect("encoded"),
        ),
    ])
}

/// The line `check` gives for the display corpus as bless writes it.
fn display_ok() -> String {
    format!(
        "ok       display.json {} pixel(s)\n",
        display_corpus().len()
    )
}

/// The references file of the corpus, as bless writes it.
fn blessed() -> String {
    format!(
        "{{\n  \"other\": \"{}\",\n  \"small\": \"{}\"\n}}\n",
        hash(OTHER),
        hash(SMALL)
    )
}

#[test]
fn reads_arguments_as_text_only() {
    assert_eq!(
        arguments(vec![OsString::from("render"), OsString::from("a.json")]),
        Ok(args(&["render", "a.json"])),
        "UTF-8 arguments"
    );
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        assert_eq!(
            arguments(vec![
                OsString::from("render"),
                OsString::from_vec(vec![0xff])
            ]),
            Err(CliError::Usage("argument 2 is not valid UTF-8".to_owned())),
            "the first argument that is not UTF-8, counted from 1"
        );
    }
}

#[test]
fn says_each_error_on_one_line_with_its_exit_code() {
    let usage = CliError::Usage("no command".to_owned());
    assert_eq!(
        (usage.line(), usage.exit_code()),
        (
            "error: no command (see: cargo run -p visual-cli -- help)".to_owned(),
            2
        ),
        "a usage error points to the help"
    );
    assert_eq!(
        (
            usage.to_string(),
            CliError::Failed("a\nb".to_owned()).to_string()
        ),
        (
            "no command (see: cargo run -p visual-cli -- help)".to_owned(),
            "a\nb".to_owned()
        ),
        "shown as an error: the reason and its pointer, raw (line() makes it safe)"
    );
    let long = CliError::Usage("x".repeat(1200));
    assert_eq!(
        long.line(),
        format!(
            "error: {}… (see: cargo run -p visual-cli -- help)",
            "x".repeat(MAX_MESSAGE_CHARS - 1)
        ),
        "the pointer to the help after a reason cut short"
    );
    let failed = CliError::Failed("a\nb".to_owned());
    assert_eq!(
        (failed.line(), failed.exit_code()),
        ("error: a\\u{a}b".to_owned(), 1),
        "a failure, made safe on one line"
    );
}

#[test]
fn refuses_arguments_that_form_no_command() {
    for (words, reason) in [
        (&[][..], "no command"),
        (&["paint"][..], "unknown command \"paint\""),
        (&["render"][..], "render expects <case.json>"),
        (&["render", "a", "b"][..], "render expects <case.json>"),
        (&["read"][..], "read expects <case.json>"),
        (&["read", "a", "b"][..], "read expects <case.json>"),
        (&["check"][..], "check expects <dir>"),
        (&["check", "a", "b"][..], "check expects <dir>"),
        (&["bless"][..], "bless expects <dir>"),
        (&["help", "me"][..], "help expects no argument"),
    ] {
        let (outcome, said) = run_words(&mut Memory::default(), words);
        assert_eq!(
            outcome,
            Err(CliError::Usage(reason.to_owned())),
            "{words:?}"
        );
        assert_eq!(said, "", "{words:?}: nothing on stdout");
    }
}

#[test]
fn prints_the_usage_on_stdout() {
    assert_eq!(
        run_words(&mut Memory::default(), &["help"]),
        (Ok(()), format!("{USAGE}\n")),
        "the usage"
    );
    assert_eq!(
        run(
            &args(&["help"]),
            &mut Memory::default(),
            &mut Pipe(io::ErrorKind::StorageFull)
        ),
        Err(CliError::Failed(
            "cannot write to stdout: no storage space".to_owned()
        )),
        "a stdout that cannot be written"
    );
}

#[test]
fn renders_one_case_to_its_hash() {
    let mut memory = Memory::with(&[("a.json", SMALL)]);
    assert_eq!(
        run_words(&mut memory, &["render", "a.json"]),
        (Ok(()), format!("{}\n", hash(SMALL))),
        "the hash, alone on its line"
    );
    assert_ne!(hash(SMALL), hash(OTHER), "the hash depends on the case");
    assert_eq!(
        run(
            &args(&["render", "a.json"]),
            &mut memory,
            &mut Pipe(io::ErrorKind::StorageFull)
        ),
        Err(CliError::Failed(
            "cannot write to stdout: no storage space".to_owned()
        )),
        "a stdout that cannot be written"
    );
}

#[test]
fn reads_one_case_to_its_values_on_one_line() {
    let mut memory = Memory::with(&[
        ("a.json", SMALL),
        (
            "far.json",
            r#"{"rate": [1000, 1], "width": 16384, "height": 1, "first": 18446744073709551615,
          "images": 1, "square": {"side": 65536, "cycle": [4294967295, 4294967294]}}"#,
        ),
    ]);
    assert_eq!(
        run_words(&mut memory, &["read", "a.json"]),
        (
            Ok(()),
            "{\"rate\":[24000,1001],\"width\":17,\"height\":9,\"first\":3,\"images\":5,\"square\":{\"side\":40000,\"cycle\":[1001,1000]}}\n"
                .to_owned()
        ),
        "every value, in the order of a case file"
    );
    assert_eq!(
        run_words(&mut memory, &["read", "far.json"]),
        (
            Ok(()),
            "{\"rate\":[1000,1],\"width\":16384,\"height\":1,\"first\":18446744073709551615,\"images\":1,\"square\":{\"side\":65536,\"cycle\":[4294967295,4294967294]}}\n"
                .to_owned()
        ),
        "every value at its largest, the first index exact"
    );
    assert_eq!(
        run_words(&mut memory, &["read", "missing.json"]).0,
        Err(CliError::Failed(
            "cannot read missing.json: no such file".to_owned()
        )),
        "a missing file"
    );
    let mut invalid = Memory::with(&[("bad.json", r#"{"rate": [0, 1]}"#)]);
    assert_eq!(
        run_words(&mut invalid, &["read", "bad.json"]),
        (
            Err(CliError::Failed(
                "bad.json: missing field `width` at line 1 column 16".to_owned()
            )),
            String::new()
        ),
        "an invalid case, named, nothing printed"
    );
    assert_eq!(
        run(
            &args(&["read", "a.json"]),
            &mut memory,
            &mut Pipe(io::ErrorKind::StorageFull)
        ),
        Err(CliError::Failed(
            "cannot write to stdout: no storage space".to_owned()
        )),
        "a stdout that cannot be written"
    );
}

#[test]
fn names_the_case_it_cannot_render() {
    let large = " ".repeat(MAX_CASE_BYTES.saturating_add(1));
    let mut memory = Memory::with(&[
        ("bad.json", r#"{"rate": [0, 1]}"#),
        (
            "odd.json",
            r#"{"rate": [60, 1], "width": 4, "height": 3, "first": 0, "images": 0,
          "square": {"side": 1, "cycle": [1, 1]}}"#,
        ),
        ("large.json", &large),
    ]);
    let failed = |files: &mut Memory, file: &str| run_words(files, &["render", file]).0;
    assert_eq!(
        failed(&mut memory, "missing.json"),
        Err(CliError::Failed(
            "cannot read missing.json: no such file".to_owned()
        )),
        "a missing file"
    );
    assert_eq!(
        failed(&mut memory, "large.json"),
        Err(CliError::Failed(format!(
            "cannot read large.json: larger than {MAX_CASE_BYTES} bytes"
        ))),
        "a file past the limit"
    );
    assert_eq!(
        failed(&mut memory, "bad.json"),
        Err(CliError::Failed(
            "bad.json: missing field `width` at line 1 column 16".to_owned()
        )),
        "an invalid case, named"
    );
    assert_eq!(
        failed(&mut memory, "odd.json"),
        Err(CliError::Failed(
            "odd.json: images: from 1 to 10000, not 0".to_owned()
        )),
        "a value out of range, named"
    );
}

#[test]
fn checks_every_case_against_its_reference() {
    let mut memory = corpus(&blessed());
    assert_eq!(
        run_words(&mut memory, &["check", "d"]),
        (
            Ok(()),
            format!(
                "ok       other {}\nok       small {}\n{}",
                hash(OTHER),
                hash(SMALL),
                display_ok()
            )
        ),
        "every case, in name order, then the display corpus"
    );
}

#[test]
fn reports_every_case_that_differs_from_its_reference() {
    let wrong = "0".repeat(64);
    let references = format!("{{\n  \"gone\": \"{wrong}\",\n  \"small\": \"{wrong}\"\n}}\n");
    let (outcome, said) = run_words(&mut corpus(&references), &["check", "d"]);
    assert_eq!(
        outcome,
        Err(CliError::Failed(
            "3 problem(s), listed above; when the renders are meant to change, bless rewrites the references and display.json (see: cargo run -p visual-cli \
             -- bless /repo/d)"
                .to_owned()
        )),
        "every problem counted"
    );
    assert_eq!(
        said,
        format!(
            "MISSING  other: no reference\nMISMATCH small: {}, reference {wrong}\nSTALE    \
             gone: reference without a case\n{}",
            hash(SMALL),
            display_ok()
        ),
        "a case without a reference, a changed one and a stale reference, each on its line"
    );
    assert_eq!(
        run(
            &args(&["check", "d"]),
            &mut corpus(&references),
            &mut Pipe(io::ErrorKind::StorageFull)
        ),
        Err(CliError::Failed(
            "cannot write to stdout: no storage space".to_owned()
        )),
        "a stdout that cannot be written"
    );
    let stale_only = format!(
        "{{\n  \"gone\": \"{wrong}\",\n  \"other\": \"{}\",\n  \"small\": \"{}\"\n}}\n",
        hash(OTHER),
        hash(SMALL)
    );
    // Its third line the stale one, refused after the two cases' lines are taken.
    assert_eq!(
        run_words(&mut corpus(&stale_only), &["check", "d"])
            .1
            .lines()
            .nth(2),
        Some("STALE    gone: reference without a case"),
        "the stale line, third"
    );
    assert_eq!(
        run(
            &args(&["check", "d"]),
            &mut corpus(&stale_only),
            &mut Lines(2)
        ),
        Err(CliError::Failed(
            "cannot write to stdout: no storage space".to_owned()
        )),
        "the stale line too"
    );
}

#[test]
fn follows_its_bless_hint_from_every_problem_it_gives_it_for() {
    let wrong = "0".repeat(64);
    for (state, references) in [
        (
            "missing",
            format!("{{\n  \"small\": \"{}\"\n}}\n", hash(SMALL)),
        ),
        (
            "mismatch",
            format!(
                "{{\n  \"other\": \"{}\",\n  \"small\": \"{wrong}\"\n}}\n",
                hash(OTHER)
            ),
        ),
        (
            "stale",
            format!(
                "{{\n  \"gone\": \"{wrong}\",\n  \"other\": \"{}\",\n  \"small\": \"{}\"\n}}\n",
                hash(OTHER),
                hash(SMALL)
            ),
        ),
    ] {
        let mut memory = corpus(&references);
        assert_eq!(
            run_words(&mut memory, &["check", "d"]).0,
            Err(CliError::Failed(
                "1 problem(s), listed above; when the renders are meant to change, bless rewrites the references and display.json (see: cargo run -p \
                 visual-cli -- bless /repo/d)"
                    .to_owned()
            )),
            "{state}: the hint given"
        );
        assert_eq!(
            run_words(&mut memory, &["bless", "d"]).0,
            Ok(()),
            "{state}: followed"
        );
        assert_eq!(
            run_words(&mut memory, &["check", "d"]).0,
            Ok(()),
            "{state}: then checked"
        );
    }
}

#[test]
fn reads_the_references_only_as_bless_writes_them() {
    let blessed = blessed();
    let restore = |why: &str| {
        Err(CliError::Failed(format!(
            "d/references.json is not as bless writes it ({why}): restore it (see: git \
             checkout HEAD -- /repo/d/references.json), or rewrite it only when the renders are \
             meant to change (see: cargo run -p visual-cli -- bless /repo/d)"
        )))
    };
    let rewrite = restore("a name written twice, or another layout or order");
    for (references, what) in [
        (blessed.trim_end().to_owned(), "without its last newline"),
        (blessed.replace("  ", "\t"), "indented otherwise"),
        (format!("{blessed}\n"), "a blank line after it"),
        (
            blessed.replacen("{\n", "{\n  \"small\": \"x\",\n", 1),
            "a repeated name",
        ),
    ] {
        assert_eq!(
            run_words(&mut corpus(&references), &["check", "d"]).0,
            rewrite,
            "{what}"
        );
    }
    for (references, reason) in [
        (
            "[]\n",
            "invalid type: sequence, expected a map at line 1 column 0",
        ),
        (
            "{\"a\": 1}\n",
            "invalid type: integer `1`, expected a string at line 1 column 7",
        ),
        ("not JSON", "expected ident at line 1 column 2"),
        ("<<<<<<< HEAD\n", "expected value at line 1 column 1"),
        ("", "EOF while parsing a value at line 1 column 0"),
    ] {
        assert_eq!(
            run_words(&mut corpus(references), &["check", "d"]).0,
            restore(reason),
            "{references}: restored, not rewritten"
        );
    }
    let mut unreadable = corpus(&blessed);
    unreadable.unreadable = Some((
        PathBuf::from("d/references.json"),
        io::ErrorKind::PermissionDenied,
    ));
    assert_eq!(
        run_words(&mut unreadable, &["check", "d"]).0,
        Err(CliError::Failed(
            "cannot read d/references.json: unreadable: make it readable, then check again \
             (see: cargo run -p visual-cli -- check /repo/d)"
                .to_owned()
        )),
        "an unreadable file: made readable, then checked again"
    );
    let large = " ".repeat(MAX_REFERENCES_BYTES.saturating_add(1));
    assert_eq!(
        run_words(&mut corpus(&large), &["check", "d"]).0,
        Err(CliError::Failed(format!(
            "cannot read d/references.json: larger than {MAX_REFERENCES_BYTES} bytes: restore it \
             (see: git checkout HEAD -- /repo/d/references.json)"
        ))),
        "a file past the limit"
    );
    let mut garbled = corpus("");
    drop(
        garbled
            .files
            .insert(PathBuf::from("d/references.json"), vec![0xff, 0xfe]),
    );
    assert_eq!(
        run_words(&mut garbled, &["check", "d"]).0,
        Err(CliError::Failed(
            "cannot read d/references.json: invalid utf-8 sequence of 1 bytes from index 0: \
             restore it (see: git checkout HEAD -- /repo/d/references.json)"
                .to_owned()
        )),
        "a file that is not text"
    );
}

#[test]
fn reads_a_references_file_of_one_mebibyte_and_no_more() {
    // The limit as documented, written out: a wrong constant fails here, not only past
    // itself.
    let mut written = blessed();
    written.insert_str(1, &" ".repeat(1_048_576_usize - written.len()));
    assert_eq!(written.len(), 1_048_576_usize, "exactly one mebibyte");
    assert_eq!(
        run_words(&mut corpus(&written), &["check", "d"]).0,
        Err(CliError::Failed(
            "d/references.json is not as bless writes it (a name written twice, \
             or another layout or order): restore it (see: git checkout HEAD -- \
             /repo/d/references.json), or rewrite it only when the renders are meant to change \
             (see: cargo run -p visual-cli -- bless /repo/d)"
                .to_owned()
        )),
        "read whole, then refused for its layout only"
    );
    written.push(' ');
    assert_eq!(
        run_words(&mut corpus(&written), &["check", "d"]).0,
        Err(CliError::Failed(format!(
            "cannot read d/references.json: larger than {} bytes: restore it (see: git \
             checkout HEAD -- /repo/d/references.json)",
            1_048_576_usize
        ))),
        "one byte more"
    );
}

#[test]
fn refuses_a_corpus_it_cannot_read_whole() {
    assert_eq!(
        run_words(&mut Memory::default(), &["check", "d"]).0,
        Err(CliError::Failed(
            "cannot read d/references.json: no such file".to_owned()
        )),
        "no references and no cases: no command would help"
    );
    let mut new = corpus("");
    drop(new.files.remove(Path::new("d/references.json")));
    assert_eq!(
        run_words(&mut new, &["check", "d"]).0,
        Err(CliError::Failed(
            "cannot read d/references.json: no such file: restore it (see: git checkout HEAD -- \
             /repo/d/references.json), or write the references of a new directory (see: cargo run \
             -p visual-cli -- bless /repo/d)"
                .to_owned()
        )),
        "cases without references"
    );
    assert_eq!(
        run_words(&mut new, &["bless", "d"]).0,
        Ok(()),
        "the hint followed"
    );
    assert_eq!(
        run_words(&mut new, &["check", "d"]).0,
        Ok(()),
        "then checked"
    );
    let mut no_case = Memory::with(&[("d/cases/.DS_Store", "x")]);
    assert_eq!(
        run_words(&mut no_case, &["check", "d"]).0,
        Err(CliError::Failed(
            "cannot read d/references.json: no such file".to_owned()
        )),
        "a cases directory without a case: bless would refuse it, so no hint"
    );
    assert_eq!(
        run_words(&mut Memory::default(), &["bless", "d"]).0,
        Err(CliError::Failed(
            "cannot list d/cases: no such directory".to_owned()
        )),
        "no cases directory"
    );
    // Only the files an operating system writes into a folder it shows are passed over;
    // every other file that is not a `.json` one is refused, never skipped in silence.
    let mut stray = corpus(&blessed());
    for file in [
        ".DS_Store",
        "._small.json",
        "._",
        "Thumbs.db",
        "desktop.ini",
    ] {
        drop(
            stray
                .files
                .insert(PathBuf::from(format!("d/cases/{file}")), b"x".to_vec()),
        );
    }
    assert_eq!(
        run_words(&mut stray, &["check", "d"]),
        run_words(&mut corpus(&blessed()), &["check", "d"]),
        "a file an operating system writes is not a case"
    );
    for name in ["Small", "-small", "small_case", "small case", "_é"] {
        let mut named = corpus(&blessed());
        drop(named.files.insert(
            PathBuf::from(format!("d/cases/{name}.json")),
            SMALL.as_bytes().to_vec(),
        ));
        drop(named.files.insert(
            PathBuf::from("d/cases/zz-Bad.json"),
            SMALL.as_bytes().to_vec(),
        ));
        assert_eq!(
            run_words(&mut named, &["check", "d"]).0,
            Err(CliError::Failed(format!(
                "d/cases/{name}.json: not a case name (lowercase ASCII letters, digits, dots and \
                 hyphens, starting with a letter or a digit)"
            ))),
            "{name}: refused, the first in name order"
        );
    }
    for name in ["v2.0-wide", "0.5", "a-b.c"] {
        let mut named = corpus(&blessed());
        drop(named.files.insert(
            PathBuf::from(format!("d/cases/{name}.json")),
            SMALL.as_bytes().to_vec(),
        ));
        let (_, said) = run_words(&mut named, &["check", "d"]);
        assert!(
            said.contains(&format!("MISSING  {name}: no reference")),
            "{name}: a case name, dots and hyphens included, read as a case: {said}"
        );
    }
}

#[test]
fn refuses_every_file_but_case_files_and_those_operating_systems_write() {
    // A file not read is never skipped in silence: a case saved under another extension, a
    // hidden one, a note, would otherwise leave the corpus without saying so.
    for name in [
        "notes.txt",
        "small.JSON",
        "small.json.txt",
        ".notes",
        "README",
        "DS_Store",
        ".ds_store",
        "thumbs.db",
        "Desktop.ini",
    ] {
        let mut refused = corpus(&blessed());
        drop(refused.files.insert(
            PathBuf::from(format!("d/cases/{name}")),
            SMALL.as_bytes().to_vec(),
        ));
        assert_eq!(
            run_words(&mut refused, &["check", "d"]).0,
            Err(CliError::Failed(format!(
                "d/cases/{name}: not a .json file (beside them, a folder of cases or patches may \
                 hold only the files operating systems write: .DS_Store, ._*, Thumbs.db and \
                 desktop.ini)"
            ))),
            "{name:?}: refused"
        );
    }
}

#[test]
fn names_a_case_file_it_cannot_read_by_its_case() {
    let mut unreadable = corpus(&blessed());
    unreadable.unreadable = Some((
        PathBuf::from("d/cases/small.json"),
        io::ErrorKind::PermissionDenied,
    ));
    assert_eq!(
        run_words(&mut unreadable, &["check", "d"]),
        (
            Err(CliError::Failed(
                "1 problem(s), listed above; 1 case(s) cannot be rendered: fix them first"
                    .to_owned()
            )),
            format!(
                "ok       other {}\nFAILED   small: cannot read d/cases/small.json: unreadable: make it \
                 readable, then check again (see: cargo run -p visual-cli -- check /repo/d)\n{}",
                hash(OTHER),
                display_ok()
            )
        ),
        "the case named, the file it could not read too"
    );
}

#[test]
fn names_every_case_it_cannot_render_and_blesses_none() {
    let mut broken = corpus(&blessed());
    drop(
        broken
            .files
            .insert(PathBuf::from("d/cases/broken.json"), b"{}".to_vec()),
    );
    let (outcome, said) = run_words(&mut broken, &["check", "d"]);
    assert_eq!(
        (outcome, said),
        (
            Err(CliError::Failed(
                "1 problem(s), listed above; 1 case(s) cannot be rendered: fix them first"
                    .to_owned()
            )),
            format!(
                "FAILED   broken: missing field `rate` at line 1 column 2\nok       other {}\nok       \
                 small {}\n{}",
                hash(OTHER),
                hash(SMALL),
                display_ok()
            )
        ),
        "an invalid case, named on its line, and every other case still checked"
    );
    drop(
        broken
            .files
            .insert(PathBuf::from("d/cases/empty.json"), b"".to_vec()),
    );
    assert_eq!(
        run_words(&mut broken, &["bless", "d"]),
        (
            Err(CliError::Failed(
                "bless refused: 2 case(s) cannot be rendered, listed above; nothing written to \
                 d/references.json"
                    .to_owned()
            )),
            "FAILED   broken: missing field `rate` at line 1 column 2\nFAILED   empty: EOF while \
             parsing a value at line 1 column 0\n"
                .to_owned()
        ),
        "bless lists every case it cannot render, and says it wrote nothing"
    );
    assert_eq!(
        broken.text("d/references.json"),
        blessed(),
        "the references left as they were"
    );
}

#[test]
fn says_when_the_cases_directory_holds_no_case() {
    for command in ["check", "bless"] {
        let mut memory = Memory::with(&[
            ("d/cases/.DS_Store", "x"),
            ("d/cases/Thumbs.db", "x"),
            ("d/references.json", "{}\n"),
        ]);
        assert_eq!(
            run_words(&mut memory, &[command, "d"]).0,
            Err(CliError::Failed("no case in d/cases".to_owned())),
            "{command}"
        );
    }
}

/// An encoding of the display corpus refused, as a machine without the memory refuses it.
fn refused_encoding(_pixels: &[[f32; 4]]) -> Result<String, VisualError> {
    Err(VisualError::OutOfMemory {
        width: 3,
        height: 1,
        of: Holding::DisplayEncoding,
    })
}

/// An allocation that refuses every case's image, as a machine whose memory cannot hold it
/// would.
fn no_image_memory(size: ImageSize) -> Result<Image, VisualError> {
    Err(VisualError::OutOfMemory {
        width: size.width(),
        height: size.height(),
        of: Holding::Image,
    })
}

#[test]
fn prints_a_case_whose_image_the_machine_cannot_hold_on_its_line() {
    // The largest image a case renders fits in a test machine's memory: only the seam reaches
    // the refusal, which each command prints as it prints any case's fault.
    let refusing = Seams {
        image: no_image_memory,
        encode: display_text,
    };
    let command = |memory: &mut Memory, words: &[&str]| {
        let mut out = Vec::new();
        let outcome = crate::cli::run_with(&args(words), memory, &mut out, refusing);
        (outcome, String::from_utf8(out).expect("UTF-8 output"))
    };
    let other = "width and height: image 4x3 does not fit in this machine's memory: 192 bytes \
                 are needed";
    let small = "width and height: image 17x9 does not fit in this machine's memory: 2448 bytes \
                 are needed";
    assert_eq!(
        command(
            &mut Memory::with(&[("a.json", SMALL)]),
            &["render", "a.json"]
        ),
        (
            Err(CliError::Failed(format!("a.json: {small}"))),
            String::new()
        ),
        "render: the file, then why"
    );
    let failed = format!("FAILED   other: {other}\nFAILED   small: {small}\n");
    assert_eq!(
        command(&mut corpus(&blessed()), &["check", "d"]),
        (
            Err(CliError::Failed(
                "2 problem(s), listed above; 2 case(s) cannot be rendered: fix them first"
                    .to_owned()
            )),
            format!(
                "{failed}ok       display.json {} pixel(s)\n",
                display_corpus().len()
            )
        ),
        "check: each case's line"
    );
    let mut memory = corpus(&blessed());
    let before = memory.files.clone();
    assert_eq!(
        command(&mut memory, &["bless", "d"]),
        (
            Err(CliError::Failed(
                "bless refused: 2 case(s) cannot be rendered, listed above; nothing written to \
                 d/references.json"
                    .to_owned()
            )),
            failed
        ),
        "bless: each case's line, nothing written"
    );
    assert_eq!(memory.files, before, "nothing written");
}

#[test]
fn fails_naming_why_when_the_display_corpus_cannot_be_encoded_and_writes_nothing() {
    let refusal = || {
        Err(CliError::Failed(
            "cannot encode the display corpus: the display encoding of image 3x1 does not fit in this machine's memory: 12 bytes are needed"
                .to_owned(),
        ))
    };
    for command in ["check", "bless"] {
        let mut memory = corpus(&blessed());
        let before = memory.files.clone();
        let mut out = Vec::new();
        assert_eq!(
            crate::cli::run_with(
                &args(&[command, "d"]),
                &mut memory,
                &mut out,
                Seams {
                    image: Image::try_new,
                    encode: refused_encoding
                }
            ),
            refusal(),
            "{command}"
        );
        assert_eq!(memory.files, before, "{command}: nothing written");
    }
}

#[test]
fn blesses_the_references_the_check_then_accepts() {
    let mut memory = corpus("stale");
    assert_eq!(
        run_words(&mut memory, &["bless", "d"]),
        (
            Ok(()),
            format!(
                "wrote    2 reference(s) to d/references.json\nwrote    {} pixel(s) to \
                 d/display.json\n",
                display_corpus().len()
            )
        ),
        "every case, then the display corpus"
    );
    assert_eq!(
        memory.text("d/references.json"),
        blessed(),
        "written as read back"
    );
    assert_eq!(
        memory.text("d/display.json"),
        display_text(&display_corpus()).expect("encoded"),
        "the display corpus written as check reads it"
    );
    assert_eq!(
        run_words(&mut memory, &["check", "d"]).0,
        Ok(()),
        "then checked"
    );
    let mut read_only = corpus("stale");
    read_only.read_only = true;
    assert_eq!(
        run_words(&mut read_only, &["bless", "d"]).0,
        Err(CliError::Failed(
            "cannot write d/references.json: read-only".to_owned()
        )),
        "an unwritable file"
    );
    assert_eq!(
        read_only.text("d/references.json"),
        "stale",
        "left as it was"
    );
    let mut display_read_only = corpus("stale");
    display_read_only.unwritable = Some(PathBuf::from("d/display.json"));
    assert_eq!(
        run_words(&mut display_read_only, &["bless", "d"]).0,
        Err(CliError::Failed(
            "cannot write d/display.json: read-only".to_owned()
        )),
        "an unwritable display corpus"
    );
}

/// What `check` ends with when the display corpus is a problem: restored by git, and blessed
/// only when the display encoding is meant to change, never to take a changed encoding in.
const DISPLAY_SUMMARY: &str = "1 problem(s), listed above; restore display.json (see: git checkout \
                               HEAD -- /repo/d/display.json): when the renders or the display encoding are \
                               meant to change, bless rewrites the references and display.json (see: cargo run -p visual-cli -- bless /repo/d)";

#[test]
fn checks_the_display_corpus_only_as_bless_writes_it() {
    let cases = format!(
        "ok       other {}\nok       small {}\n",
        hash(OTHER),
        hash(SMALL)
    );
    let mut missing = corpus(&blessed());
    drop(missing.files.remove(Path::new("d/display.json")));
    let mut large = corpus(&blessed());
    drop(large.files.insert(
        PathBuf::from("d/display.json"),
        vec![b' '; MAX_REFERENCES_BYTES.saturating_add(1)],
    ));
    let mut binary = corpus(&blessed());
    drop(
        binary
            .files
            .insert(PathBuf::from("d/display.json"), vec![0xff]),
    );
    let mut unreadable = corpus(&blessed());
    unreadable.unreadable = Some((
        PathBuf::from("d/display.json"),
        io::ErrorKind::PermissionDenied,
    ));
    for (mut memory, line, summary, state) in [
        (
            missing,
            "MISSING  display.json: cannot read d/display.json: no such file: restore it (see: \
             git checkout HEAD -- /repo/d/display.json), or write the display corpus of a new directory \
             (see: cargo run -p visual-cli -- bless /repo/d)"
                .to_owned(),
            DISPLAY_SUMMARY,
            "a missing display corpus",
        ),
        (
            large,
            format!(
                "MISMATCH display.json: cannot read d/display.json: larger than \
                 {MAX_REFERENCES_BYTES} bytes: restore it (see: git checkout HEAD -- /repo/d/display.json)"
            ),
            DISPLAY_SUMMARY,
            "a display corpus too large",
        ),
        (
            binary,
            "MISMATCH display.json: cannot read d/display.json: invalid utf-8 sequence of 1 bytes \
             from index 0: restore it (see: git checkout HEAD -- /repo/d/display.json)"
                .to_owned(),
            DISPLAY_SUMMARY,
            "a display corpus not text",
        ),
        (
            unreadable,
            "FAILED   display.json: cannot read d/display.json: unreadable: make it readable, \
             then check again (see: cargo run -p visual-cli -- check /repo/d)"
                .to_owned(),
            "1 problem(s), listed above; display.json cannot be read: fix it first",
            "an unreadable display corpus: made readable, then checked again",
        ),
    ] {
        assert_eq!(
            run_words(&mut memory, &["check", "d"]),
            (
                Err(CliError::Failed(summary.to_owned())),
                format!("{cases}{line}\n")
            ),
            "{state}"
        );
    }
    let mut changed = corpus(&blessed());
    let text = display_text(&display_corpus()).expect("encoded");
    // The bytes of the first translucent pixel, one changed: pixel 255 (the 256th).
    let line = text.lines().nth(2 + 255).expect("a pixel line");
    let bytes = line
        .get(line.len() - 11..line.len() - 3)
        .expect("its bytes");
    let other = format!("{:08x}", u32::from_str_radix(bytes, 16).expect("hex") ^ 1);
    let wrong = text.replacen(line, &line.replace(bytes, &other), 1);
    drop(
        changed
            .files
            .insert(PathBuf::from("d/display.json"), wrong.into_bytes()),
    );
    assert_eq!(
        run_words(&mut changed, &["check", "d"]),
        (
            Err(CliError::Failed(DISPLAY_SUMMARY.to_owned())),
            format!(
                "{cases}MISMATCH display.json: not the native encoding of the display corpus, \
                 from pixel 255: restore it (see: git checkout HEAD -- /repo/d/display.json)\n"
            )
        ),
        "a changed byte: restored, never blessed into the corpus"
    );
}

#[test]
fn forgives_only_a_closed_stdout() {
    let mut closed = BestEffort(Pipe(io::ErrorKind::BrokenPipe));
    assert_eq!(
        closed.write(b"abc").ok(),
        Some(3),
        "a closed reader: written"
    );
    assert!(closed.flush().is_ok(), "and flushed");
    let mut full = BestEffort(Pipe(io::ErrorKind::StorageFull));
    assert_eq!(
        full.write(b"abc").map_err(|error| error.kind()),
        Err(io::ErrorKind::StorageFull),
        "another error kept"
    );
    assert_eq!(
        full.flush().map_err(|error| error.kind()),
        Err(io::ErrorKind::StorageFull),
        "on flush too"
    );
    let mut fine = BestEffort(Vec::new());
    assert_eq!(fine.write(b"abc").ok(), Some(3), "written");
    assert!(fine.flush().is_ok(), "flushed");
    assert_eq!(fine.0, b"abc", "the bytes passed through");
    assert_eq!(
        run(
            &args(&["help"]),
            &mut Memory::default(),
            &mut BestEffort(Pipe(io::ErrorKind::BrokenPipe))
        ),
        Ok(()),
        "a command whose reader is gone still succeeds"
    );
}

/// A directory of one test below the system's temporary directory, removed with everything
/// in it when the guard is dropped: when the test returns or unwinds, a failing test or a
/// panicking mutant included. A test process killed (a mutant stopped at its timeout) or
/// aborted runs no drop and leaves it; the next test of the same name in a process of the
/// same id removes it when it starts.
#[derive(Debug)]
#[must_use = "the directory is removed when the guard is dropped"]
struct Scratch(PathBuf);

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
    reason = "the one place visual-cli's unit tests name the temporary directory: the guard \
              removes what it creates"
)]
fn scratch(name: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("visual-cli-{name}-{}", std::process::id()));
    if let Err(error) = std::fs::remove_dir_all(&dir) {
        assert_eq!(error.kind(), io::ErrorKind::NotFound, "clean start");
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
        .downcast::<PathBuf>()
        .expect("the path");
    assert!(!left.exists(), "removed when the test unwinds");
}

#[test]
fn disk_reads_writes_and_lists() {
    let dir = scratch("disk");
    let file = dir.join("a.txt");
    let mut disk = Disk;
    assert!(disk.write(&file, b"hello").is_ok(), "write");
    assert_eq!(disk.read(&file, 5).ok(), Some("hello".to_owned()), "read");
    assert!(disk.append(&file, b", world").is_ok(), "append");
    assert_eq!(
        disk.read(&file, 12).ok(),
        Some("hello, world".to_owned()),
        "appended after what was written"
    );
    assert!(
        disk.write(&file, b"hello").is_ok(),
        "write again, replacing it"
    );
    assert_eq!(
        disk.append(&dir.join("missing"), b"x")
            .map_err(|error| error.kind()),
        Err(io::ErrorKind::NotFound),
        "append to a missing file"
    );
    assert_eq!(
        disk.read(&file, 4)
            .map_err(|error| (error.kind(), error.to_string())),
        Err((
            io::ErrorKind::FileTooLarge,
            "larger than 4 bytes".to_owned()
        )),
        "one byte over the limit"
    );
    assert!(disk.write(&file, b"\xff").is_ok(), "write bytes");
    assert_eq!(
        disk.read(&file, 5).map_err(|error| error.kind()),
        Err(io::ErrorKind::InvalidData),
        "not UTF-8"
    );
    assert_eq!(disk.list(&dir).ok(), Some(vec![file.clone()]), "list");
    assert_eq!(
        disk.list(&dir.join("missing"))
            .map_err(|error| error.kind()),
        Err(io::ErrorKind::NotFound),
        "missing directory"
    );
    assert_eq!(
        disk.read(&dir.join("missing"), 5)
            .map_err(|error| error.kind()),
        Err(io::ErrorKind::NotFound),
        "missing file"
    );
    // A directory opens as a file, then refuses to be read.
    assert_eq!(
        disk.read(&dir, 5).map_err(|error| error.kind()),
        Err(io::ErrorKind::IsADirectory),
        "a directory where a file is read"
    );
    assert_eq!(
        disk.write(&dir.join("missing").join("x"), b"")
            .map_err(|error| error.kind()),
        Err(io::ErrorKind::NotFound),
        "unwritable: its directory is missing"
    );
    let deep = dir.join("made").join("deeper");
    assert!(
        disk.create_dir_all(&deep).is_ok(),
        "created with its parent"
    );
    assert!(
        disk.write(&deep.join("x"), b"").is_ok(),
        "then written into"
    );
    assert!(
        disk.create_dir_all(&deep).is_ok(),
        "created again: no error"
    );
    assert_eq!(
        disk.create_dir_all(&file.join("below"))
            .map_err(|error| error.kind()),
        Err(io::ErrorKind::NotADirectory),
        "below a file"
    );
}

#[cfg(unix)]
#[test]
fn disk_reads_only_a_regular_file() {
    // A device: an endless one, whose whole read would never end, and an empty one, which
    // a read would take for an empty file; and a socket, which no read opens. A FIFO, which
    // an open blocks on until a writer comes, is refused by the same test of the file's type
    // before it is opened.
    let dir = scratch("special");
    let socket = dir.join("socket");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).expect("a socket");
    for path in [Path::new("/dev/zero"), Path::new("/dev/null"), &socket] {
        assert_eq!(
            Disk.read(path, 1_000)
                .map_err(|error| (error.kind(), error.to_string())),
            Err((io::ErrorKind::InvalidInput, "not a regular file".to_owned())),
            "{}",
            path.display()
        );
    }
}

/// Every file of the shared invalid corpus and why `visual-cli` refuses it, so that no file
/// is refused for another fault than the one it holds.
const INVALID_CORPUS: &[(&str, &str)] = &[
    ("case-above-64-kib", "larger than 65536 bytes"),
    (
        "case-as-an-array",
        "invalid type: sequence, expected a JSON object at line 1 column 0",
    ),
    (
        "cycle-0",
        "square: cycle: invalid duration 0/1 s: a reduced, nonzero fraction is required",
    ),
    (
        "cycle-not-reduced",
        "square: cycle: invalid duration 2/4 s: a reduced, nonzero fraction is required",
    ),
    (
        "field-written-twice",
        "duplicate field `first` at line 6 column 9",
    ),
    (
        "first-above-u64",
        "first: invalid type: floating point `1.8446744073709552e+19`, expected u64 at line 5 column 31",
    ),
    (
        "first-negative-zero",
        "first: invalid type: floating point `-0.0`, expected u64 at line 5 column 13",
    ),
    (
        "first-negative",
        "first: invalid value: integer `-1`, expected u64 at line 5 column 13",
    ),
    (
        "height-0",
        "width and height: invalid image size 3x0: each side must be from 1 to 16384 pixels",
    ),
    (
        "height-above-16384",
        "width and height: invalid image size 4x16385: each side must be from 1 to 16384 pixels",
    ),
    (
        "image-above-the-pixel-limit",
        "width and height: invalid image size 4051x8283: an image holds at most 33554432 pixels",
    ),
    ("images-0", "images: from 1 to 10000, not 0"),
    (
        "images-above-the-limit",
        "images: from 1 to 10000, not 10001",
    ),
    (
        "last-image-past-the-largest-index",
        "first and images: invalid image range: 2 images from image 18446744073709551615 pass the largest index, 18446744073709551615",
    ),
    ("missing-field", "missing field `height` at line 7 column 1"),
    (
        "not-an-object",
        "invalid type: string \"a case\", expected a JSON object at line 1 column 8",
    ),
    (
        "number-as-string",
        "width: invalid type: string \"4\", expected u32 at line 3 column 14",
    ),
    (
        "number-with-exponent",
        "width: invalid type: floating point `4.0`, expected u32 at line 3 column 14",
    ),
    (
        "number-with-fraction",
        "images: invalid type: floating point `2.0`, expected u64 at line 6 column 15",
    ),
    (
        "rate-above-1000-per-second",
        "rate: invalid image rate 1001/1: a reduced fraction from 1 to 1000 images per second is required",
    ),
    (
        "rate-below-one-per-second",
        "rate: invalid image rate 1/2: a reduced fraction from 1 to 1000 images per second is required",
    ),
    (
        "rate-denominator-0",
        "rate: invalid image rate 60/0: a reduced fraction from 1 to 1000 images per second is required",
    ),
    (
        "rate-not-a-pair",
        "rate: invalid length 1, expected an array of length 2 at line 2 column 14",
    ),
    (
        "rate-not-reduced",
        "rate: invalid image rate 120/2: a reduced fraction from 1 to 1000 images per second is required",
    ),
    (
        "shutter-field",
        "unknown field `shutter`, expected one of `rate`, `width`, `height`, `first`, `images`, `square` at line 7 column 11",
    ),
    (
        "side-above-a-full-square",
        "square: side: invalid square side 65537: at most 65536, a square as tall as the image (a side is in 65536ths of the image height)",
    ),
    (
        "side-negative-zero",
        "square: side: invalid type: floating point `-0.0`, expected u32 at line 7 column 24",
    ),
    (
        "square-as-an-array",
        "square: invalid type: sequence, expected a JSON object at line 7 column 12",
    ),
    (
        "square-field-written-twice",
        "square: duplicate field `side` at line 7 column 35",
    ),
    (
        "too-many-pixels-rendered",
        "images, width and height: a case renders at most 268435456 pixels in all, this one 301989888",
    ),
    (
        "unknown-field",
        "unknown field `speed`, expected one of `rate`, `width`, `height`, `first`, `images`, `square` at line 7 column 9",
    ),
    (
        "unknown-square-field",
        "square: unknown field `color`, expected `side` or `cycle` at line 7 column 36",
    ),
    (
        "value-above-u32",
        "square: side: invalid value: integer `4294967296`, expected u32 at line 7 column 32",
    ),
    (
        "width-0",
        "width and height: invalid image size 0x3: each side must be from 1 to 16384 pixels",
    ),
    (
        "width-16385",
        "width and height: invalid image size 16385x4: each side must be from 1 to 16384 pixels",
    ),
];

#[test]
fn rejects_every_case_of_the_shared_invalid_corpus_for_its_own_fault() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/visual/invalid/cases");
    let mut files = Disk.list(&dir).expect("the shared invalid corpus");
    files.sort();
    let names: Vec<String> = files
        .iter()
        .map(|file| {
            file.file_stem()
                .and_then(|stem| stem.to_str())
                .expect("a file name")
                .to_owned()
        })
        .collect();
    let expected: Vec<&str> = INVALID_CORPUS.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names, expected,
        "every file has its reason, and every reason its file"
    );
    for (file, (name, reason)) in files.iter().zip(INVALID_CORPUS) {
        let refused = match Disk.read(file, MAX_CASE_BYTES) {
            Ok(text) => parse_case(&text).err().map(|error| error.to_string()),
            Err(error) => Some(error.to_string()),
        };
        assert_eq!(refused.as_deref(), Some(*reason), "{name}");
    }
}

#[test]
fn names_a_bless_command_a_shell_takes_as_it_is() {
    assert_eq!(
        (
            super::cli::restore_hint("it", Path::new("/my cases/display.json")),
            super::cli::readable_hint(Path::new("it's")),
        ),
        (
            "restore it (see: git checkout HEAD -- '/my cases/display.json')".to_owned(),
            "make it readable, then check again (see: cargo run -p visual-cli -- check \
             'it'\\''s')"
                .to_owned()
        ),
        "every hint quotes its path as bless's does"
    );
    for (dir, command) in [
        (
            "conformance/visual",
            "cargo run -p visual-cli -- bless conformance/visual",
        ),
        ("my cases", "cargo run -p visual-cli -- bless 'my cases'"),
        ("it's", "cargo run -p visual-cli -- bless 'it'\\''s'"),
        ("", "cargo run -p visual-cli -- bless ''"),
    ] {
        assert_eq!(
            super::cli::bless_command(Path::new(dir)),
            command,
            "{dir:?}"
        );
    }
}

#[test]
fn stands_a_hint_path_on_the_root_of_the_file_system() {
    // A hint's path runs from any directory of the repository (finding H14-3 of the fifth deep review of
    // visual block 2 (#34)): the disk stands a relative path on the current directory, keeps
    // an absolute one, and gives back an empty one, which has none to stand on.
    let mut disk = Disk;
    assert_eq!(
        disk.absolute(Path::new("d/references.json")),
        std::env::current_dir()
            .expect("the current directory")
            .join("d/references.json")
    );
    assert_eq!(disk.absolute(Path::new("/a/b")), Path::new("/a/b"));
    assert_eq!(disk.absolute(Path::new("")), Path::new(""));
}

/// A command, the file it finds at fault, the kind of its read error (none: its content), and
/// the line that says it: its reason, then its remedy, each with `DIR` for the directory.
type LineWithRemedy = (
    &'static str,
    &'static str,
    Option<io::ErrorKind>,
    &'static str,
    String,
);

/// Every line of a status or an error that says a remedy.
fn lines_with_remedy() -> [LineWithRemedy; 8] {
    let denied = Some(io::ErrorKind::PermissionDenied);
    let again =
        ": make it readable, then check again (see: cargo run -p visual-cli -- check /repo/DIR)";
    let bless = "(see: cargo run -p visual-cli -- bless /repo/DIR)";
    let when = "are meant to change, bless rewrites the references and display.json";
    let restore = |file: &str| format!("(see: git checkout HEAD -- /repo/DIR/{file})");
    [
        (
            "check",
            "references.json",
            None,
            "error: DIR/references.json is not as bless writes it (a name written twice, or another layout or order)",
            format!(
                ": restore it {}, or rewrite it only when the renders are meant to change {bless}",
                restore("references.json")
            ),
        ),
        (
            "check",
            "references.json",
            denied,
            "error: cannot read DIR/references.json: unreadable",
            again.to_owned(),
        ),
        // A case no reference names.
        (
            "check",
            "cases/added.json",
            None,
            "error: 1 problem(s), listed above",
            format!("; when the renders {when} {bless}"),
        ),
        (
            "check",
            "display.json",
            None,
            "error: 1 problem(s), listed above",
            format!(
                "; restore display.json {}: when the renders or the display encoding {when} {bless}",
                restore("display.json")
            ),
        ),
        (
            "check",
            "display.json",
            None,
            "MISMATCH display.json: not the native encoding of the display corpus, from line 1",
            format!(": restore it {}", restore("display.json")),
        ),
        (
            "check",
            "display.json",
            denied,
            "FAILED   display.json: cannot read DIR/display.json: unreadable",
            again.to_owned(),
        ),
        (
            "check",
            "cases/small.json",
            denied,
            "FAILED   small: cannot read DIR/cases/small.json: unreadable",
            again.to_owned(),
        ),
        (
            "bless",
            "cases/small.json",
            denied,
            "FAILED   small: cannot read DIR/cases/small.json: unreadable",
            again.to_owned(),
        ),
    ]
}

#[test]
fn cuts_a_reason_to_the_room_its_remedy_leaves() {
    // Finding K13-2 of the sixth deep review of visual block 2 (#34): a line was bounded whole,
    // its remedy cut with its reason. Every line with a remedy, in the longest directory whose
    // remedy fits: the remedy whole, the reason cut to exactly the room left; then in one a
    // character longer.
    for (command, file, kind, reason, remedy) in lines_with_remedy() {
        let paths = remedy.matches("DIR").count();
        let words = remedy.len() - paths * 3;
        let fits = (MAX_MESSAGE_CHARS - words) / paths;
        for length in [fits, fits + 1] {
            let dir = "d".repeat(length);
            let mut memory = Memory {
                unreadable: kind.map(|kind| (Path::new(&dir).join(file), kind)),
                ..Memory::default()
            };
            for (path, bytes) in corpus(&blessed()).files {
                let below = path.strip_prefix("d").expect("a file of the corpus");
                drop(memory.files.insert(Path::new(&dir).join(below), bytes));
            }
            if kind.is_none() {
                let held = if file == "cases/added.json" {
                    SMALL
                } else {
                    "{}"
                };
                let at = Path::new(&dir).join(file);
                drop(memory.files.insert(at, held.as_bytes().to_vec()));
            }
            let (outcome, shown) = run_words(&mut memory, &[command, &dir]);
            let error = outcome.map_err(|failed| failed.line());
            let reason = reason.replace("DIR", &dir);
            let remedy = remedy.replace("DIR", &dir);
            // The prefix of an error is outside the bound.
            let (prefix, reason) = reason
                .strip_prefix("error: ")
                .map_or(("", reason.as_str()), |rest| ("error: ", rest));
            let line = if length == fits {
                let room = MAX_MESSAGE_CHARS - remedy.chars().count();
                let cut: String = reason.chars().take(room.saturating_sub(1)).collect();
                let mark = if room > 0 { "…" } else { "" };
                format!("{prefix}{cut}{mark}{remedy}")
            } else {
                // KNOWN GAP, #24 step 109: a remedy whose paths alone pass the limit is cut,
                // after its whole reason.
                let whole = format!("{reason}{remedy}");
                let kept: String = whole.chars().take(MAX_MESSAGE_CHARS - 1).collect();
                format!("{prefix}{kept}…")
            };
            assert!(
                error == Err(line.clone()) || shown.lines().any(|said| said == line),
                "{command} {file}, {length}: {line}\n{shown}{error:?}"
            );
        }
    }
}

#[test]
fn says_what_helps_a_file_it_cannot_read_by_the_kind_of_its_error() {
    // Findings H5-8, H7-8 and H12-9 of the fifth deep review of visual block 2 (#34): a case
    // file's read failure gave no remedy, a directory in a file's place was told to be made
    // readable, and each reader classified the errors its own way. One classification, a
    // remedy per kind. Finding K13-3 of the sixth: a directory was removed then restored by a
    // command that deletes what it holds, and the summary offered that command whatever the
    // kind. A restore is named only where nothing stands, or a file not as bless writes it;
    // never for a case, which git need not hold.
    let restore = |file: &str| format!("(see: git checkout HEAD -- /repo/d/{file})");
    let bless = "(see: cargo run -p visual-cli -- bless /repo/d)";
    let again = "then check again (see: cargo run -p visual-cli -- check /repo/d)";
    let directory = format!(": a directory stands where the file should be: move it away, {again}");
    let denied = format!(": make it readable, {again}");
    let (other, small) = (
        format!("ok       other {}\n", hash(OTHER)),
        format!("ok       small {}\n", hash(SMALL)),
    );
    for (kind, label, restored, hint) in [
        (io::ErrorKind::NotFound, "MISSING ", true, ""),
        (io::ErrorKind::InvalidData, "MISMATCH", true, ""),
        (io::ErrorKind::FileTooLarge, "MISMATCH", true, ""),
        (io::ErrorKind::IsADirectory, "FAILED  ", false, &*directory),
        (io::ErrorKind::NotADirectory, "FAILED  ", false, ""),
        (io::ErrorKind::PermissionDenied, "FAILED  ", false, &denied),
        (io::ErrorKind::Other, "FAILED  ", false, ""),
    ] {
        let check = |file: &str| {
            let mut memory = corpus(&blessed());
            memory.unreadable = Some((Path::new("d").join(file), kind));
            let (outcome, shown) = run_words(&mut memory, &["check", "d"]);
            (outcome.expect_err("refused").line(), shown)
        };
        // What is said of a file git holds, whose command written anew is of `what`.
        let given = |file: &str, what: &str| match (kind, restored) {
            (io::ErrorKind::NotFound, _) => format!(
                ": restore it {}, or write the {what} of a new directory {bless}",
                restore(file)
            ),
            (_, true) => format!(": restore it {}", restore(file)),
            (_, false) => hint.to_owned(),
        };
        assert_eq!(
            check("references.json"),
            (
                format!(
                    "error: cannot read d/references.json: unreadable{}",
                    given("references.json", "references")
                ),
                String::new()
            ),
            "{kind:?}"
        );
        let summary = if restored {
            format!(
                "restore display.json {}: when the renders or the display encoding are meant to \
                 change, bless rewrites the references and display.json {bless}",
                restore("display.json")
            )
        } else {
            "display.json cannot be read: fix it first".to_owned()
        };
        assert_eq!(
            check("display.json"),
            (
                format!("error: 1 problem(s), listed above; {summary}"),
                format!(
                    "{other}{small}{label} display.json: cannot read d/display.json: unreadable{}\n",
                    given("display.json", "display corpus")
                )
            ),
            "{kind:?}: the summary names no command its line does not"
        );
        assert_eq!(
            check("cases/small.json"),
            (
                "error: 1 problem(s), listed above; 1 case(s) cannot be rendered: fix them first"
                    .to_owned(),
                format!(
                    "{other}FAILED   small: cannot read d/cases/small.json: unreadable{hint}\n{}",
                    display_ok()
                )
            ),
            "{kind:?}"
        );
    }
}

/// A writer that takes as many lines as its count, then fails every write with no storage
/// space left, as a full disk would.
#[derive(Debug)]
struct Lines(usize);

impl Write for Lines {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.0 == 0 {
            return Err(io::Error::from(io::ErrorKind::StorageFull));
        }
        if buf.contains(&b'\n') {
            self.0 = self.0.saturating_sub(1);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn stops_at_whichever_line_stdout_refuses() {
    /// Two cases that differ from their references, and a reference without a case.
    fn differing() -> Memory {
        let wrong = "0".repeat(64);
        corpus(&format!(
            "{{\n  \"gone\": \"{wrong}\",\n  \"small\": \"{wrong}\"\n}}\n"
        ))
    }
    /// The blessed corpus, every case rendered.
    fn blessable() -> Memory {
        corpus(&blessed())
    }
    /// The blessed corpus and a case that cannot be rendered.
    fn broken() -> Memory {
        let mut files = corpus(&blessed());
        drop(
            files
                .files
                .insert(PathBuf::from("d/cases/broken.json"), b"{}".to_vec()),
        );
        files
    }
    // Every line of each output refused in turn: a case that differs, a case that cannot
    // be rendered, a stale reference, the display corpus, and bless's list of failures.
    /// A corpus made afresh, the command run on it, its output's lines, and what it shows.
    type Scenario = (fn() -> Memory, [&'static str; 2], usize, &'static str);
    let scenarios: [Scenario; 4] = [
        (differing, ["check", "d"], 4, "check, cases that differ"),
        (
            broken,
            ["check", "d"],
            4,
            "check, a case that cannot be rendered",
        ),
        (broken, ["bless", "d"], 1, "bless refused"),
        (blessable, ["bless", "d"], 2, "bless, what it wrote"),
    ];
    for (make, words, lines, what) in scenarios {
        assert_eq!(
            run_words(&mut make(), &words).1.lines().count(),
            lines,
            "{what}: its lines"
        );
        for taken in 0..lines {
            assert_eq!(
                run(&args(&words), &mut make(), &mut Lines(taken)),
                Err(CliError::Failed(
                    "cannot write to stdout: no storage space".to_owned()
                )),
                "{what}: line {taken} refused"
            );
        }
    }
}

/// The hash of the images of `bytes`, read as `export` writes them for the case `text`: each
/// value a little-endian 32-bit float, row by row from the top, image after image.
fn hash_of_export(text: &str, bytes: &[u8]) -> String {
    let case = parse_case(text).expect("a valid case");
    let size = case.size();
    let mut image = Image::try_new(size).expect("room for it");
    let mut hasher = visual_hash::ImageHasher::new(case.context().rate(), size, image.encoding());
    let per_image = image.values().len().checked_mul(4).expect("a small image");
    let images = usize::try_from(case.range().count()).expect("a small count");
    assert_eq!(
        Some(bytes.len()),
        per_image.checked_mul(images),
        "every value of every image, four bytes each"
    );
    for written in bytes.chunks_exact(per_image) {
        let (floats, _) = written.as_chunks::<4>();
        let mut values = floats.iter().map(|value| f32::from_le_bytes(*value));
        for row in image.rows_mut() {
            for value in row {
                *value = values.next().expect("a value per place");
            }
        }
        hasher.add(&image).expect("an image of the case's size");
    }
    hasher.finish().to_string()
}

#[test]
fn exports_every_case_row_by_row_as_its_hash_reads_it() {
    // Read back and hashed, each file gives its case's hash: the images, their order, their
    // rows and their values as rendered.
    let mut memory = corpus(&blessed());
    assert_eq!(
        run_words(&mut memory, &["export", "d", "o"]),
        (
            Ok(()),
            "wrote    other: 2 image(s) of 4x3 to o/other.rgba32f\nwrote    small: 5 image(s) of \
             17x9 to o/small.rgba32f\n"
                .to_owned()
        )
    );
    for (name, text) in [("other", OTHER), ("small", SMALL)] {
        let written = memory
            .files
            .get(&PathBuf::from(format!("o/{name}.rgba32f")))
            .expect("exported");
        assert_eq!(hash_of_export(text, written), hash(text), "{name}");
    }
    assert!(
        memory.dirs.contains(Path::new("o")),
        "its directory created"
    );
}

#[test]
fn appends_a_case_in_pieces_of_whole_rows_of_at_least_a_mib_then_what_is_left() {
    // Rows of 16 384 pixels are 256 KiB: four make the first piece of 1 MiB.
    let case = |height: u32| {
        format!(
            r#"{{"rate": [60, 1], "width": 16384, "height": {height}, "first": 0, "images": 1, "square": {{"side": 32768, "cycle": [1, 1]}}}}"#
        )
    };
    for (height, appends) in [
        (1, vec![262_144]),
        (4, vec![1_048_576]),
        (5, vec![1_048_576, 262_144]),
        (9, vec![1_048_576, 1_048_576, 262_144]),
    ] {
        let text = case(height);
        let mut memory = Memory::with(&[("d/cases/wide.json", text.as_str())]);
        let (result, _) = run_words(&mut memory, &["export", "d", "o"]);
        assert_eq!(result, Ok(()), "{height} rows");
        assert_eq!(memory.appends, appends, "{height} rows");
        let written = memory
            .files
            .get(Path::new("o/wide.rgba32f"))
            .expect("exported");
        assert_eq!(hash_of_export(&text, written), hash(&text), "{height} rows");
    }
}

#[test]
fn stops_a_case_at_its_first_piece_refused() {
    // Nine rows of 256 KiB make two full pieces then a last one: the first refused stops the
    // export there, its error named, with no other append tried, not even for the second
    // image, and the file left empty.
    let text = r#"{"rate": [60, 1], "width": 16384, "height": 9, "first": 0, "images": 2, "square": {"side": 32768, "cycle": [1, 1]}}"#;
    let mut memory = Memory::with(&[("d/cases/wide.json", text)]);
    memory.unappendable = Some(PathBuf::from("o/wide.rgba32f"));
    assert_eq!(
        run_words(&mut memory, &["export", "d", "o"]),
        (
            Err(CliError::Failed(
                "cannot write o/wide.rgba32f: read-only".to_owned()
            )),
            String::new()
        ),
        "the first piece refused"
    );
    assert_eq!(
        memory.refused_appends,
        vec![1_048_576],
        "the first full piece refused, no other append tried"
    );
    assert_eq!(
        memory.files.get(Path::new("o/wide.rgba32f")),
        Some(&Vec::new()),
        "the file left empty"
    );
}

#[test]
fn validates_every_case_before_writing_any_and_creates_its_directory() {
    let invalid = parse_case("{}").expect_err("no case").to_string();
    let mut memory = Memory::with(&[("d/cases/a.json", SMALL), ("d/cases/b.json", "{}")]);
    assert_eq!(
        run_words(&mut memory, &["export", "d", "o"]),
        (
            Err(CliError::Failed(format!("d/cases/b.json: {invalid}"))),
            String::new()
        ),
        "the second case refused"
    );
    assert!(
        memory.dirs.is_empty() && !memory.files.contains_key(Path::new("o/a.rgba32f")),
        "nothing created or written before it"
    );
    let mut refusing = corpus(&blessed());
    refusing.no_dirs = true;
    assert_eq!(
        run_words(&mut refusing, &["export", "d", "o/deeper"]),
        (
            Err(CliError::Failed(
                "cannot create o/deeper: read-only".to_owned()
            )),
            String::new()
        ),
        "a directory it cannot create"
    );
    // The fake refuses, as a disk does, a file whose directory nothing created.
    let mut fresh = Memory::default();
    assert_eq!(
        fresh
            .write(Path::new("o/x"), b"")
            .map_err(|error| error.kind()),
        Err(io::ErrorKind::NotFound),
        "no directory o"
    );
    assert!(fresh.create_dir_all(Path::new("o")).is_ok(), "o created");
    assert!(
        fresh.write(Path::new("o/x"), b"").is_ok(),
        "written once o exists"
    );
    assert!(
        fresh.write(Path::new("top.txt"), b"").is_ok(),
        "the current directory"
    );
}

#[test]
fn names_what_it_cannot_export_and_writes_nothing_after() {
    let failed = |message: &str| Err(CliError::Failed(message.to_owned()));
    let invalid = parse_case("{}").expect_err("no case").to_string();
    let mut bad = Memory::with(&[("d/cases/bad.json", "{}")]);
    assert_eq!(
        run_words(&mut bad, &["export", "d", "o"]),
        (
            failed(&format!("d/cases/bad.json: {invalid}")),
            String::new()
        ),
        "a case that is not valid"
    );
    assert_eq!(
        run_words(&mut Memory::default(), &["export", "d", "o"]),
        (
            failed("cannot list d/cases: no such directory"),
            String::new()
        ),
        "no case directory"
    );
    let mut unreadable = corpus(&blessed());
    unreadable.unreadable = Some((
        PathBuf::from("d/cases/other.json"),
        io::ErrorKind::PermissionDenied,
    ));
    assert_eq!(
        run_words(&mut unreadable, &["export", "d", "o"]),
        (
            failed("cannot read d/cases/other.json: unreadable"),
            String::new()
        ),
        "a case that cannot be read"
    );
    for refused in ["unwritable", "unappendable"] {
        let mut memory = corpus(&blessed());
        let target = Some(PathBuf::from("o/other.rgba32f"));
        if refused == "unwritable" {
            memory.unwritable = target;
        } else {
            memory.unappendable = target;
        }
        assert_eq!(
            run_words(&mut memory, &["export", "d", "o"]),
            (
                failed("cannot write o/other.rgba32f: read-only"),
                String::new()
            ),
            "{refused}"
        );
        assert!(
            !memory.files.contains_key(Path::new("o/small.rgba32f")),
            "{refused}: no case written after"
        );
    }
    let refusing = Seams {
        image: no_image_memory,
        encode: display_text,
    };
    let mut out = Vec::new();
    assert_eq!(
        crate::cli::run_with(
            &args(&["export", "d", "o"]),
            &mut corpus(&blessed()),
            &mut out,
            refusing
        ),
        failed(
            "d/cases/other.json: width and height: image 4x3 does not fit in this machine's \
             memory: 192 bytes are needed"
        ),
        "an image the machine cannot hold"
    );
    assert_eq!(
        run(
            &args(&["export", "d"]),
            &mut corpus(&blessed()),
            &mut Vec::new()
        ),
        Err(CliError::Usage("export expects <dir> <out>".to_owned())),
        "a usage error"
    );
    assert_eq!(
        run(
            &args(&["export", "d", "o"]),
            &mut corpus(&blessed()),
            &mut Lines(1)
        ),
        failed("cannot write to stdout: no storage space"),
        "a stdout that refuses the second line"
    );
}
