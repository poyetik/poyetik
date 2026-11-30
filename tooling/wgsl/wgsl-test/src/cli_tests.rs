//! Tests of the command line: every command, every usage error, each problem said on one
//! line, and stdout closed or refusing.

use std::io::{self, Write};

use std::ffi::OsString;

use super::{
    CliError, MAX_SOURCE_BYTES, USAGE, arguments, opened, quieted, read_at_most, read_source,
    readable, run,
};

/// A valid module, its tier declared.
const VALID: &str = "// tier: exact\nfn f() -> u32 { return 1u; }\n";

/// A module refused at line 3, column 12 (a u32 returned for an f32), its tier declared.
const INVALID: &str = "// tier: measured\nfn f() -> f32 {\n    return 1u;\n}\n";

/// A valid module that declares no tier.
const UNDECLARED: &str = "fn f() -> u32 { return 1u; }\n";

/// A valid module whose tier is misspelt, at line 2.
const MISSPELT: &str = "// A shader.\n// Tier: exact\nfn f() -> u32 { return 1u; }\n";

/// Runs `args` over the files `valid.wgsl`, `invalid.wgsl`, `undeclared.wgsl` and
/// `misspelt.wgsl` (and no other), and returns the outcome and what was written on stdout.
fn ran(args: &[&str]) -> (Result<(), CliError>, String) {
    let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
    let mut read = |path: &str| match path {
        "valid.wgsl" => Ok(VALID.to_owned()),
        "invalid.wgsl" => Ok(INVALID.to_owned()),
        "undeclared.wgsl" => Ok(UNDECLARED.to_owned()),
        "misspelt.wgsl" => Ok(MISSPELT.to_owned()),
        _ => Err(io::Error::new(io::ErrorKind::NotFound, "no such file")),
    };
    let mut out = Vec::new();
    let outcome = run(&args, &mut read, &mut out);
    (outcome, String::from_utf8(out).expect("UTF-8"))
}

/// The usage error of `reason`.
fn usage(reason: &str) -> Result<(), CliError> {
    Err(CliError {
        code: 2,
        line: format!(
            "{reason} (see: cargo run --manifest-path \"$(git rev-parse --show-toplevel)/tooling/wgsl/wgsl-test/Cargo.toml\" -- help)"
        ),
    })
}

/// The failure of the work saying `line`.
fn failed(line: &str) -> Result<(), CliError> {
    Err(CliError {
        code: 1,
        line: line.to_owned(),
    })
}

#[test]
fn prints_its_usage_for_help_alone() {
    assert_eq!(
        ran(&["help"]),
        (Ok(()), USAGE.to_owned()),
        "the usage, whole"
    );
    assert!(USAGE.starts_with("usage: wgsl-test <command>\n"), "{USAGE}");
}

#[test]
fn refuses_each_usage_error_with_code_2() {
    for (args, reason) in [
        (&[][..], "no command"),
        (&["validate"][..], "validate names no file"),
        (&["help", "validate"][..], "help takes no argument"),
        (&["check"][..], "unknown command \"check\""),
        (&["check", "x.wgsl"][..], "unknown command \"check\""),
        (
            &["a\u{1b}[2J\nerror: forged"][..],
            "unknown command \"a\\u{1b}[2J\\u{a}error: forged\"",
        ),
    ] {
        assert_eq!(ran(args), (usage(reason), String::new()), "{args:?}");
    }
    let refused = usage("no command").expect_err("refused");
    assert_eq!(
        (refused.code(), refused.line()),
        (
            2,
            "no command (see: cargo run --manifest-path \"$(git rev-parse --show-toplevel)/tooling/wgsl/wgsl-test/Cargo.toml\" -- help)"
        )
    );
}

#[test]
fn accepts_valid_files_silently() {
    assert_eq!(
        ran(&["validate", "valid.wgsl", "valid.wgsl"]),
        (Ok(()), String::new()),
        "nothing to say"
    );
}

#[test]
fn says_each_refused_file_on_one_line_then_counts_them() {
    let (outcome, out) = ran(&["validate", "invalid.wgsl", "valid.wgsl", "gone.wgsl"]);
    assert_eq!(
        outcome,
        failed("2 of 3 file(s) refused, listed above"),
        "the refused counted among the files"
    );
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "one line each, in order: {out}");
    assert!(
        lines
            .first()
            .is_some_and(|line| line.starts_with("invalid.wgsl:3:12: invalid: Function [0]")),
        "the file, the position, the stage and naga's message: {out}"
    );
    assert_eq!(
        lines.get(1).copied(),
        Some("gone.wgsl: cannot read: no such file"),
        "a file that cannot be read: {out}"
    );
}

