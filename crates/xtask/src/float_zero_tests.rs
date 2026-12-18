//! Tests of the zero tests gate.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use super::{
    IrBuild, ir_builds, ir_command, module_crate_types_gate, module_packages, zero_tests,
    zero_tests_gate,
};
use crate::ir::{FloatTest, Tested};
use crate::steps::{Cmd, Dir};
use crate::tests::Fake;

/// The limiter's constructor, as the IR names it, under a crate hash.
const NEW: &str = "_RNvMs2_NtCskvQkMQQkR5j_10audio_core7limiterNtB5_15LimiterSettings3new";

/// The same constructor under another crate hash, as after a version bump.
const NEW_BUMPED: &str = "_RNvMs2_NtCs0000000000_10audio_core7limiterNtB5_15LimiterSettings3new";

/// libm's square root, as the IR names it.
const SQRT: &str = "_RNvNtNtCsi2Md6BXtmUV_4libm4math4sqrt4sqrt";

/// A test of `function` with `predicate` on `tested`.
fn test(function: &str, predicate: &str, tested: Tested) -> FloatTest {
    FloatTest {
        function: function.to_owned(),
        predicate: predicate.to_owned(),
        tested,
    }
}

/// The register's reviews of two tests of the constructor and one of the square root.
const REGISTER: &str = "\
# The float tests a flushing host may answer otherwise, each reviewed.
#
<audio_core::limiter::LimiterSettings>::new | oge | zero | 2 -- a setting flushed first
libm::math::sqrt::sqrt | oeq | zero | 1 -- returns its operand, a zero of either sign
";

/// The modules as the gate takes them, each label owned.
fn owned(modules: Vec<(&str, Vec<FloatTest>)>) -> Vec<(String, Vec<FloatTest>)> {
    modules
        .into_iter()
        .map(|(label, tests)| (label.to_owned(), tests))
        .collect()
}

/// The details of the gate's failure on `modules` with `register`, or none.
fn problems(modules: Vec<(&str, Vec<FloatTest>)>, register: &str) -> Vec<String> {
    zero_tests_gate(&owned(modules), register)
        .err()
        .map_or_else(Vec::new, |failure| failure.details)
}

#[test]
fn accepts_the_tests_its_reviews_name_at_the_count_of_the_module_holding_the_most() {
    let modules = owned(vec![
        (
            "engine-64",
            vec![
                test(NEW, "oge", Tested::Zero),
                test(NEW, "oge", Tested::Zero),
                test(SQRT, "oeq", Tested::Zero),
            ],
        ),
        // Another module, under another crate hash, holding fewer: the most counts.
        (
            "engine-128",
            vec![
                test(NEW_BUMPED, "oge", Tested::Zero),
                test(SQRT, "oeq", Tested::Zero),
            ],
        ),
    ]);
    assert_eq!(zero_tests_gate(&modules, REGISTER), Ok(()));
}

#[test]
fn refuses_a_test_no_review_names_and_a_count_that_changed_in_the_order_of_what_they_name() {
    let modules = owned(vec![
        (
            "engine-64",
            vec![
                test(NEW, "oge", Tested::Zero),
                test(SQRT, "oeq", Tested::Zero),
                test(SQRT, "oeq", Tested::Zero),
            ],
        ),
        (
            "engine-128",
            vec![
                test(NEW, "oge", Tested::Zero),
                test(NEW, "ole", Tested::Zero),
                test(NEW, "oge", Tested::Subnormal),
                test(NEW, "is.fpclass 240", Tested::Class),
                test("planted", "une", Tested::Zero),
            ],
        ),
    ]);
    let failure = zero_tests_gate(&modules, REGISTER).err();
    assert_eq!(
        failure.as_ref().map(|failure| failure.summary.as_str()),
        Some(
            "6 float tests of a zero, a subnormal or the smallest normal differ from their \
             reviews in \
             float-zero-tests.txt"
        )
    );
    assert_eq!(
        failure.map(|failure| failure.details),
        Some(vec![
            String::from(
                "unreviewed: <audio_core::limiter::LimiterSettings>::new | is.fpclass 240 | \
                 class | 1 (in engine-128)"
            ),
            String::from(
                "unreviewed: <audio_core::limiter::LimiterSettings>::new | oge | subnormal | 1 \
                 (in engine-128)"
            ),
            String::from(
                "a count that changed: <audio_core::limiter::LimiterSettings>::new | oge | zero: \
                 1 in engine-64, 2 reviewed"
            ),
            String::from(
                "unreviewed: <audio_core::limiter::LimiterSettings>::new | ole | zero | 1 (in \
                 engine-128)"
            ),
            String::from(
                "a count that changed: libm::math::sqrt::sqrt | oeq | zero: 2 in engine-64, 1 \
                 reviewed"
            ),
            String::from("unreviewed: planted | une | zero | 1 (in engine-128)"),
        ])
    );
}

