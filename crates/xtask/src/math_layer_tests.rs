//! Tests of the math layer gate: which crates may compute in floating point, and how.

use crate::tests::{
    CHANGES_MODE, FAKE_JOBS, ONE_UNSAFE_OPERATION, audited, failed, fixture_metadata, found,
    lifting, parsed, reports, unsafe_gate,
};
use crate::{Action, Failure, Mode, UNSAFE_FILES, check_steps};

/// [`crate::math_layer_gate`] on `metadata` and `sources`, read by [`parsed`].
fn math_layer_gate(metadata: &str, sources: &[(String, String)]) -> Result<(), Failure> {
    crate::math_layer_gate(metadata, &parsed(sources))
}

/// The texts that hold `attribute` somewhere but not among the leading inner attributes of
/// the file: in a block comment, in a raw string, in an inline module, after an item, after
/// an outer doc comment.
fn misplaced(attribute: &str) -> [String; 5] {
    [
        format!("/* {attribute} */\nfn f() {{}}\n"),
        format!("const S: &str = r#\"\n{attribute}\n\"#;\n"),
        format!("mod inner {{\n    {attribute}\n}}\n"),
        format!("fn f() {{}}\n{attribute}\n"),
        format!("/// An item.\n{attribute}\nfn f() {{}}\n"),
    ]
}