#[test]
fn refuses_a_file_that_declares_no_tier_or_misspells_it() {
    // Before naga reads it: every file the command line validates declares its proof tier,
    // so that the WGSL gate holds every tracked shader to one.
    let (outcome, out) = ran(&["validate", "undeclared.wgsl", "misspelt.wgsl", "valid.wgsl"]);
    assert_eq!(
        outcome,
        failed("2 of 3 file(s) refused, listed above"),
        "both refused, the valid one not"
    );
    assert_eq!(
        out,
        "undeclared.wgsl: no tier: no tier declared: write one line of \"// tier: exact\", \
         \"// tier: measured\", \"// tier: not-guaranteed\" in the comments that open the file\n\
         misspelt.wgsl:2:1: no tier: \"// Tier: exact\" declares no tier: write one line of \
         \"// tier: exact\", \"// tier: measured\", \"// tier: not-guaranteed\" in the comments \
         that open the file\n",
        "one line each, the misspelt one at its line"
    );
}

#[test]
fn escapes_a_file_name_that_would_drive_the_terminal() {
    let (_, out) = ran(&["validate", "a\nerror: forged.wgsl"]);
    assert_eq!(
        out, "a\\u{a}error: forged.wgsl: cannot read: no such file\n",
        "one line, the name escaped"
    );
}

/// A stdout that refuses every write with `kind`.
struct Refusing(io::ErrorKind);