#[test]
fn names_the_first_module_holding_the_most() {
    let modules = vec![
        ("engine-16", vec![test(SQRT, "oeq", Tested::Zero)]),
        (
            "engine-32",
            vec![
                test(SQRT, "oeq", Tested::Zero),
                test(SQRT, "oeq", Tested::Zero),
            ],
        ),
        (
            "engine-64",
            vec![
                test(SQRT, "oeq", Tested::Zero),
                test(SQRT, "oeq", Tested::Zero),
            ],
        ),
    ];
    assert_eq!(
        problems(modules, "libm::math::sqrt::sqrt | oeq | zero | 3 -- why\n"),
        vec![String::from(
            "a count that changed: libm::math::sqrt::sqrt | oeq | zero: 2 in engine-32, 3 reviewed"
        )]
    );
}

#[test]
fn refuses_a_review_no_module_matches() {
    assert_eq!(
        problems(
            vec![("engine-64", vec![test(SQRT, "oeq", Tested::Zero)])],
            REGISTER
        ),
        vec![String::from(
            "a stale review: <audio_core::limiter::LimiterSettings>::new | oge | zero: no module \
             links such a test"
        )]
    );
    assert_eq!(
        problems(
            Vec::new(),
            "libm::math::sqrt::sqrt | oeq | zero | 1 -- why\n"
        ),
        vec![String::from(
            "a stale review: libm::math::sqrt::sqrt | oeq | zero: no module links such a test"
        )]
    );
}

#[test]
fn refuses_every_line_of_the_register_in_another_form() {
    let form = "the form is `<key> | <predicate> | <kind> | <count> -- <reason>`";
    for (register, line, why) in [
        ("", 0_usize, ""),
        ("#\n# a comment\n", 0, ""),
        ("\n", 1, "a review with no reason"),
        ("#a comment\n", 1, "a review with no reason"),
        ("f | oeq | zero | 1\n", 1, "a review with no reason"),
        (
            "# ok\nf | oeq | zero | 1 --why\n",
            2,
            "a review with no reason",
        ),
        (
            "f | oeq | zero -- why\n",
            1,
            "a review that is not four fields",
        ),
        (
            "f | oeq | zero | 1 | 2 -- why\n",
            1,
            "a review that is not four fields",
        ),
        (
            "f|oeq | zero | 1 -- why\n",
            1,
            "a review that is not four fields",
        ),
        (
            " | oeq | zero | 1 -- why\n",
            1,
            "a review with an empty field",
        ),
        (
            "f |  | zero | 1 -- why\n",
            1,
            "a review with an empty field",
        ),
        (
            "f | oeq |   | 1 -- why\n",
            1,
            "a review with an empty field",
        ),
        (
            "f | oeq | zero | 1 --  \n",
            1,
            "a review with an empty field",
        ),
        (
            "f | oeq | zero | 0 -- why\n",
            1,
            "a count that is not a positive decimal",
        ),
        (
            "f | oeq | zero | 01 -- why\n",
            1,
            "a count that is not a positive decimal",
        ),
        (
            "f | oeq | zero | +1 -- why\n",
            1,
            "a count that is not a positive decimal",
        ),
        (
            "f | oeq | zero | one -- why\n",
            1,
            "a count that is not a positive decimal",
        ),
        (
            "f | oeq | zero | 4294967296 -- why\n",
            1,
            "a count that is not a positive decimal",
        ),
        (
            "f | oeq | zero | 1 -- why\nf | oeq | zero | 2 -- again\n",
            2,
            "a review repeated",
        ),
    ] {
        let expected = if line == 0 {
            Ok(())
        } else {
            Err(alloc::format!("float-zero-tests.txt:{line}: {why}: {form}"))
        };
        assert_eq!(
            zero_tests_gate(&[], register).map_err(|failure| failure.summary),
            expected,
            "{register:?}"
        );
    }
}