#[test]
fn requires_each_forbid_as_a_leading_inner_attribute_of_its_file() {
    let forbid = format!("#![forbid({}_{})]", "unsafe", "code");
    let audited_sources: Vec<(String, String)> = UNSAFE_FILES
        .iter()
        .map(|path| ((*path).to_owned(), audited(path)))
        .collect();
    let root = "crates/audio-cli/src/main.rs";
    let unsafe_site = |text: &str| {
        let mut sources = audited_sources.clone();
        sources.push((root.to_owned(), text.to_owned()));
        unsafe_gate(&sources)
    };
    let assembly = crate::ASSEMBLY_FILES[0];
    let assembly_site = |text: &str| {
        let mut sources = audited_sources.clone();
        for (path, held) in &mut sources {
            if path == assembly {
                *held = format!(
                    "{}{text}fn g() {{\n    unsafe {{\n        ::core::arch::asm!(\"nop\");\n    }}\n}}\n",
                    lifting()
                );
            }
        }
        unsafe_gate(&sources)
    };
    let module = "crates/audio-core/src/plan.rs";
    let math_site = |path: &str, text: &str| {
        math_layer_gate(r#"{"packages":[]}"#, &[(path.to_owned(), text.to_owned())])
    };
    let (float, arithmetic) = (crate::BOX_FLOAT_FORBID, crate::ENGINE_ARITHMETIC_FORBID);
    assert_eq!(unsafe_site(&leading(&forbid)), Ok(()), "{forbid}");
    assert_eq!(
        assembly_site(&leading(ONE_UNSAFE_OPERATION)),
        Ok(()),
        "{ONE_UNSAFE_OPERATION}"
    );
    assert_eq!(
        math_site(crate::BOX_ROOT, &leading(float)),
        Ok(()),
        "{float}"
    );
    assert_eq!(
        math_site(module, &leading(arithmetic)),
        Ok(()),
        "{arithmetic}"
    );
    for text in misplaced(&forbid) {
        assert_eq!(
            unsafe_site(&text),
            failed(format!(
                "the lint against unsafe code: {root} does not hold `{forbid}`"
            )),
            "{text}"
        );
    }
    for text in misplaced(ONE_UNSAFE_OPERATION) {
        let found = assembly_site(&text);
        assert!(
            reports(
                &found,
                "the lint against unsafe code",
                &format!(
                    "{assembly} does not hold `{ONE_UNSAFE_OPERATION}`: an unsafe block of it \
                     could hold more than its assembly call"
                )
            ),
            "{text}: {found:?}"
        );
    }
    for (path, attribute) in [
        (crate::BOX_ROOT, float),
        (crate::VISUAL_BOX_ROOT, float),
        (module, arithmetic),
    ] {
        for text in misplaced(attribute) {
            let found = math_site(path, &text);
            assert!(
                reports(
                    &found,
                    MATH_LAYER,
                    &format!("{path} does not hold `{attribute}`")
                ),
                "{text}: {found:?}"
            );
        }
    }
}

/// The summary of the math layer gate's failures.
const MATH_LAYER: &str = "box arithmetic only through the math layer (audio-core, \
                          audio-testkit only may depend on libm; box code names no raw float, \
                          libm, host or delivery, and computes no float; no iterator reduction \
                          outside the math layer; code comes in by `mod` alone)";

#[test]
fn refuses_libm_outside_the_math_layer_and_the_measurements() {
    let gate = |dependencies: &str| {
        math_layer_gate(
            &format!(
                r#"{{"packages":[{{"name":"audio-core","dependencies":[{{"name":"libm","kind":null}}]}},{{"name":"audio-testkit","dependencies":[{{"name":"libm","kind":null}}]}},{{"name":"audio-boxes","dependencies":{dependencies}}}]}}"#
            ),
            &[],
        )
    };
    let refused = |name: &str| {
        Err(Failure::from(format!(
            "{MATH_LAYER}: {name} depends on libm: only the crates of CrateRole::Libm \
             (audio-core, audio-testkit) may depend on it"
        )))
    };
    assert_eq!(
        gate("[]"),
        Ok(()),
        "the math layer and the measurements may"
    );
    assert_eq!(
        gate(r#"[{"name":"libm","kind":"dev"}]"#),
        Ok(()),
        "a test's reference may"
    );
    assert_eq!(
        gate(r#"[{"name":"libm","kind":null}]"#),
        refused("audio-boxes"),
        "a box crate may not"
    );
    assert_eq!(
        gate(r#"[{"name":"libm","kind":"build","rename":"math"}]"#),
        refused("audio-boxes"),
        "not as a build dependency, not renamed"
    );
    assert_eq!(
        gate(r#"[{"name":"libmx","kind":null},{"name":"audio-core","kind":null,"path":"/r"}]"#),
        Ok(()),
        "another crate"
    );
    let two = math_layer_gate(
        r#"{"packages":[{"name":"a","dependencies":[{"name":"libm"}]},{"name":"b","dependencies":[{"name":"libm","kind":"normal"}]}]}"#,
        &[],
    );
    assert_eq!(
        two.map_err(|failure| (failure.summary, failure.details.len())),
        Err((format!("{MATH_LAYER}: 2 problems, listed above"), 2)),
        "every crate"
    );
    assert_eq!(
        math_layer_gate("[", &[]).map_err(|failure| failure.summary),
        Err("invalid cargo metadata: EOF while parsing a list at line 1 column 1".to_owned()),
        "unreadable metadata"
    );
    assert_eq!(
        math_layer_gate("{}", &[]),
        failed("cargo metadata lists no packages"),
        "metadata without packages"
    );
    assert_eq!(
        math_layer_gate(r#"{"packages":[{"dependencies":[{"name":"libm"}]}]}"#, &[]),
        failed("cargo metadata lists a package without a name"),
        "a package without a name is refused, never read as \"\""
    );
    assert_eq!(
        crate::MATH_LAYER_SOURCES,
        [
            format!("{}*.rs", crate::BOX_CODE),
            format!("{}*.rs", crate::ENGINE_CODE),
            crate::VISUAL_BOX_ROOT.to_owned()
        ],
        "the pathspecs of the box and engine directories, and the visual boxes' root"
    );
    assert_eq!(
        crate::MATH_LAYER_NAMED,
        [
            "crates/audio-boxes/src/lib.rs",
            "crates/visual-boxes/src/lib.rs",
            "crates/audio-core/src/lib.rs",
            "crates/audio-core/src/math.rs"
        ],
        "the roots of both libraries' box crates, the engine core's root and the math layer"
    );
}

#[test]
fn refuses_to_check_files_it_names_but_does_not_read() {
    let named = |skipped: &str| {
        crate::named_sources_gate(&parsed(
            &crate::MATH_LAYER_NAMED
                .iter()
                .filter(|path| **path != skipped)
                .map(|path| ((*path).to_owned(), String::new()))
                .collect::<Vec<_>>(),
        ))
    };
    assert_eq!(named(""), Ok(()), "every named file read");
    for skipped in crate::MATH_LAYER_NAMED {
        assert_eq!(
            named(skipped),
            failed(format!(
                "{skipped}: the math layer gate names it but does not read it: moved or \
                 removed, its rule would hold for nothing; name the file where it is"
            )),
            "{skipped}"
        );
    }
}

#[test]
fn refuses_raw_floats_libm_and_host_in_box_code() {
    let gate = |text: &str| {
        math_layer_gate(
            r#"{"packages":[]}"#,
            &[("crates/audio-boxes/src/a.rs".to_owned(), text.to_owned())],
        )
    };
    let refused = |line: usize, word: &str| {
        Err(Failure::from(format!(
            "{MATH_LAYER}: crates/audio-boxes/src/a.rs:{line}: box code names `{word}`: it \
             computes with the engine's sample types, through the math layer"
        )))
    };
    for word in crate::BOX_FORBIDDEN_NAMES {
        assert_eq!(
            gate(&format!("fn a() {{}}\nlet x: {word} = y;")),
            refused(2, word),
            "{word}"
        );
    }
    assert_eq!(
        gate("let x = 1.5_f64;"),
        refused(1, "1.5_f64"),
        "a suffixed literal"
    );
    assert_eq!(
        gate("let x = 2f32;"),
        refused(1, "2f32"),
        "a suffix without separator"
    );
    assert_eq!(
        gate("use audio_core::host::Raw;"),
        refused(1, "host"),
        "the host module"
    );
    assert_eq!(gate("x as f64"), refused(1, "f64"), "a cast");
    // Prose and other words are not code: comments, strings, longer names.
    for allowed in [
        "// an f64 phase\nlet a = 1;",
        "/* f32\n libm */ let a = 1;",
        "/// in f64\nfn a() {}",
        r#"let s = "f64 \" host";"#,
        "let f64x = hostname + libm_like + f32_; let n = 1.0e-3;",
        "let x = Binary64::new(440.0);",
    ] {
        assert_eq!(gate(allowed), Ok(()), "{allowed}");
    }
    assert_eq!(
        gate("/* a comment */ f64"),
        refused(1, "f64"),
        "code after a block comment"
    );
    assert_eq!(
        gate("/* x */\n// y\nlet s = \"a\nb\";\nf64"),
        refused(5, "f64"),
        "lines counted through comments and strings"
    );
    // A sample's float taken out through the host's delivery, as a box could write it.
    assert_eq!(
        gate("let p = Delivered::deliver(self.phase);")
            .map_err(|failure| (failure.summary, failure.details)),
        Err((
            format!("{MATH_LAYER}: 2 problems, listed above"),
            vec![
                "crates/audio-boxes/src/a.rs:1: box code names `Delivered`: it computes \
                 with the engine's sample types, through the math layer"
                    .to_owned(),
                "crates/audio-boxes/src/a.rs:1: box code names `deliver`: it computes with \
                 the engine's sample types, through the math layer"
                    .to_owned(),
            ]
        )),
        "the delivery of samples to a host"
    );
    assert_eq!(
        math_layer_gate(
            r#"{"packages":[]}"#,
            &[
                (
                    "crates/audio-boxes/src/osc.rs".to_owned(),
                    "#[cfg(test)]\n#[path = \"osc_tests.rs\"]\nmod tests;\n".to_owned()
                ),
                (
                    "crates/audio-boxes/src/osc_tests.rs".to_owned(),
                    "let x: f64 = libm::sin(1.0);".to_owned()
                )
            ],
        ),
        Ok(()),
        "test files are not box code"
    );
}

#[test]
fn reads_char_literals_and_raw_strings_as_prose() {
    let gate = |text: &str| {
        math_layer_gate(
            r#"{"packages":[]}"#,
            &[("crates/audio-boxes/src/a.rs".to_owned(), text.to_owned())],
        )
    };
    let refused = |line: usize, word: &str| {
        Err(Failure::from(format!(
            "{MATH_LAYER}: crates/audio-boxes/src/a.rs:{line}: box code names `{word}`: it \
             computes with the engine's sample types, through the math layer"
        )))
    };
    // Literals that hold a quote: a char literal and raw strings are not strings to the end
    // of the file, and the code after them is read.
    for (text, line) in [
        ("let q = '\"'; let x: f64 = 2.0;", 1),
        ("let q = '\\''; let x: f64 = 2.0;", 1),
        ("let q = '\\\\'; let s = \"\"; f64", 1),
        ("let q = '\\u{22}'; f64", 1),
        ("fn a<'a>(x: &'a u8) {}\nf64", 2),
        ("let s = r\"\\\"; f64", 1),
        ("let s = r#\"a\"b\"#; let t = \"\";\nf64", 2),
        ("let s = br##\"a\"#b\n\"##; f64", 2),
        ("let s = cr#\"a\"#; f64", 1),
        ("let a = 1; /*/ f64 */ f64", 1),
        ("let a = 1; /**/ f64", 1),
        ("let q = '\\\"'; f64", 1),
        ("let a = ['\\x41','\"', f64];", 1),
        ("fn a<'f64>() {}", 1),
        ("let r#f64 = 1;", 1),
    ] {
        let found = gate(text);
        assert_eq!(found, refused(line, "f64"), "{text}");
    }
    for allowed in [
        "let q = '\"'; let s = \"f64\";",
        "let s = r#\"f64 \" libm\"#;",
        "let s = r\"f64\";",
        "let r#type = 1; let s = \"f64\";",
        "/* a/b f64 */ let a = 1;",
        "/* a* f64 */ let a = 1;",
    ] {
        assert_eq!(gate(allowed), Ok(()), "{allowed}");
    }
}

#[test]
fn refuses_sums_outside_the_math_layer() {
    let gate = |path: &str, text: &str| {
        math_layer_gate(r#"{"packages":[]}"#, &[(path.to_owned(), text.to_owned())])
    };
    let refused = |path: &str, line: usize, word: &str| {
        Err(Failure::from(format!(
            "{MATH_LAYER}: {path}:{line}: names `{word}`, the name of an iterator reduction, \
             which only the math layer writes: an iterator sums samples only through \
             ordered_sum, in the reduction order"
        )))
    };
    let (boxes, engine) = ("crates/audio-boxes/src/a.rs", crate::ENGINE_ROOT);
    for path in [boxes, engine] {
        for word in crate::REDUCTION_NAMES {
            assert_eq!(
                gate(path, &format!("let a = 1;\nlet t = x.iter().{word}(y);")),
                refused(path, 2, word),
                "{path}: {word}"
            );
        }
        // The gate refuses the name wherever it is written, a reduction or not: a variable
        // named `sum` is refused too, and the message says the name, not a reduction.
        assert_eq!(
            gate(path, "let mut sum = ZERO;"),
            refused(path, 1, "sum"),
            "{path}: a variable of the name"
        );
        assert_eq!(
            gate(
                path,
                "let t = ordered_sum(x); // a fold, a sum\nlet s = \"sum\";"
            ),
            Ok(()),
            "{path}: the helper, prose and strings"
        );
    }
    assert_eq!(
        gate(
            engine,
            "#[expect(clippy::arithmetic_side_effects, reason = \"x\")]"
        ),
        Err(Failure::from(format!(
            "{MATH_LAYER}: {engine}:1: engine code names `arithmetic_side_effects`: it does \
             no arithmetic on a sample type outside the math layer"
        ))),
        "arithmetic on a generic sample type in the engine"
    );
    assert_eq!(
        gate(
            boxes,
            "#[expect(clippy::arithmetic_side_effects, reason = \"x\")]"
        ),
        Ok(()),
        "a box computes on its samples"
    );
    assert_eq!(
        gate(engine, "let x: f64 = host::Raw::raw(y);"),
        Ok(()),
        "the engine core names floats and its host module"
    );
    let anything = "let t = x.iter().fold(0, f).sum(); arithmetic_side_effects; f64";
    assert_eq!(
        gate("crates/audio-core/src/math.rs", anything),
        Ok(()),
        "the math layer"
    );
    for (declaring, exempt, name) in [
        (
            "crates/audio-core/src/plan.rs",
            "crates/audio-core/src/plan_tests.rs",
            "plan",
        ),
        (
            "crates/audio-boxes/src/osc.rs",
            "crates/audio-boxes/src/osc_tests.rs",
            "osc",
        ),
    ] {
        let declaration = format!(
            "{}\n#[cfg(test)]\n#[path = \"{name}_tests.rs\"]\nmod tests;\n",
            crate::ENGINE_ARITHMETIC_FORBID
        );
        assert_eq!(
            math_layer_gate(
                r#"{"packages":[]}"#,
                &[
                    (declaring.to_owned(), declaration),
                    (exempt.to_owned(), anything.to_owned())
                ]
            ),
            Ok(()),
            "{exempt}: declared test code"
        );
    }
    assert_eq!(
        gate("crates/audio-patch/src/lib.rs", "let a = 1;"),
        Err(Failure::from(format!(
            "{MATH_LAYER}: crates/audio-patch/src/lib.rs: not a source the math layer gate \
             reads"
        ))),
        "a source of another crate"
    );
}

#[test]
fn requires_the_compiler_to_refuse_float_and_generic_arithmetic() {
    let none = r#"{"packages":[]}"#;
    let gate = |sources: &[(&str, &str)]| {
        let owned: Vec<(String, String)> = sources
            .iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect();
        math_layer_gate(none, &owned)
    };
    let (float, arithmetic) = (crate::BOX_FLOAT_FORBID, crate::ENGINE_ARITHMETIC_FORBID);
    assert_eq!(
        gate(&[
            (crate::BOX_ROOT, &format!("#![no_std]\n{float}\n")),
            ("crates/audio-boxes/src/osc.rs", "fn f() {}\n"),
            (
                "crates/audio-core/src/plan.rs",
                &format!("//! Plans.\n\n{arithmetic}\n")
            ),
            (crate::ENGINE_ROOT, "mod plan;\n"),
            (
                crate::MATH_LAYER_FILE,
                "#[expect(clippy::arithmetic_side_effects)]\n"
            ),
        ]),
        Ok(()),
        "each forbid where it belongs, the root and the math layer apart"
    );
    assert_eq!(
        gate(&[(
            crate::VISUAL_BOX_ROOT,
            &format!("#![no_std]\n{float}\nfn f() -> f32 {{ 1.0f32 + libm::sinf(0.5) }}\n")
        )]),
        Ok(()),
        "the visual box root: its forbid alone is read, the audio rules are not its own"
    );
    assert_eq!(
        gate(&[(
            crate::VISUAL_BOX_ROOT,
            "#![no_std]\n#![forbid(clippy::float_arithmetic)]\n"
        )]),
        failed(format!(
            "{MATH_LAYER}: {} does not hold `{float}`",
            crate::VISUAL_BOX_ROOT
        )),
        "the visual box root without its exact line"
    );
    assert_eq!(
        gate(&[(
            crate::BOX_ROOT,
            "#![no_std]\n#![forbid(clippy::float_arithmetic)]\n"
        )]),
        failed(format!(
            "{MATH_LAYER}: {} does not hold `{float}`",
            crate::BOX_ROOT
        )),
        "the box root without its exact line"
    );
    assert_eq!(
        gate(&[("crates/audio-core/src/render.rs", "fn f() {}\n")]),
        failed(format!(
            "{MATH_LAYER}: crates/audio-core/src/render.rs does not hold `{arithmetic}`"
        )),
        "an engine module without its line"
    );
    for word in crate::ENGINE_FORBIDDEN_NAMES {
        assert_eq!(
            gate(&[(
                crate::ENGINE_ROOT,
                &format!("#![expect(clippy::{word}, reason = \"r\")]\n")
            )]),
            failed(format!(
                "{MATH_LAYER}: {}:1: engine code names `{word}`: it does no arithmetic on a \
                 sample type outside the math layer",
                crate::ENGINE_ROOT
            )),
            "{word} in the root, which cannot forbid it"
        );
    }
}

#[test]
fn reads_every_source_of_box_and_engine_code() {
    let gate = |metadata: &str, sources: &[(&str, &str)]| {
        let owned: Vec<(String, String)> = sources
            .iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect();
        math_layer_gate(metadata, &owned)
    };
    let none = r#"{"packages":[]}"#;
    let declared = "#[cfg(test)]\n#[path = \"a_tests.rs\"]\nmod tests;\n";
    let words = |path: &str, line: usize, word: &str| {
        format!(
            "{path}:{line}: names `{word}` outside a test declaration: code comes into these \
             crates by `mod` alone, from files the gate reads"
        )
    };
    let boxes = "crates/audio-boxes/src/a.rs";
    for (text, line, word) in [
        ("fn f() {}\ninclude!(\"../../x.rs\");\n", 2, "include"),
        ("include!(\"../../x.rs\");\n", 1, "include"),
    ] {
        assert_eq!(
            gate(none, &[(boxes, text)]),
            failed(format!("{MATH_LAYER}: {}", words(boxes, line, word))),
            "{text}"
        );
    }
    assert_eq!(
        gate(none, &[(crate::MATH_LAYER_FILE, "include!(\"x.rs\");\n")]),
        failed(format!(
            "{MATH_LAYER}: {}",
            words(crate::MATH_LAYER_FILE, 1, "include")
        )),
        "the math layer brings no code in either"
    );
    assert_eq!(
        gate(
            none,
            &[
                (boxes, declared),
                ("crates/audio-boxes/src/a_tests.rs", "f64")
            ]
        ),
        Ok(()),
        "a declared test file"
    );
    assert_eq!(
        gate(none, &[("crates/audio-boxes/src/a_tests.rs", "f64")]),
        Ok(()),
        "a test file not declared: the test code and loaded-files gates' to refuse"
    );
    for mode in [CHANGES_MODE, Mode::Full { jobs: FAKE_JOBS }] {
        let actions: Vec<Action> = check_steps(mode)
            .into_iter()
            .map(|step| step.action)
            .collect();
        for keeps_the_names_true in [Action::TestCodeGate, Action::LoadedFilesGate] {
            assert!(
                actions.contains(&Action::MathLayerGate) && actions.contains(&keeps_the_names_true),
                "{mode:?}: the math layer gate skips test files by name beside {keeps_the_names_true:?}"
            );
        }
    }
}

#[test]
fn reads_what_real_cargo_metadata_says_of_libm() {
    let (metadata, _) = fixture_metadata();
    assert_eq!(
        math_layer_gate(&metadata, &[]),
        found(
            MATH_LAYER,
            &[
                "audio-cli depends on libm: only the crates of CrateRole::Libm (audio-core, \
                 audio-testkit) may depend on it"
                    .to_owned()
            ]
        ),
        "a dependency renamed; libm in the core and the measurements, and in the tests of the \
         boxes (a build script is the untested targets gate's)"
    );
}

/// `attribute` among other leading inner attributes, its tokens spaced otherwise.
fn leading(attribute: &str) -> String {
    format!(
        "//! The file.\n#![allow(dead_code, reason = \"r\")]\n{}\n/// An item.\nfn f() {{}}\n",
        attribute.replace('(', "( ").replace(')', " )")
    )
}

#[test]
fn the_math_layer_step_refuses_a_named_file_it_does_not_find() {
    // The step, not only the function: a refactor dropping its call would pass the gate
    // with the visual boxes' root gone.
    let mut fake = crate::tests::passing();
    let removed = fake.files.remove(crate::VISUAL_BOX_ROOT);
    assert!(removed.is_some(), "the fake holds the visual boxes' root");
    assert_eq!(
        crate::actions::math_layer(&mut fake),
        failed(
            "crates/visual-boxes/src/lib.rs: the math layer gate names it but does not read it: \
             moved or removed, its rule would hold for nothing; name the file where it is"
        ),
        "the visual boxes' root missing"
    );
    assert_eq!(
        crate::actions::math_layer(&mut crate::tests::passing()),
        Ok(()),
        "every named file there"
    );
}

/// What [`crate::box_dependencies_gate`] says of `problems`.
fn box_refused(problems: &[&str]) -> Result<(), Failure> {
    crate::steps::verdict(
        "each box crate depends on its library's core alone",
        problems.iter().map(|&problem| problem.to_owned()).collect(),
    )
}

#[test]
fn holds_each_box_crate_to_its_core_alone() {
    let gate = |audio: &str, visual: &str| {
        crate::box_dependencies_gate(&format!(
            r#"{{"packages":[{{"name":"audio-boxes","dependencies":[{audio}]}},{{"name":"visual-boxes","dependencies":[{visual}]}}]}}"#
        ))
    };
    let core = r#"{"name":"audio-core","kind":null}"#;
    let visual = r#"{"name":"visual-core","kind":null},{"name":"visual-testkit","kind":"dev"}"#;
    assert_eq!(gate(core, visual), Ok(()), "each its core, tests apart");
    assert_eq!(
        gate(
            r#"{"name":"audio-core","kind":null},{"name":"audio-testkit","kind":"dev"},{"name":"libm","kind":"dev"}"#,
            visual
        ),
        Ok(()),
        "the tests' dependencies, a reference's libm among them"
    );
    assert_eq!(gate("", visual), Ok(()), "no dependency at all");
    let refusal = |krate: &str, kind: &str, name: &str, its: &str| {
        format!(
            "{krate}: a {kind} dependency on {name}: a box crate depends on {its} alone, \
             through which all its arithmetic goes (BOX_CRATES)"
        )
    };
    for (audio, kind, name, what) in [
        (
            r#"{"name":"audio-testkit","kind":null}"#,
            "normal",
            "audio-testkit",
            "the test kit",
        ),
        (
            r#"{"name":"num-traits"}"#,
            "normal",
            "num-traits",
            "math through another crate",
        ),
        (
            r#"{"name":"cc","kind":"build"}"#,
            "build",
            "cc",
            "a build dependency",
        ),
        (
            r#"{"name":"visual-core","kind":null}"#,
            "normal",
            "visual-core",
            "the other library's core",
        ),
    ] {
        assert_eq!(
            gate(&format!("{core},{audio}"), visual),
            box_refused(&[&refusal("audio-boxes", kind, name, "audio-core")]),
            "{what}"
        );
    }
    assert_eq!(
        gate(core, r#"{"name":"audio-core","kind":null}"#),
        box_refused(&[&refusal(
            "visual-boxes",
            "normal",
            "audio-core",
            "visual-core"
        )]),
        "the visual boxes alike"
    );
    assert_eq!(
        crate::box_dependencies_gate(r#"{"packages":[{"name":"audio-boxes","dependencies":[]}]}"#),
        box_refused(&[
            "visual-boxes: not in the cargo metadata, so its dependencies cannot be checked"
        ]),
        "a box crate the metadata does not list"
    );
    assert_eq!(
        crate::box_dependencies_gate("[").map_err(|failure| failure.summary),
        Err("invalid cargo metadata: EOF while parsing a list at line 1 column 1".to_owned()),
        "unreadable metadata"
    );
    assert_eq!(
        crate::BOX_CRATES,
        [
            ("audio-boxes", "audio-core"),
            ("visual-boxes", "visual-core")
        ],
        "both libraries' box crates, each with its core"
    );
}

#[test]
fn reads_what_real_cargo_metadata_says_of_the_box_crates() {
    let (metadata, _) = fixture_metadata();
    let listed = |name: &str| metadata.contains(&format!("\"name\":\"{name}\""));
    assert!(
        listed("audio-boxes") && listed("visual-boxes"),
        "the fixture lists both"
    );
    // The fixture's audio-boxes depends on audio-cli, which the library gate's tests refuse
    // too; its visual-boxes on visual-core alone.
    assert_eq!(
        crate::box_dependencies_gate(&metadata),
        box_refused(&[
            "audio-boxes: a normal dependency on audio-cli: a box crate depends on audio-core \
             alone, through which all its arithmetic goes (BOX_CRATES)"
        ]),
        "the fixture's crates as cargo lists them"
    );
}

/// What [`crate::indirect_math_gate`] says of `problems`.
fn indirect_refused(problems: &[&str]) -> Result<(), Failure> {
    crate::steps::verdict(
        "no crate reaches libm but through the crates of CrateRole::Libm",
        problems.iter().map(|&problem| problem.to_owned()).collect(),
    )
}

/// Resolved metadata of `packages` (`id:name` pairs), `members` among them, and `edges`
/// (`from>to:kind`, `kind` `n` for normal, `b` for build, `d` for a test's).
fn resolved(packages: &[&str], members: &[&str], edges: &[&str]) -> String {
    let packages: Vec<String> = packages
        .iter()
        .map(|pair| {
            let (id, name) = pair.split_once(':').expect("id:name");
            format!(r#"{{"id":"{id}","name":"{name}"}}"#)
        })
        .collect();
    let members: Vec<String> = members.iter().map(|id| format!("\"{id}\"")).collect();
    let mut nodes: Vec<String> = Vec::new();
    for pair in packages
        .iter()
        .map(|text| text.split('"').nth(3).expect("an id").to_owned())
    {
        let deps: Vec<String> = edges
            .iter()
            .filter_map(|edge| {
                let (from, rest) = edge.split_once('>')?;
                let (to, kind) = rest.split_once(':')?;
                (from == pair).then(|| {
                    let kind = match kind {
                        "b" => "\"build\"",
                        "d" => "\"dev\"",
                        _ => "null",
                    };
                    format!(r#"{{"pkg":"{to}","dep_kinds":[{{"kind":{kind}}}]}}"#)
                })
            })
            .collect();
        nodes.push(format!(r#"{{"id":"{pair}","deps":[{}]}}"#, deps.join(",")));
    }
    format!(
        r#"{{"packages":[{}],"workspace_members":[{}],"resolve":{{"nodes":[{}]}}}}"#,
        packages.join(","),
        members.join(","),
        nodes.join(",")
    )
}

/// The refusal of `start` reaching libm through `path`.
fn through(start: &str, path: &str) -> String {
    format!(
        "{start} reaches libm through {path}: only the crates of CrateRole::Libm (audio-core, \
         audio-testkit) may reach it"
    )
}

#[test]
fn names_one_shortest_path_to_libm() {
    // Two paths through one crate, a diamond: the crate is walked once, the first path named.
    let diamond = resolved(
        &["m:libm", "n:num-traits", "p:p", "q:q", "b:audio-boxes"],
        &["b"],
        &["b>p:n", "b>q:n", "p>n:n", "q>n:n", "n>m:n"],
    );
    assert_eq!(
        crate::indirect_math_gate(&diamond),
        indirect_refused(&[&through(
            "audio-boxes",
            "audio-boxes -> p -> num-traits -> libm"
        )]),
        "a diamond"
    );
    // The shortest path, where two reach it.
    let long = resolved(
        &["m:libm", "n:num-traits", "p:p", "q:q", "b:audio-boxes"],
        &["b"],
        &["b>p:n", "p>q:n", "q>m:n", "b>n:n", "n>m:n"],
    );
    assert_eq!(
        crate::indirect_math_gate(&long),
        indirect_refused(&[&through("audio-boxes", "audio-boxes -> num-traits -> libm")]),
        "the shortest path"
    );
}

#[test]
fn refuses_libm_reached_through_another_crate() {
    let packages = [
        "m:libm",
        "n:num-traits",
        "c:audio-core",
        "b:audio-boxes",
        "x:xtask",
    ];
    let members = ["c", "b", "x"];
    let gate = |edges: &[&str]| crate::indirect_math_gate(&resolved(&packages, &members, edges));
    assert_eq!(
        gate(&["c>m:n", "b>c:n"]),
        Ok(()),
        "through the math layer's crate"
    );
    assert_eq!(
        gate(&["b>m:n"]),
        Ok(()),
        "a direct dependency, the math layer gate's"
    );
    assert_eq!(gate(&["b>n:d", "n>m:n"]), Ok(()), "a test's dependency");
    assert_eq!(
        gate(&["c>n:n", "n>m:n"]),
        Ok(()),
        "the math layer's crate itself"
    );
    assert_eq!(
        gate(&["b>n:n", "n>m:n"]),
        indirect_refused(&[&through("audio-boxes", "audio-boxes -> num-traits -> libm")]),
        "through num-traits"
    );
    assert_eq!(
        gate(&["b>n:b", "n>m:b"]),
        indirect_refused(&[&through("audio-boxes", "audio-boxes -> num-traits -> libm")]),
        "as build dependencies"
    );
    assert_eq!(
        gate(&["x>c:n", "c>m:n", "x>n:n", "n>m:n", "b>n:n"]),
        indirect_refused(&[
            &through("audio-boxes", "audio-boxes -> num-traits -> libm"),
            &through("xtask", "xtask -> num-traits -> libm"),
        ]),
        "every crate, the math layer's crate not entered"
    );
    // A crate of the visual library: the remedy names the rule, never a dependency on the
    // audio library, which the visual library may not have (finding C19 of the deep review of
    // catch-up run 10).
    let visual = resolved(
        &["m:libm", "n:num-traits", "v:visual-core"],
        &["v"],
        &["v>n:n", "n>m:n"],
    );
    assert_eq!(
        crate::indirect_math_gate(&visual),
        indirect_refused(&[
            "visual-core reaches libm through visual-core -> num-traits -> libm: only the crates \
             of CrateRole::Libm (audio-core, audio-testkit) may reach it"
        ]),
        "a crate of the visual library"
    );
    // A crate named as the math layer's but of another project is entered.
    let impostor = resolved(
        &["m:libm", "i:audio-core", "b:audio-boxes"],
        &["b"],
        &["b>i:n", "i>m:n"],
    );
    assert_eq!(
        crate::indirect_math_gate(&impostor),
        indirect_refused(&[&through("audio-boxes", "audio-boxes -> audio-core -> libm")]),
        "a crate of another project named as the math layer's"
    );
    // One message per missing key, each naming its cause (finding C19 of the deep review of
    // catch-up run 10), the first the one `cargo_packages` gives.
    assert_eq!(
        crate::indirect_math_gate(r#"{"workspace_members":[],"resolve":{"nodes":[]}}"#),
        failed("cargo metadata lists no packages"),
        "no packages"
    );
    assert_eq!(
        crate::indirect_math_gate(r#"{"packages":[],"resolve":{"nodes":[]}}"#),
        failed("cargo metadata lists no workspace members"),
        "no members"
    );
    assert_eq!(
        crate::indirect_math_gate(r#"{"packages":[],"workspace_members":[]}"#),
        failed("cargo metadata resolves no dependency graph"),
        "no graph"
    );
    assert_eq!(
        crate::indirect_math_gate("[").map_err(|failure| failure.summary),
        Err("invalid cargo metadata: EOF while parsing a list at line 1 column 1".to_owned()),
        "unreadable metadata"
    );
}