impl Write for Refusing {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(self.0, "refused"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn keeps_its_outcome_when_stdout_is_closed() {
    let mut read = |_: &str| Ok(INVALID.to_owned());
    for (args, outcome) in [
        (vec!["help"], Ok(())),
        (
            vec!["validate", "a.wgsl"],
            failed("1 of 1 file(s) refused, listed above"),
        ),
    ] {
        let args: Vec<String> = args.into_iter().map(str::to_owned).collect();
        assert_eq!(
            run(&args, &mut read, &mut Refusing(io::ErrorKind::BrokenPipe)),
            outcome,
            "{args:?}"
        );
    }
}

/// A stdout refusing every line with `0`'s kind and the text `1`.
struct RefusingWith(io::ErrorKind, &'static str);

impl Write for RefusingWith {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(self.0, self.1))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn says_a_refusal_of_stdout_made_safe() {
    // The system's text is shown as every other: escaped, on one line (finding A4-4 of the
    // second deep review of WGSL block 1).
    let mut read = |_: &str| Ok(INVALID.to_owned());
    let args = vec!["help".to_owned()];
    assert_eq!(
        run(
            &args,
            &mut read,
            &mut RefusingWith(io::ErrorKind::Other, "two\nlines\u{1b}[31m")
        ),
        failed("cannot write to stdout: two\\u{a}lines\\u{1b}[31m"),
        "escaped"
    );
}

#[test]
fn fails_when_stdout_refuses_a_line_for_another_reason() {
    let mut read = |_: &str| Ok(INVALID.to_owned());
    for args in [vec!["help"], vec!["validate", "a.wgsl"]] {
        let args: Vec<String> = args.into_iter().map(str::to_owned).collect();
        assert_eq!(
            run(&args, &mut read, &mut Refusing(io::ErrorKind::Other)),
            failed("cannot write to stdout: refused"),
            "{args:?}"
        );
    }
}

#[test]
fn takes_utf_8_arguments_and_refuses_others_as_a_usage_error() {
    assert_eq!(
        arguments(vec![OsString::from("validate"), OsString::from("é.wgsl")]),
        Ok(vec!["validate".to_owned(), "é.wgsl".to_owned()]),
        "UTF-8 arguments, kept in order"
    );
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        assert_eq!(
            arguments(vec![
                OsString::from("validate"),
                OsString::from_vec(vec![b'a', 0xff]),
                OsString::from_vec(vec![0xfe]),
            ]),
            Err(usage("argument 2 is not valid UTF-8").expect_err("a usage error")),
            "the first argument that is not UTF-8, by its position, and no other file read"
        );
    }
}

#[test]
fn reads_a_source_up_to_naga_s_32_bit_positions() {
    assert_eq!(
        MAX_SOURCE_BYTES,
        u64::from(u32::MAX),
        "naga's largest offset"
    );
    assert_eq!(
        read_source(&mut VALID.as_bytes()).ok().as_deref(),
        Some(VALID),
        "a source whole"
    );
    assert_eq!(
        read_at_most(&mut b"abc".as_slice(), 3).ok().as_deref(),
        Some("abc"),
        "kept at the bound"
    );
    let past = read_at_most(&mut b"abcd".as_slice(), 3).expect_err("one byte past it");
    assert_eq!(
        (past.kind(), past.to_string()),
        (
            io::ErrorKind::FileTooLarge,
            "larger than 3 bytes, more than naga's 32-bit positions address".to_owned()
        ),
        "refused one byte past the bound"
    );
    let endless = read_at_most(&mut io::repeat(b'x'), 3).expect_err("endless");
    assert_eq!(
        (endless.kind(), endless.to_string()),
        (
            io::ErrorKind::FileTooLarge,
            "larger than 3 bytes, more than naga's 32-bit positions address".to_owned()
        ),
        "an endless input refused once past the bound, never held whole"
    );
    for cut in ["abcé".as_bytes(), b"abc\xff".as_slice()] {
        let cut_past = read_at_most(&mut &*cut, 3).expect_err("past the bound");
        assert_eq!(
            cut_past.kind(),
            io::ErrorKind::FileTooLarge,
            "too large first, wherever the bound cuts a character: {cut_past}"
        );
    }
    // Its own words and the tool's position, never std's byte index (finding A8-8 of the
    // second deep review of WGSL block 1).
    for (bytes, said) in [
        (&b"\xff"[..], "not UTF-8: byte 0xff at line 1, column 1"),
        (&b"a\n\xc3("[..], "not UTF-8: byte 0xc3 at line 2, column 1"),
        (&b"ab\xe9"[..], "not UTF-8: byte 0xe9 at line 1, column 3"),
    ] {
        let not_utf_8 = read_at_most(&mut &*bytes, 8).expect_err("not UTF-8");
        assert_eq!(
            (not_utf_8.kind(), not_utf_8.to_string()),
            (io::ErrorKind::InvalidData, said.to_owned()),
            "{bytes:?}"
        );
    }
}

#[test]
fn reads_regular_files_of_a_size_naga_addresses_only() {
    assert!(readable(true, 0).is_ok(), "an empty file");
    assert!(readable(true, 4_294_967_295).is_ok(), "the largest");
    let past = readable(true, 4_294_967_296).expect_err("one byte past it");
    assert_eq!(
        (past.kind(), past.to_string()),
        (
            io::ErrorKind::FileTooLarge,
            "larger than 4294967295 bytes, more than naga's 32-bit positions address".to_owned()
        ),
        "refused before it is read"
    );
    for bytes in [0, 4_294_967_296] {
        let other = readable(false, bytes).expect_err("no regular file");
        assert_eq!(
            (other.kind(), other.to_string()),
            (io::ErrorKind::InvalidInput, "not a regular file".to_owned()),
            "a folder, a pipe that would block, a device that never ends"
        );
    }
}

/// The threads of the panics the test's hook is given, in order.
static SAID: std::sync::Mutex<Vec<Option<String>>> = std::sync::Mutex::new(Vec::new());

#[test]
fn keeps_silent_a_panic_on_naga_s_thread_only() {
    // The process's hook, for the test's span: one that records the thread of each panic it
    // is given, under the binary's, then the process's own put back. A panic of another test
    // meanwhile is recorded too, under its own thread's name, which the assertions ignore.
    let original = std::panic::take_hook();
    std::panic::set_hook(quieted(Box::new(|_| {
        SAID.lock()
            .expect("the record")
            .push(std::thread::current().name().map(str::to_owned));
    })));
    let panicked = |name: &str| {
        std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(|| std::panic::panic_any("boom"))
            .expect("a thread")
            .join()
            .map_err(|payload| payload.downcast_ref::<&str>().copied())
    };
    let (on_naga, elsewhere) = (panicked("wgsl-test naga"), panicked("another"));
    std::panic::set_hook(original);
    assert_eq!(
        (on_naga, elsewhere),
        (Err(Some("boom")), Err(Some("boom"))),
        "both threads panicked, with the test's message"
    );
    let said = SAID.lock().expect("the record").clone();
    assert_eq!(
        (
            said.contains(&Some("wgsl-test naga".to_owned())),
            said.contains(&Some("another".to_owned()))
        ),
        (false, true),
        "naga's thread silent, every other said: {said:?}"
    );
}

#[test]
fn opens_a_regular_file_to_read_it_whole_and_refuses_a_missing_one() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cli.rs");
    let source =
        opened(path.to_str().expect("a path of UTF-8")).and_then(|mut file| read_source(&mut file));
    assert_eq!(
        source
            .map(|text| text.contains("pub fn opened(path: &str)"))
            .map_err(|refused| refused.kind()),
        Ok(true),
        "this source read whole through its handle"
    );
    assert_eq!(
        opened(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("no-such-file")
                .to_str()
                .expect("a path of UTF-8")
        )
        .map(drop)
        .map_err(|refused| refused.kind()),
        Err(io::ErrorKind::NotFound),
        "no such file"
    );
}