#[test]
fn builds_the_modules_of_each_package_that_proves_its_build_reproducible() {
    assert_eq!(
        module_packages(),
        [
            "bindings/audio-wasm",
            "bindings/visual-wasm",
            "bindings/web-page"
        ]
    );
    assert_eq!(
        ir_command("bindings/web-page"),
        Cmd {
            program: "pnpm",
            args: vec![String::from("--silent"), String::from("test:ir")],
            dir: Dir::Package("bindings/web-page"),
            env: Vec::new(),
            sizing: crate::Sizing::Plain,
        }
    );
}

/// A line of `pnpm test:ir` for the module `file` at `wasm` with the IR files `ir`.
fn printed(file: &str, wasm: &str, ir: &[&str]) -> String {
    serde_json::json!({ "file": file, "wasm": wasm, "ir": ir }).to_string()
}

#[test]
fn reads_each_module_pnpm_test_ir_prints() {
    let output = format!(
        "{}\n{}\n",
        printed(
            "engine-16.wasm",
            "/t/a.wasm",
            &["/t/deps/a.ll", "/t/deps/b.ll"]
        ),
        printed("engine-32.wasm", "/u/a.wasm", &[])
    );
    assert_eq!(
        ir_builds("bindings/audio-wasm", &output),
        Ok(vec![
            IrBuild {
                file: String::from("engine-16.wasm"),
                wasm: String::from("/t/a.wasm"),
                ir: vec![String::from("/t/deps/a.ll"), String::from("/t/deps/b.ll")],
            },
            IrBuild {
                file: String::from("engine-32.wasm"),
                wasm: String::from("/u/a.wasm"),
                ir: Vec::new(),
            },
        ])
    );
}

#[test]
fn refuses_a_line_that_is_no_module_s_ir_and_no_module_at_all() {
    for line in [
        String::from("the module differs"),
        String::from("[]"),
        String::from("{}"),
        String::from(r#"{"file":"a","wasm":"b"}"#),
        String::from(r#"{"file":"a","wasm":"b","ir":[],"more":1}"#),
        String::from(r#"{"file":1,"wasm":"b","ir":[]}"#),
        String::from(r#"{"file":"a","wasm":null,"ir":[]}"#),
        String::from(r#"{"file":"a","wasm":"b","ir":"c"}"#),
        String::from(r#"{"file":"a","wasm":"b","ir":["c",2]}"#),
        String::from(r#"{"files":"a","wasm":"b","ir":[]}"#),
        String::new(),
    ] {
        let output = format!("{}\n{line}\n", printed("x.wasm", "/x.wasm", &[]));
        assert_eq!(
            ir_builds("bindings/web-page", &output).map_err(|failure| failure.summary),
            Err(format!(
                "pnpm test:ir in bindings/web-page printed a line that is not a module's IR: \
                 {line}"
            )),
            "{line}"
        );
    }
    assert_eq!(
        ir_builds("bindings/web-page", "").map_err(|failure| failure.summary),
        Err(String::from(
            "pnpm test:ir in bindings/web-page printed no module"
        ))
    );
}

/// The bytes of a module of version 1 whose name section names `functions`, as text: every
/// size and name under 128 bytes, which the fake runner's files hold.
fn named_module(functions: &[&str]) -> String {
    let sized = |bytes: &[u8]| -> Vec<u8> {
        let mut out = vec![u8::try_from(bytes.len()).unwrap_or(u8::MAX)];
        out.extend_from_slice(bytes);
        out
    };
    let mut names = vec![u8::try_from(functions.len()).unwrap_or(u8::MAX)];
    for (index, name) in (0_u8..).zip(functions) {
        names.push(index);
        names.extend(sized(name.as_bytes()));
    }
    let mut content = sized(b"name");
    content.push(1);
    content.extend(sized(&names));
    let mut module = b"\0asm\x01\0\0\0".to_vec();
    module.push(0);
    module.extend(sized(&content));
    String::from_utf8(module).unwrap_or_default()
}

/// IR defining libm's square root, which compares with zero, and a function no module
/// links, which compares too.
const IR: &str = "\
define internal double @_RNvNtNtCsi2Md6BXtmUV_4libm4math4sqrt4sqrt(double %x) {
  %a = fcmp oeq double %x, 0.000000e+00
  ret double %x
}
define internal i1 @unlinked(double %x) {
  %a = fcmp une double %x, 0.000000e+00
  ret i1 %a
}
";

/// A fake repository whose every module package builds one module, `<package>.wasm`,
/// linking the square root, whose IR is [`IR`], and whose register reviews it.
fn built() -> Fake {
    let mut fake = Fake::default();
    let line = printed("page.wasm", "/t/ir/page.wasm", &["/t/ir/deps/libm.ll"]);
    for (key, value) in [
        (
            String::from("capture pnpm --silent test:ir"),
            format!("{line}\n"),
        ),
        (
            String::from("/t/ir/page.wasm"),
            named_module(&[SQRT, "engine_limiter"]),
        ),
        (String::from("/t/ir/deps/libm.ll"), String::from(IR)),
        (
            String::from("float-zero-tests.txt"),
            String::from("libm::math::sqrt::sqrt | oeq | zero | 1 -- returns its operand\n"),
        ),
    ] {
        assert!(fake.files.insert(key, value).is_none(), "fresh fake");
    }
    fake
}

#[test]
fn refuses_an_unreviewed_float_test_through_its_step() {
    let mut fake = built();
    assert_eq!(
        zero_tests(&mut fake),
        Ok(()),
        "the function linked, reviewed"
    );
    assert_eq!(
        fake.ran,
        [
            "capture pnpm --silent test:ir",
            "read /t/ir/page.wasm",
            "read /t/ir/deps/libm.ll",
            "capture pnpm --silent test:ir",
            "read /t/ir/page.wasm",
            "read /t/ir/deps/libm.ll",
            "capture pnpm --silent test:ir",
            "read /t/ir/page.wasm",
            "read /t/ir/deps/libm.ll",
            "read float-zero-tests.txt",
        ],
        "each package built, each module and its IR read, then the register"
    );
    // The function the module did not link becomes linked: its test is refused.
    let mut linked = built();
    let _replaced = linked.files.insert(
        String::from("/t/ir/page.wasm"),
        named_module(&[SQRT, "unlinked"]),
    );
    assert_eq!(
        zero_tests(&mut linked).map_err(|failure| (failure.summary, failure.details)),
        Err((
            String::from(
                "1 float tests of a zero, a subnormal or the smallest normal differ from their \
                 reviews in \
                 float-zero-tests.txt"
            ),
            vec![String::from(
                "unreviewed: unlinked | une | zero | 1 (in page.wasm)"
            )]
        ))
    );
}

#[test]
fn says_which_build_or_file_failed() {
    let failed = |edit: &dyn Fn(&mut Fake)| {
        let mut fake = built();
        edit(&mut fake);
        zero_tests(&mut fake).map_err(|failure| failure.summary)
    };
    assert_eq!(
        failed(&|fake| fake.fail = Some(String::from("pnpm --silent test:ir"))),
        Err(String::from(
            "the IR build of the modules of bindings/audio-wasm failed: `pnpm --silent \
             test:ir` exited with code 3"
        ))
    );
    for (file, said) in [
        ("/t/ir/page.wasm", "cannot read /t/ir/page.wasm: missing"),
        (
            "/t/ir/deps/libm.ll",
            "cannot read /t/ir/deps/libm.ll: missing",
        ),
        (
            "float-zero-tests.txt",
            "cannot read float-zero-tests.txt: missing",
        ),
    ] {
        assert_eq!(
            failed(&|fake| {
                let _removed = fake.files.remove(file);
            }),
            Err(String::from(said)),
            "{file}"
        );
    }
    assert_eq!(
        failed(&|fake| {
            let _replaced = fake
                .files
                .insert(String::from("/t/ir/page.wasm"), String::from("\0asm"));
        }),
        Err(String::from(
            "/t/ir/page.wasm: not a WebAssembly module of version 1"
        ))
    );
    assert_eq!(
        failed(&|fake| {
            let _replaced = fake.files.insert(
                String::from("/t/ir/deps/libm.ll"),
                String::from("define void @f() {\n  %a = fcmp oeq double %x, 0x1\n}\n"),
            );
        }),
        Err(String::from(
            "/t/ir/deps/libm.ll: line 2: an operand the gate does not read: 0x1: %a = fcmp oeq \
             double %x, 0x1"
        ))
    );
    assert_eq!(
        failed(&|fake| {
            let _replaced = fake.files.insert(
                String::from("capture pnpm --silent test:ir"),
                String::from("differs\n"),
            );
        }),
        Err(String::from(
            "pnpm test:ir in bindings/audio-wasm printed a line that is not a module's IR: \
             differs"
        ))
    );
}

/// The manifest of a module's crate declaring its library as `crate_types`, a line of the
/// `[lib]` table, below a comment.
fn module_manifest(crate_types: &str) -> String {
    format!(
        "[package]\nname = \"m\"\n\n[lib]\n# cdylib: the module; rlib: its native tests.\n\
         {crate_types}\n\n[dependencies]\n"
    )
}

/// A line a manifest is refused at (none: the manifest itself), and what it says.
type Refusal = (Option<usize>, String);

/// The manifests of a module's crate that declare its crate types in another form than
/// `one`, the one line, each with the lines refused and what each says (none: the manifest
/// itself).
fn other_crate_type_forms(one: &str) -> Vec<(String, Vec<Refusal>)> {
    // The line of `module_manifest` that holds its crate types.
    let at = Some(6);
    let other = |line: &str| format!("`{line}` names a crate type in another form");
    vec![
        (
            module_manifest("crate-type = [\"cdylib\"]"),
            vec![(at, other("crate-type = [\"cdylib\"]"))],
        ),
        (
            module_manifest("crate-type = [\"rlib\", \"cdylib\"]"),
            vec![(at, other("crate-type = [\"rlib\", \"cdylib\"]"))],
        ),
        (
            module_manifest("crate_type = [\"cdylib\", \"rlib\"]"),
            vec![(at, other("crate_type = [\"cdylib\", \"rlib\"]"))],
        ),
        (
            module_manifest("\"crate-type\" = [\"cdylib\", \"rlib\"]"),
            vec![(at, other("\"crate-type\" = [\"cdylib\", \"rlib\"]"))],
        ),
        (
            module_manifest("crate-type=[\"cdylib\",\"rlib\"]"),
            vec![(at, other("crate-type=[\"cdylib\",\"rlib\"]"))],
        ),
        (
            module_manifest("crate-type = [\"cdylib\", \"rlib\"] # both"),
            vec![(at, other("crate-type = [\"cdylib\", \"rlib\"] # both"))],
        ),
        (
            module_manifest("crate-type = [\n    \"cdylib\",\n    \"rlib\",\n]"),
            vec![(at, other("crate-type = ["))],
        ),
        (
            module_manifest(&format!("# {one} below\n{one}")),
            vec![(at, other(&format!("# {one} below")))],
        ),
        (
            module_manifest(&format!("{one}\n{one}")),
            vec![(Some(7), "the crate types declared again".to_owned())],
        ),
        (
            format!(
                "{}lib.crate-type = [\"cdylib\", \"rlib\"]\n",
                module_manifest("")
            ),
            vec![(Some(9), other("lib.crate-type = [\"cdylib\", \"rlib\"]"))],
        ),
        (
            format!(
                "lib.crate-type = [\"cdylib\", \"rlib\"]\n{}",
                module_manifest("")
            ),
            vec![(Some(1), other("lib.crate-type = [\"cdylib\", \"rlib\"]"))],
        ),
        (
            format!("lib = {{ {one} }}\n[package]\nname = \"m\"\n"),
            vec![(Some(1), other(&format!("lib = {{ {one} }}")))],
        ),
        (
            format!("[package]\nname = \"m\"\n\n[dependencies]\n{one}\n"),
            vec![(Some(5), other(one))],
        ),
        (
            format!("[package]\nname = \"m\"\n\n[[lib]]\n{one}\n"),
            vec![(Some(5), other(one))],
        ),
        (
            format!("[package]\nname = \"m\"\n\n[ lib ]\n{one}\n"),
            vec![(Some(5), other(one))],
        ),
        (
            format!("[package]\nname = \"m\"\n\n[lib] # the module\n{one}\n"),
            vec![(Some(5), other(one))],
        ),
        (
            module_manifest(""),
            vec![(None, "no crate type".to_owned())],
        ),
        (
            "[package]\nname = \"m\"\n".to_owned(),
            vec![(None, "no crate type".to_owned())],
        ),
    ]
}

#[test]
fn holds_each_module_crate_to_both_kinds_of_crate() {
    // Finding A3 of the fifth catch-up review of xtask and CI: the zero tests gate reads the IR
    // of each crate of a module, which holds only while cargo builds them without LTO, as it
    // builds a crate of both kinds; a dated comment alone held that.
    let one = "crate-type = [\"cdylib\", \"rlib\"]";
    let manifests = |text: &str| -> Vec<(String, String)> {
        module_packages()
            .into_iter()
            .map(|dir| (format!("{dir}/Cargo.toml"), text.to_owned()))
            .chain([("crates/x/Cargo.toml".to_owned(), "[lib]\n".to_owned())])
            .collect()
    };
    assert_eq!(
        module_crate_types_gate(&manifests(&module_manifest(one))),
        Ok(())
    );
    // Each module's manifest refused at the lines given, each with what it says.
    let refused = |lines: &[(Option<usize>, &str)]| -> Result<(), crate::steps::Failure> {
        let details: Vec<String> = module_packages()
            .into_iter()
            .flat_map(|dir| {
                lines.iter().map(move |(line, problem)| {
                    let at = line.map_or_else(String::new, |line| format!(":{line}"));
                    format!(
                        "{dir}/Cargo.toml{at}: {problem}: declare `crate-type = [\"cdylib\", \
                         \"rlib\"]` under `[lib]`, the one form read, since the zero tests gate \
                         reads the IR of each crate of a module, which cargo builds without LTO \
                         for a crate of both kinds"
                    )
                })
            })
            .collect();
        Err(crate::steps::Failure {
            summary: format!("{} problems, listed above", details.len()),
            details,
            usage: false,
        })
    };
    for (text, lines) in other_crate_type_forms(one) {
        let lines: Vec<(Option<usize>, &str)> = lines
            .iter()
            .map(|(line, problem)| (*line, problem.as_str()))
            .collect();
        assert_eq!(
            module_crate_types_gate(&manifests(&text)),
            refused(&lines),
            "{text}"
        );
    }
    assert_eq!(
        module_crate_types_gate(&[]),
        Err(crate::steps::Failure {
            summary: format!("{} problems, listed above", module_packages().len()),
            details: module_packages()
                .into_iter()
                .map(|dir| format!("{dir}/Cargo.toml: no manifest of the module's crate"))
                .collect(),
            usage: false,
        }),
        "no manifest"
    );
}
