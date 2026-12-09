//! Tests of the dependency register, the pins of bit-defining dependencies and the audio library's
//! isolation.

use crate::tests::{CHANGES_MODE, METADATA, failed, fixture_metadata, found, passing, step_found};
use crate::{check_steps, run_steps};

/// The hint updating `name` from `from` to `to` in the root's workspace.
fn root_hint(name: &str, from: &str, to: &str) -> String {
    format!(
        "(see: cargo update --manifest-path \"$(git rev-parse --show-toplevel)/Cargo.toml\" -p \
         {name}@{from} --precise {to})"
    )
}

/// The hint updating `name` from `from` to `to` in the GPU workspace.
fn gpu_hint(name: &str, from: &str, to: &str) -> String {
    format!(
        "(see: cargo update --manifest-path \"$(git rev-parse --show-toplevel)/crates/visual-gpu/Cargo.toml\" -p {name}@{from} \
         --precise {to})"
    )
}

/// What the gate says when no release line is common to both workspaces: the requirement
/// that resolves `older` in the `workspace` (root or GPU) raised to `newer`'s line.
fn no_line_in_common(older: &str, workspace: &str, newer: &str) -> String {
    format!(
        "no release line is common to both: bring the {workspace} workspace's {older} to \
         {newer}'s release line (raise its requirement on the crate, or update the crate \
         requiring it), or move both workspaces to one line at once"
    )
}

#[test]
fn refuses_a_dependency_renamed() {
    let metadata = r#"{"packages":[{"name":"x","dependencies":[{"name":"audio-hash","kind":null,"path":"/r/crates/audio-hash","rename":"core"},{"name":"serde_json","kind":"dev","rename":"json"}]}]}"#;
    assert_eq!(
        crate::dependency_gate(metadata, &[], "x: serde_json (dev) -- reads JSON\n"),
        found(
            "direct dependencies must be reviewed in dependencies.txt and keep their names",
            &[
                "x depends on audio-hash renamed `core`: a dependency keeps its package's \
                 name, so that no name (`core`, `std` …) can stand for another crate"
                    .to_owned(),
                "x depends on serde_json renamed `json`: a dependency keeps its package's \
                 name, so that no name (`core`, `std` …) can stand for another crate"
                    .to_owned(),
            ]
        ),
        "a crate of the workspace and a third-party one, each renamed"
    );
}

#[test]
fn requires_every_direct_dependency_to_be_reviewed() {
    let reviewed = "x: serde_json (normal) -- reads JSON\n./: left-pad (devDependencies) -- old\n";
    let packages = vec![
        (
            "package.json".to_owned(),
            r#"{"devDependencies":{"left-pad":"1"}}"#.to_owned(),
        ),
        (
            "apps/a/package.json".to_owned(),
            r#"{"dependencies":{"@poyetik/audio-wasm":"workspace:*","react":"^19"},"peerDependencies":{"typescript":"~6"}}"#.to_owned(),
        ),
    ];
    let metadata = r#"{"packages":[{"name":"x","dependencies":[{"name":"audio-core","kind":null,"path":"/r","rename":null},{"name":"serde_json","kind":null},{"name":"rand","kind":"dev"}]},{"name":"y"}]}"#;
    assert_eq!(
        crate::dependency_gate(metadata, &packages, reviewed),
        found(
            "direct dependencies must be reviewed in dependencies.txt and keep their names",
            &[
                "not reviewed: .: left-pad (devDependencies)".to_owned(),
                "not reviewed: apps/a: react (dependencies)".to_owned(),
                "not reviewed: apps/a: typescript (peerDependencies)".to_owned(),
                "not reviewed: x: rand (dev)".to_owned(),
                "stale review: ./: left-pad (devDependencies)".to_owned(),
            ]
        ),
        "a new crate, an extra npm key in each field, a review of nothing; parts of the \
         workspace apart"
    );
    assert_eq!(
        crate::dependency_gate("[", &[], "").map_err(|failure| failure.summary),
        Err("invalid cargo metadata: EOF while parsing a list at line 1 column 1".to_owned()),
        "unreadable metadata"
    );
    assert_eq!(
        crate::dependency_gate("{}", &[], ""),
        failed("cargo metadata lists no packages"),
        "metadata without packages"
    );
    assert_eq!(
        crate::dependency_gate(r#"{"packages":[{"dependencies":[]}]}"#, &[], ""),
        failed("cargo metadata lists a package without a name"),
        "a package without a name is refused, never read as \"\""
    );
    assert_eq!(
        crate::dependency_gate(
            METADATA,
            &[("p/package.json".to_owned(), "{".to_owned())],
            ""
        )
        .map_err(|failure| failure.summary),
        Err(
            "p/package.json: invalid package.json: EOF while parsing an object at line 1 column 1"
                .to_owned()
        ),
        "an unreadable manifest"
    );
}

#[test]
fn names_a_workspace_package_by_its_scope_and_links_it_by_the_workspace() {
    let metadata = r#"{"packages":[{"name":"x","dependencies":[]}]}"#;
    for (dependency, version, what) in [
        (
            "@poyetik/audio-wasm",
            "^0.6.0",
            "a package of the scope from the registry",
        ),
        (
            "audio-wasm",
            "workspace:*",
            "a workspace link to a name out of the scope",
        ),
    ] {
        let packages = vec![(
            "apps/a/package.json".to_owned(),
            format!(r#"{{"dependencies":{{"{dependency}":"{version}"}}}}"#),
        )];
        assert_eq!(
            crate::dependency_gate(metadata, &packages, ""),
            found(
                "direct dependencies must be reviewed in dependencies.txt and keep their names",
                &[format!(
                    "apps/a: {dependency} (dependencies) is named under @poyetik/ or linked \
                     with workspace:, not both: a package of the workspace is both"
                )]
            ),
            "{what}: one rule decides what a workspace package is, for every gate"
        );
    }
}

#[test]
fn reviews_the_dependencies_real_cargo_metadata_lists() {
    let (metadata, _) = fixture_metadata();
    let reviewed = "audio-core: libm (normal) -- r\naudio-testkit: libm (normal) -- r\n\
                    audio-testkit: sha2 (normal) -- r\naudio-boxes: libm (dev) -- r\n\
                    audio-cli: libm (normal) -- r\naudio-cli: serde (build) -- r\n\
                    audio-hash: serde_json (normal) -- r\naudio-hash: sha2 (normal) -- r\n\
                    visual-hash: serde_json (normal) -- r\nvisual-cli: serde_json (normal) -- r\n\
                    audio-cli: serde_json (normal) -- r\naudio-patch: serde_json (normal) -- r\n";
    assert_eq!(
        crate::dependency_gate(&metadata, &[], reviewed),
        failed(
            "direct dependencies must be reviewed in dependencies.txt and keep their names: audio-cli depends on \
             libm renamed `fast-math`: a dependency keeps its package's name, so that no name \
             (`core`, `std` …) can stand for another crate"
        ),
        "every kind reviewed, the crates of the workspace apart, a renamed one by its name, \
         and refused"
    );
}

/// What the pin gate says of a dependency `key` of the library `what` not reviewed as
/// bit-defining.
fn unmarked(key: &str, what: &str) -> String {
    format!(
        "{key}: its code runs in the {what}'s: review it in dependencies.txt with a \
         reason starting `bit-defining: `"
    )
}

#[test]
fn pins_the_bit_defining_dependencies_real_cargo_metadata_lists() {
    let (metadata, _) = fixture_metadata();
    let reviewed = "# audio-cli: libm (normal) -- bit-defining: in a comment\n\
                    audio-core: libm (normal) -- bit-defining: the math layer\n\
                    audio-testkit: libm (normal) -- the measurements\n\
                    audio-testkit: sha2 (normal) -- bit-defining: the fingerprints\n\
                    audio-hash: serde_json (normal) -- reads JSON\n\
                    audio-hash: sha2 (normal) -- bit-defining: the render hash\n\
                    visual-hash: serde_json (normal) -- reads JSON\n\
                    visual-cli: serde_json (normal) -- reads JSON\n";
    assert_eq!(
        crate::pin_gate(&metadata, reviewed),
        step_found(&[
            unmarked("audio-testkit: libm (normal)", "conformance case reader"),
            unpinned("audio-testkit: sha2 (normal)", "^0.11"),
            unmarked("audio-cli: libm (normal)", "conformance case reader"),
            unpinned("audio-cli: libm (normal)", "^0.2"),
            unmarked("audio-cli: serde_json (normal)", "conformance case reader"),
            unpinned("audio-cli: serde_json (normal)", "^1"),
            unmarked("audio-cli: serde (build)", "conformance case reader"),
            unpinned("audio-cli: serde (build)", "^1"),
            unmarked("audio-patch: serde_json (normal)", "audio library"),
            unmarked("audio-hash: serde_json (normal)", "audio library"),
            unpinned("audio-hash: serde_json (normal)", "^1"),
            unmarked("visual-hash: serde_json (normal)", "visual library"),
            unpinned("visual-hash: serde_json (normal)", "^1"),
            unmarked("visual-cli: serde_json (normal)", "conformance case reader"),
            unpinned("visual-cli: serde_json (normal)", "^1"),
        ]),
        "a reviewed one unpinned, one of each library and of a case reader neither reviewed \
         so nor pinned, and of the test crate the audio case reader reaches (audio-testkit's \
         libm, pinned); the libraries' tests, another crate's and a comment apart"
    );
}

#[test]
fn pins_every_crate_a_case_reader_reaches_through_normal_or_build_dependencies() {
    // audio-cli reaches b through a build dependency and c through b, a cycle back to
    // audio-cli; d only through a development dependency, e through nothing (nor h, which e
    // reaches), f through a crate the metadata does not list.
    let metadata = r#"{"packages":[
        {"name":"audio-cli","dependencies":[
            {"name":"b","kind":"build","path":"/b"},{"name":"d","kind":"dev","path":"/d"},
            {"name":"g","path":"/g"}]},
        {"name":"b","dependencies":[{"name":"c","path":"/c"},{"name":"x","req":"1"}]},
        {"name":"c","dependencies":[{"name":"audio-cli","path":"/a"},{"name":"x","req":"1"}]},
        {"name":"d","dependencies":[{"name":"x","req":"1"}]},
        {"name":"e","dependencies":[{"name":"x","req":"1"},{"name":"h","path":"/h"}]},
        {"name":"f","dependencies":[{"name":"x","req":"1"}]}]}"#;
    let reader = "conformance case reader";
    assert_eq!(
        crate::pin_gate(metadata, ""),
        step_found(&[
            unmarked("b: x (normal)", reader),
            unpinned("b: x (normal)", "1"),
            unmarked("c: x (normal)", reader),
            unpinned("c: x (normal)", "1"),
        ]),
        "b and c read cases; d, e and f do not"
    );
    let packages = crate::math_layer::cargo_packages(metadata).expect("the packages");
    assert_eq!(
        super::case_read(&packages),
        ["audio-cli", "b", "c", "g", "visual-cli"]
            .map(str::to_owned)
            .into(),
        "each case reader, listed or not, and every crate it reaches, listed or not"
    );
}

#[test]
fn reads_one_exact_version_only() {
    let gate = |req: &str| {
        crate::pin_gate(
            &format!(
                r#"{{"packages":[{{"name":"audio-core","dependencies":[{{"name":"libm","kind":"build","req":"{req}"}}]}}]}}"#
            ),
            "audio-core: libm (build) -- bit-defining: the math layer\n",
        )
    };
    assert_eq!(gate("=0.2.16"), Ok(()), "one version, a build dependency");
    assert_eq!(gate("=10.20.300"), Ok(()), "numbers of several digits");
    for req in [
        "0.2.16",
        "^0.2.16",
        ">=0.2.16",
        "=0.2",
        "=0.2.16.1",
        "=0.2.x",
        "=0..16",
        "=.2.16",
        "=0.2.",
        "=0.2.16-rc1",
        "= 0.2.16",
        "",
    ] {
        assert_eq!(
            gate(req),
            step_found(&[unpinned("audio-core: libm (build)", req)]),
            "{req}"
        );
    }
    let missing = crate::pin_gate(
        r#"{"packages":[{"name":"audio-core","dependencies":[{"name":"libm"}]}]}"#,
        "audio-core: libm (normal) -- reads\n",
    );
    assert_eq!(
        missing,
        step_found(&[
            unmarked("audio-core: libm (normal)", "audio library"),
            unpinned("audio-core: libm (normal)", "")
        ]),
        "no kind, no requirement"
    );
    assert_eq!(
        crate::pin_gate(
            r#"{"packages":[{"name":"xtask","dependencies":[{"name":"x","req":"1"}]}]}"#,
            "xtask: x (normal) --bit-defining: no space\nxtask: x (normal)  -- reads\n"
        ),
        Ok(()),
        "a crate outside the library, a reason not starting with the mark"
    );
    assert_eq!(
        crate::pin_gate("not json", "").map_err(|failure| failure.summary),
        Err("invalid cargo metadata: expected ident at line 1 column 2".to_owned()),
        "the metadata's error"
    );
}

/// What the library gate says of `library` depending on `name` (`kind`, at `path`).
fn outside_library(library: &str, name: &str, kind: &str, path: &str) -> String {
    format!(
        "{library} depends on {name} ({kind}, {path}): the audio library depends only on its \
         own crates (audio-core, audio-boxes, audio-patch, audio-hash, audio-host, \
         audio-wasm), its tests also on alloc-counter, fpenv, audio-battery, audio-testkit; move what \
         it needs into the library, or the dependency out of it"
    )
}

/// What the library gate says of `library`, a crate of the visual library, depending on
/// `name` (`kind`, at `path`).
fn outside_visual_library(library: &str, name: &str, kind: &str, path: &str) -> String {
    format!(
        "{library} depends on {name} ({kind}, {path}): the visual library depends only on its \
         own crates (visual-core, visual-boxes, visual-hash, visual-host, visual-gpu, visual-wasm), its tests also on \
         visual-testkit, alloc-counter, fpenv; move what it needs into the library, or the \
         dependency out of it"
    )
}

/// What the library gate says of `test`, a test crate of the `library` named, its own
/// crates `own` and its test crates `tests`, depending on `name` (`kind`, at `path`).
fn outside_tests(
    test: &str,
    library: &str,
    own: &str,
    tests: &str,
    dependency: (&str, &str, &str),
) -> String {
    let (name, kind, path) = dependency;
    format!(
        "{test}, a crate of the {library}'s tests, depends on {name} ({kind}, {path}): it \
         depends, within the project, only on the {library}'s crates ({own}) and its other \
         test crates ({tests}); move what it needs into them, or the dependency out of it"
    )
}

/// What the library gate says of `tool`, a tool of the visual library, depending on
/// `name` (`kind`, at `path`).
fn outside_visual_tool(tool: &str, name: &str, kind: &str, path: &str) -> String {
    format!(
        "{tool}, a tool of the visual library, depends on {name} ({kind}, {path}): it \
         depends, within the project, only on the visual library's crates (visual-core, \
         visual-boxes, visual-hash, visual-host, visual-gpu, visual-wasm), its tests also on visual-testkit, \
         alloc-counter, fpenv; move what it needs into the library, or the dependency out of it"
    )
}

#[test]
fn keeps_the_library_apart_in_real_cargo_metadata() {
    let (metadata, root) = fixture_metadata();
    let cli = format!("{root}/crates/audio-cli");
    let core = format!("{root}/crates/audio-core");
    let hash = format!("{root}/crates/audio-hash");
    let patch = format!("{root}/crates/audio-patch");
    assert_eq!(
        crate::library_gate(&metadata),
        step_found(&[
            outside_library("audio-boxes", "audio-cli", "normal", &cli),
            outside_library("audio-wasm", "audio-cli", "dev", &cli),
            outside_tests(
                "audio-testkit",
                "audio library",
                "audio-core, audio-boxes, audio-patch, audio-hash, audio-host, audio-wasm",
                "alloc-counter, fpenv, audio-battery, audio-testkit",
                (
                    "visual-core",
                    "normal",
                    &format!("{root}/crates/visual-core")
                ),
            ),
            outside_visual_library("visual-core", "audio-core", "normal", &core),
            outside_visual_library("visual-wasm", "audio-hash", "normal", &hash),
            outside_visual_tool("visual-cli", "audio-patch", "normal", &patch),
            outside_tests(
                "visual-testkit",
                "visual library",
                "visual-core, visual-boxes, visual-hash, visual-host, visual-gpu, visual-wasm",
                "visual-testkit, alloc-counter, fpenv",
                ("audio-core", "normal", &core),
            ),
        ]),
        "the native shell in the code and in the tests; the visual library, its module, its \
         tool and each library's test kit reaching into the other library; each library's test \
         crates in its tests and in each other, its own crates and third-party crates allowed"
    );
}

#[test]
fn refuses_a_library_that_reaches_outside_itself() {
    let packages = |core: &str| {
        let others = r#"{"name":"audio-boxes"},{"name":"audio-patch"},{"name":"audio-hash"},{"name":"audio-host"},{"name":"fpenv"},{"name":"visual-core"},{"name":"visual-boxes"},{"name":"visual-hash"},{"name":"visual-host"},{"name":"visual-gpu"},{"name":"visual-wasm"},{"name":"visual-cli"},{"name":"alloc-counter"},{"name":"audio-battery"},{"name":"audio-testkit"},{"name":"visual-testkit"},"#;
        format!(
            r#"{{"workspace_root":"/r","packages":[{others}{{"name":"audio-wasm"}},{{"name":"audio-core","dependencies":[{core}]}}]}}"#
        )
    };
    let dependency = |name: &str, kind: &str, path: &str| {
        format!(r#"{{"name":"{name}","kind":{kind},"path":"{path}"}}"#)
    };
    let gate = |core: &str| crate::library_gate(&packages(core));
    for allowed in [
        dependency("audio-hash", "null", "/r/crates/audio-hash"),
        dependency("audio-wasm", "\"build\"", "/r/bindings/audio-wasm"),
        dependency("audio-testkit", "\"dev\"", "/r/crates/audio-testkit"),
        dependency("alloc-counter", "\"dev\"", "/r/crates/alloc-counter"),
        r#"{"name":"serde","kind":null}"#.to_owned(),
    ] {
        assert_eq!(gate(&allowed), Ok(()), "{allowed}");
    }
    for (name, kind, path, said) in [
        ("audio-testkit", "null", "/r/crates/audio-testkit", "normal"),
        (
            "audio-testkit",
            "\"build\"",
            "/r/crates/audio-testkit",
            "build",
        ),
        ("xtask", "null", "/r/crates/xtask", "normal"),
        ("audio-hash", "null", "/r/apps/audio-hash", "normal"),
        ("audio-hash", "null", "/r/crates/audio-hashx", "normal"),
        (
            "audio-hash",
            "null",
            "/r/vendor/crates/audio-hash",
            "normal",
        ),
        (
            "audio-testkit",
            "\"dev\"",
            "/r/tooling/audio-testkit",
            "dev",
        ),
        ("player", "null", "/r/apps/player", "normal"),
    ] {
        assert_eq!(
            gate(&dependency(name, kind, path)),
            step_found(&[outside_library("audio-core", name, said, path)]),
            "{name} {kind} {path}"
        );
    }
    assert_eq!(
        gate(r#"{"kind":null,"path":"/r/crates/audio-hash"}"#).map_err(|failure| failure.summary),
        Err("cargo metadata lists a dependency without a name".to_owned()),
        "a dependency without a name"
    );
    assert_eq!(
        crate::library_gate(r#"{"workspace_root":"/r","packages":[{"name":"audio-core"}]}"#),
        step_found(
            &[
                "audio-boxes",
                "audio-patch",
                "audio-hash",
                "audio-host",
                "audio-wasm",
                "alloc-counter",
                "fpenv",
                "audio-battery",
                "audio-testkit",
                "visual-core",
                "visual-boxes",
                "visual-hash",
                "visual-host",
                "visual-gpu",
                "visual-wasm",
                "visual-cli",
                "visual-testkit",
                "alloc-counter",
                "fpenv"
            ]
            .map(|name| {
                format!("{name}: not in the cargo metadata, so its dependencies cannot be checked")
            })
        ),
        "a crate of the library missing"
    );
    assert_eq!(
        crate::library_gate("{}").map_err(|failure| failure.summary),
        Err("cargo metadata lists no packages".to_owned()),
        "the metadata's error"
    );
}

#[test]
fn fails_when_the_crates_cannot_be_listed() {
    let mut fake = passing();
    let _removed = fake.files.remove(&format!(
        "capture {}",
        crate::metadata_command(crate::CargoWorkspace::Root).line()
    ));
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut fake, &mut Vec::new()),
        failed(
            "Tests turned off only where no test can hide, doc tests kept, each compile_fail naming its error code: cannot list the crates: `cargo metadata --format-version 1 --no-deps --locked` exited with code 1: failed"
        ),
        "says what it could not do"
    );
}

#[test]
fn takes_a_crate_of_the_workspace_by_its_name_and_its_directory() {
    assert_eq!(
        crate::shared_tests_gate(
            r#"{"workspace_root":"/r","packages":[{"name":"audio-boxes","dependencies":[{"name":"audio-hash","kind":"dev","path":"/elsewhere/audio-hash"},{"name":"audio-patch","kind":"dev","path":"/r/vendor/crates/audio-patch"},{"name":"other","kind":"dev","path":"/r/crates/audio-patch"},{"name":"audio-testkit","kind":"dev","path":"/r/crates/audio-testkit"}]},{"name":"audio-testkit","dependencies":[{"name":"alloc-counter","kind":null,"path":"/r/crates/alloc-counter"}]}]}"#
        ),
        Ok(()),
        "a dependency is a crate of the workspace by its name and its directory both"
    );
    assert_eq!(
        crate::shared_tests_gate(
            r#"{"workspace_root":"/r","packages":[{"name":"x","dependencies":[{"kind":"dev"}]}]}"#
        )
        .map_err(|failure| failure.summary),
        Err("cargo metadata lists a dependency without a name".to_owned()),
        "a dependency without a name"
    );
}

#[test]
fn takes_for_shared_test_code_every_crate_only_tests_use() {
    let (real, _) = fixture_metadata();
    assert_eq!(
        crate::shared_tests_gate(&real),
        Ok(()),
        "the crates real cargo metadata reaches only through tests"
    );
    assert_eq!(crate::shared_tests_gate(METADATA), Ok(()), "the fake's");
    let package = |name: &str, dependencies: &[(&str, &str)]| {
        let listed: Vec<String> = dependencies
            .iter()
            .map(|(dependency, kind)| {
                format!(
                    r#"{{"name":"{dependency}","kind":{kind},"path":"/r/crates/{dependency}"}}"#
                )
            })
            .collect();
        format!(
            r#"{{"name":"{name}","dependencies":[{}]}}"#,
            listed.join(",")
        )
    };
    let metadata = |packages: &[String]| {
        format!(
            r#"{{"workspace_root":"/r","packages":[{}]}}"#,
            packages.join(",")
        )
    };
    assert_eq!(
        crate::shared_tests_gate(&metadata(&[
            package("audio-boxes", &[("audio-testkit", "\"dev\"")]),
            package("audio-core", &[("alloc-counter", "null")]),
            package("audio-testkit", &[("alloc-counter", "null")]),
            package("audio-cli", &[("audio-testkit", "null")]),
        ])),
        Ok(()),
        "shared test code that code depends on too widens more, never less"
    );
    assert_eq!(
        crate::shared_tests_gate(&metadata(&[
            package(
                "audio-boxes",
                &[("audio-testkit", "\"dev\""), ("audio-hash", "\"dev\"")]
            ),
            package("audio-testkit", &[("alloc-counter", "null")]),
        ])),
        failed(
            "audio-hash: only tests reach it, so a change to it can weaken the \
             tests of every crate using it: give it CrateRole::SharedTests"
        ),
        "a crate only tests reach, not taken for shared test code"
    );
    assert_eq!(
        crate::shared_tests_gate(&metadata(&[
            package("audio-boxes", &[("audio-testkit", "\"dev\"")]),
            package("audio-testkit", &[("alloc-counter", "\"build\"")]),
            package("other", &[("audio-testkit", "\"dev\"")]),
        ])),
        Ok(()),
        "through a crate of shared test code, any kind"
    );
    assert_eq!(
        crate::shared_tests_gate(&metadata(&[
            package("audio-boxes", &[("audio-hash", "\"dev\"")]),
            package("audio-hash", &[("audio-patch", "null")]),
            package("audio-wasm", &[("audio-patch", "\"dev\"")]),
        ])),
        step_found(&[
            "audio-hash: only tests reach it, so a change to it can weaken the tests of \
                 every crate using it: give it CrateRole::SharedTests"
                .to_owned(),
            "audio-patch: only tests reach it, so a change to it can weaken the tests of \
                 every crate using it: give it CrateRole::SharedTests"
                .to_owned(),
        ]),
        "reached through a crate only tests use, at any depth"
    );
    assert_eq!(
        crate::shared_tests_gate(&metadata(&[
            package("audio-boxes", &[("audio-hash", "\"dev\"")]),
            package("audio-core", &[("audio-patch", "null")]),
        ])),
        failed(
            "audio-hash: only tests reach it, so a change to it can weaken the \
             tests of every crate using it: give it CrateRole::SharedTests"
        ),
        "code depending on one crate takes no other out of the set"
    );
}

/// What the pin gate says of a dependency `key` required as `req`.
fn unpinned(key: &str, req: &str) -> String {
    format!(
        "{key} is required as `{req}`: pin it to one version, `=X.Y.Z`, in its Cargo.toml, so \
         that an update, which can move bits, is decided alone (spec/engine-design.md, \
         decision 29)"
    )
}

#[test]
fn merges_the_metadata_of_every_workspace_into_the_roots() {
    let root = r#"{"workspace_root":"/r","packages":[{"name":"a"}]}"#;
    let gpu = r#"{"workspace_root":"/r/g","packages":[{"name":"g"},{"name":"h"}]}"#.to_owned();
    let merged: serde_json::Value = serde_json::from_str(
        &crate::merged_metadata(root, &[gpu.clone(), gpu.clone()]).expect("merged"),
    )
    .expect("JSON");
    assert_eq!(
        merged,
        serde_json::json!({
            "workspace_root": "/r",
            "packages": [{"name": "a"}, {"name": "g"}, {"name": "h"}, {"name": "g"}, {"name": "h"}]
        }),
        "the root's, its packages then each other workspace's, in order"
    );
    let empty = r#"{"packages":[]}"#.to_owned();
    for (root_text, others, said) in [
        (
            root,
            vec![empty.clone()],
            "nothing added: the root's text as it is",
        ),
        ("not JSON", vec![empty], "nothing added: not even parsed"),
        (
            "{}",
            vec![gpu.clone()],
            "no packages at the root: its gates say why",
        ),
        (root, Vec::new(), "no other workspace"),
    ] {
        assert_eq!(
            crate::merged_metadata(root_text, &others),
            Ok(root_text.to_owned()),
            "{said}"
        );
    }
    assert_eq!(
        crate::merged_metadata("not JSON", &[gpu]).map_err(|failure| failure.summary),
        Err("invalid cargo metadata: expected ident at line 1 column 2".to_owned()),
        "a root that is not JSON, when packages are added"
    );
    for (other, why) in [
        (
            "not JSON",
            "invalid cargo metadata: expected ident at line 1 column 2",
        ),
        ("{}", "cargo metadata without its packages"),
        (r#"{"packages":{}}"#, "cargo metadata without its packages"),
    ] {
        assert_eq!(
            crate::merged_metadata(root, &[other.to_owned()]).map_err(|failure| failure.summary),
            Err(why.to_owned()),
            "{other}"
        );
    }
    assert_eq!(
        crate::merged_metadata(root, &["{}".to_owned()]).map_err(|failure| failure.summary),
        Err("cargo metadata without its packages".to_owned()),
        "another workspace's metadata without packages"
    );
}

#[test]
fn lists_the_crates_of_each_workspace_from_the_root() {
    assert_eq!(
        crate::metadata_command(crate::CargoWorkspace::Root).line(),
        "cargo metadata --format-version 1 --no-deps --locked"
    );
    assert_eq!(
        crate::metadata_command(crate::CargoWorkspace::Apart(crate::ApartWorkspace::Gpu)).line(),
        "cargo metadata --format-version 1 --no-deps --locked --manifest-path crates/visual-gpu/Cargo.toml"
    );
}

#[test]
fn fails_when_the_gpu_workspaces_crates_cannot_be_listed() {
    let mut fake = passing();
    fake.broken = Some(
        crate::metadata_command(crate::CargoWorkspace::Apart(crate::ApartWorkspace::Gpu)).line(),
    );
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut fake, &mut Vec::new()),
        failed(
            "Tests turned off only where no test can hide, doc tests kept, each compile_fail naming its error code: cannot list the crates: cannot run `cargo metadata --format-version 1 --no-deps --locked --manifest-path crates/visual-gpu/Cargo.toml`: not found"
        ),
        "names the workspace's command"
    );
}

#[test]
fn requires_every_third_party_build_script_and_procedural_macro_to_be_reviewed() {
    let root = r#"{"packages":[{"name":"audio-core","version":"0.6.0","source":null,"targets":[{"kind":["custom-build"]}]},{"name":"libm","version":"0.2.16","source":"registry+x","targets":[{"kind":["lib"]},{"kind":["custom-build"]}]},{"name":"serde_derive","version":"1.0.0","source":"registry+x","targets":[{"kind":["proc-macro"]}]},{"name":"itoa","version":"1.0.0","source":"registry+x","targets":[{"kind":["lib"]}]}]}"#;
    let gpu = r#"{"packages":[{"name":"libm","version":"0.2.16","source":"registry+x","targets":[{"kind":["custom-build"]}]},{"name":"rustversion","version":"1.0.23","source":"registry+x","targets":[{"kind":["proc-macro"]},{"kind":["custom-build"]}]}]}"#;
    let metadata = [root.to_owned(), gpu.to_owned()];
    let reviewed = "# A comment.\nlibm@0.2.16 (build script) -- emits cfgs\nrustversion@1.0.23 (build script) -- probes rustc\nrustversion@1.0.23 (proc macro) -- reads rustc's version; reads no CARGO_PKG_VERSION of the crate it expands in\nserde_derive@1.0.0 (proc macro) -- derives from tokens; expands in no crate of either workspace\n";
    assert_eq!(
        crate::build_time_gate(&metadata, reviewed),
        Ok(()),
        "each third-party one reviewed once, whichever workspace builds it; the workspace's \
         own crates and crates without build code apart"
    );
    assert_eq!(
        crate::build_time_gate(
            &metadata,
            &reviewed.replace("libm@0.2.16", "libm@0.2.15").replace(
                " -- derives from tokens; expands in no crate of either workspace",
                ""
            )
        ),
        found(
            "code third-party crates run at build time must be reviewed in build-time-code.txt",
            &[
                "review without a reason: serde_derive@1.0.0 (proc macro)".to_owned(),
                "not reviewed: libm@0.2.16 (build script)".to_owned(),
                "not reviewed: serde_derive@1.0.0 (proc macro)".to_owned(),
                "stale review: libm@0.2.15 (build script)".to_owned(),
            ]
        ),
        "a new version, a review without a reason"
    );
    assert_eq!(
        crate::build_time_gate(
            &metadata,
            &reviewed
                .replace("reads no CARGO_PKG_VERSION", "reads no version")
                .replace(
                    "expands in no crate of either workspace",
                    "expands elsewhere"
                )
                .replace(
                    "(build script) -- emits cfgs",
                    "(build script) -- emits cfgs, reads nothing"
                )
        ),
        found(
            "code third-party crates run at build time must be reviewed in build-time-code.txt",
            &[
                "rustversion@1.0.23 (proc macro): its review states neither that it reads no \
                 CARGO_PKG_VERSION of the crate it expands in nor that it expands in no crate of \
                 either workspace"
                    .to_owned(),
                "serde_derive@1.0.0 (proc macro): its review states neither that it reads no \
                 CARGO_PKG_VERSION of the crate it expands in nor that it expands in no crate of \
                 either workspace"
                    .to_owned(),
            ]
        ),
        "a procedural macro's review that states neither clause; a build script's needs none"
    );
    assert_eq!(
        crate::build_time_gate(&["{".to_owned()], "").map_err(|failure| failure.summary),
        Err("invalid cargo metadata: EOF while parsing an object at line 1 column 1".to_owned()),
        "unreadable metadata"
    );
    assert_eq!(
        crate::resolved_metadata_command(crate::CargoWorkspace::Apart(crate::ApartWorkspace::Gpu))
            .line(),
        "cargo metadata --format-version 1 --locked --manifest-path crates/visual-gpu/Cargo.toml",
        "every crate the workspace builds, its dependencies' included"
    );
}

/// A workspace's resolved metadata holding the third-party `packages` (name and version)
/// and the GPU workspace's own crate.
fn metadata(packages: &[(&str, &str)]) -> String {
    let listed: Vec<String> = packages
        .iter()
        .map(|(name, version)| {
            format!(
                r#"{{"name":"{name}","version":"{version}","source":"registry+x","targets":[]}}"#
            )
        })
        .collect();
    format!(
        r#"{{"packages":[{},{{"name":"visual-gpu","version":"0.8.0","source":null,"targets":[]}}]}}"#,
        listed.join(",")
    )
}

/// The gate holding the GPU workspace's resolved metadata, `gpu`, to the root's, `root`.
fn against_gpu(root: &str, gpu: &str) -> Result<(), crate::Failure> {
    crate::shared_versions_gate(
        (crate::CargoWorkspace::Root, root),
        crate::ApartWorkspace::Gpu,
        gpu,
    )
}

#[test]
fn holds_the_crates_both_lock_files_share_at_one_version() {
    let root = metadata(&[("syn", "3.0.9"), ("proptest", "1.12.0"), ("libm", "0.2.16")]);
    assert_eq!(
        against_gpu(
            &root,
            &metadata(&[
                ("syn", "2.0.119"),
                ("syn", "3.0.9"),
                ("proptest", "1.12.0"),
                ("wgpu", "27.0.1")
            ])
        ),
        Ok(()),
        "a shared crate at the root's version; a release line only one workspace resolves \
         (syn 2), a crate of one workspace alone and the workspaces' own crates apart"
    );
    // What revealed it (third deep review of visual block 2, C17-3): two lock files nothing tied,
    // which Dependabot updates apart.
    assert_eq!(
        against_gpu(
            &root,
            &metadata(&[("proptest", "1.13.0"), ("libm", "0.2.15")])
        ),
        found(
            "the crates the root workspace and the GPU workspace resolve must be at one version in both lock files",
            &[
                format!(
                    "libm: Cargo.lock resolves 0.2.16, crates/visual-gpu/Cargo.lock 0.2.15: \
                     bring them to one version {}",
                    gpu_hint("libm", "0.2.15", "0.2.16")
                ),
                format!(
                    "proptest: Cargo.lock resolves 1.12.0, crates/visual-gpu/Cargo.lock 1.13.0: \
                     bring them to one version {}",
                    root_hint("proptest", "1.12.0", "1.13.0")
                ),
            ]
        ),
        "a minor and a patch release apart, each named with both versions; the older side \
         updated to the newer, by the exact command (finding H13-10 of the fifth deep review \
         of visual block 2 (#34): a `<version>` placeholder, which a shell reads as a \
         redirection); the commands need the network, so no test runs them"
    );
    assert_eq!(
        against_gpu(
            &metadata(&[("zerocopy", "0.0.1")]),
            &metadata(&[("zerocopy", "0.0.2"), ("bytemuck", "0.1.0")])
        ),
        found(
            "the crates the root workspace and the GPU workspace resolve must be at one version in both lock files",
            &[format!(
                "zerocopy: Cargo.lock resolves 0.0.1, crates/visual-gpu/Cargo.lock 0.0.2: {}",
                no_line_in_common("0.0.1", "root", "0.0.2")
            )]
        ),
        "no version in common, below 0.1 every patch release a line of its own"
    );
    assert_eq!(
        against_gpu(
            &metadata(&[
                ("rand", "1.2.0"),
                ("rand", "2.0.0"),
                ("serde", "0.2.1"),
                ("serde", "0.3.0")
            ]),
            &metadata(&[
                ("rand", "1.3.0"),
                ("rand", "2.0.0"),
                ("serde", "0.2.2"),
                ("serde", "0.3.0")
            ])
        ),
        found(
            "the crates the root workspace and the GPU workspace resolve must be at one version in both lock files",
            &[
                format!(
                    "rand: Cargo.lock resolves 1.2.0 and 2.0.0, crates/visual-gpu/Cargo.lock \
                     1.3.0 and 2.0.0: bring them to one version {}",
                    root_hint("rand", "1.2.0", "1.3.0")
                ),
                format!(
                    "serde: Cargo.lock resolves 0.2.1 and 0.3.0, crates/visual-gpu/Cargo.lock \
                     0.2.2 and 0.3.0: bring them to one version {}",
                    root_hint("serde", "0.2.1", "0.2.2")
                ),
            ]
        ),
        "a version in common, another release line apart: by major version from 1.0, by \
         minor below"
    );
    assert_eq!(
        against_gpu("{", &root).map_err(|failure| failure.summary),
        Err("invalid cargo metadata: EOF while parsing an object at line 1 column 1".to_owned()),
        "unreadable metadata"
    );
}

#[test]
fn names_one_exact_command_per_version_apart() {
    assert_eq!(
        against_gpu(
            &metadata(&[
                ("rand", "1.2.0"),
                ("rand", "2.1.0"),
                ("rand", "4.0.0"),
                ("x", "1.0.0-rc.2")
            ]),
            &metadata(&[
                ("rand", "1.3.0"),
                ("rand", "2.0.0"),
                ("rand", "3.0.0"),
                ("rand", "4.0.0"),
                ("x", "1.0.0-rc.10")
            ])
        ),
        found(
            "the crates the root workspace and the GPU workspace resolve must be at one version in both lock files",
            &[
                format!(
                    "rand: Cargo.lock resolves 1.2.0 and 2.1.0 and 4.0.0, \
                     crates/visual-gpu/Cargo.lock 1.3.0 and 2.0.0 and 3.0.0 and 4.0.0: bring them to one version {} and {}",
                    root_hint("rand", "1.2.0", "1.3.0"),
                    gpu_hint("rand", "2.0.0", "2.1.0")
                ),
                format!(
                    "x: Cargo.lock resolves 1.0.0-rc.2, crates/visual-gpu/Cargo.lock \
                     1.0.0-rc.10: bring them to one version {}",
                    root_hint("x", "1.0.0-rc.2", "1.0.0-rc.10")
                ),
            ]
        ),
        "the root's command first; a line the root lacks, beside a version in common \
         elsewhere, left alone; a pre-release's number compared as a number"
    );
    assert_eq!(
        against_gpu(
            &metadata(&[("a", "0.0.3"), ("a", "0.0.9")]),
            &metadata(&[("a", "0.0.4")])
        ),
        found(
            "the crates the root workspace and the GPU workspace resolve must be at one version in both lock files",
            &[format!(
                "a: Cargo.lock resolves 0.0.3 and 0.0.9, crates/visual-gpu/Cargo.lock 0.0.4: {}",
                no_line_in_common("0.0.4", "GPU", "0.0.9")
            )]
        ),
        "no release line in common: no command cargo would refuse"
    );
    // Finding L5-n2 of the sixth deep review of visual block 2 (#34): two commands, the second
    // naming the version the first had changed.
    // Finding MB-2 of the seventh deep review of visual block 2 (#34): with no release line
    // in common, `cargo update -p x@1.0.0 --precise 3.0.0` fails under a caret requirement.
    let root = [("x", "1.0.0")];
    for (gpu, versions, to, remedy, followed) in [
        (
            [("x", "2.0.0"), ("x", "3.0.0")],
            "2.0.0 and 3.0.0",
            "3.0.0",
            no_line_in_common("1.0.0", "root", "3.0.0"),
            "the root's brought to the newer line",
        ),
        (
            [("x", "1.1.0"), ("x", "2.0.0")],
            "1.1.0 and 2.0.0",
            "1.1.0",
            format!(
                "bring them to one version {}",
                root_hint("x", "1.0.0", "1.1.0")
            ),
            "the command followed",
        ),
    ] {
        assert_eq!(
            against_gpu(&metadata(&root), &metadata(&gpu)),
            found(
                "the crates the root workspace and the GPU workspace resolve must be at one version in both lock files",
                &[format!(
                    "x: Cargo.lock resolves 1.0.0, crates/visual-gpu/Cargo.lock {versions}: \
                     {remedy}"
                )]
            )
        );
        assert_eq!(
            against_gpu(&metadata(&[("x", to)]), &metadata(&gpu)),
            Ok(()),
            "{followed}"
        );
    }
}

#[test]
fn orders_versions_as_semantic_versioning_does() {
    // Finding L5-n1 of the sixth deep review of visual block 2 (#34): a pre-release was above its
    // release, so that the hint moved the release back to it.
    let ordered = [
        "0.9.10",
        "1.0.0-1",
        "1.0.0-2",
        "1.0.0-beta.2",
        "1.0.0-rc",
        "1.0.0-rc.2",
        "1.0.0-rc.10",
        "1.0.0",
        "1.0.1",
    ];
    for (at, one) in ordered.iter().enumerate() {
        for (other_at, other) in ordered.iter().enumerate() {
            assert_eq!(
                super::version_order(one, other),
                at.cmp(&other_at),
                "{one}, {other}"
            );
        }
    }
    for build in ["1.0.0", "1.0.0+b", "1.0.0+b-c.2"] {
        assert!(
            super::version_order("1.0.0+a", build).is_eq(),
            "{build}: build metadata orders nothing"
        );
    }
}

#[test]
fn refuses_cargo_metadata_without_its_root_or_its_packages_in_every_reader() {
    let (rootless, packageless) = (r#"{"packages":[]}"#, r#"{"workspace_root":"/r"}"#);
    let no_root = Err("cargo metadata names no workspace root".to_owned());
    let no_packages = Err("cargo metadata lists no packages".to_owned());
    let summary = |result: Result<(), crate::Failure>| result.map_err(|failure| failure.summary);
    for (got, expected, reader) in [
        (
            summary(crate::changes::crate_closures(rootless).map(drop)),
            &no_root,
            "the crates' closures",
        ),
        (
            summary(crate::changes::crate_builds(rootless).map(drop)),
            &no_root,
            "what the crates build",
        ),
        (
            summary(crate::library_gate(rootless)),
            &no_root,
            "the library gate",
        ),
        (
            summary(crate::shared_tests_gate(rootless)),
            &no_root,
            "the shared tests gate, its root",
        ),
        (
            summary(crate::shared_tests_gate(packageless)),
            &no_packages,
            "the shared tests gate, its packages",
        ),
        (
            summary(crate::part_license_gate(rootless, &[], &[])),
            &no_root,
            "the part license gate, its root",
        ),
        (
            summary(crate::part_license_gate(packageless, &[], &[])),
            &no_packages,
            "the part license gate, its packages",
        ),
        (
            summary(crate::untested_targets_gate(packageless, &[])),
            &no_packages,
            "the untested targets gate, its packages",
        ),
    ] {
        assert_eq!(&got, expected, "{reader}");
    }
    assert_eq!(
        summary(against_gpu(&metadata(&[("zerocopy", "0.0.1")]), "")),
        Err("invalid cargo metadata: EOF while parsing a value at line 1 column 0".to_owned()),
        "the GPU workspace's metadata, read after the root's"
    );
}

/// What the features gate says of `problems`.
fn features_failed(problems: &[&str]) -> Result<(), crate::Failure> {
    found(
        "each crate requests the features it relies on in its own manifest",
        &problems
            .iter()
            .map(|&problem| problem.to_owned())
            .collect::<Vec<_>>(),
    )
}

#[test]
fn holds_the_features_crates_rely_on_real_cargo_metadata_lists() {
    let (metadata, _) = fixture_metadata();
    assert_eq!(
        crate::features_gate(&metadata),
        features_failed(&[
            "audio-patch: its dependency on serde_json does not request `float_roundtrip`, \
             which it relies on: add `features = [\"float_roundtrip\"]` to it in its Cargo.toml",
            "audio-host: no development dependency on serde_json, whose `float_roundtrip` it \
             relies on (RELIED_FEATURES)",
            &every_dependent("audio-hash", "normal"),
            &every_dependent("visual-hash", "normal"),
            &every_dependent("visual-cli", "normal"),
        ]),
        "audio-cli requests it; audio-patch requests another feature only, said once, by its \
         row; audio-host has no serde_json; audio-hash, visual-hash and visual-cli request none"
    );
}

/// What the features gate says of `krate`, whose `kind` dependency on `serde_json` requests no
/// `float_roundtrip` ([`crate::dependencies::EVERY_DEPENDENT_FEATURES`]).
fn every_dependent(krate: &str, kind: &str) -> String {
    format!(
        "{krate}: its {kind} dependency on serde_json does not request `float_roundtrip`, which \
         every crate depending on serde_json requests itself (EVERY_DEPENDENT_FEATURES): add \
         `features = [\"float_roundtrip\"]` to it in its Cargo.toml"
    )
}

#[test]
fn refuses_every_dependency_on_serde_json_that_leaves_float_roundtrip_to_others() {
    // The crates of RELIED_FEATURES, each requesting it, then one more crate.
    let held = r#"{"name":"audio-cli","dependencies":[{"name":"serde_json","kind":null,"features":["float_roundtrip"]}]},{"name":"audio-patch","dependencies":[{"name":"serde_json","kind":null,"features":["float_roundtrip"]}]},{"name":"audio-host","dependencies":[{"name":"serde_json","kind":"dev","features":["float_roundtrip"]}]}"#;
    let gate = |dependencies: &str| {
        crate::features_gate(&format!(
            r#"{{"packages":[{held},{{"name":"audio-core","dependencies":[{dependencies}]}}]}}"#
        ))
    };
    for (dependencies, what) in [
        ("", "no dependency"),
        (
            r#"{"name":"serde","kind":null,"features":[]}"#,
            "another dependency, requesting nothing",
        ),
        (
            r#"{"name":"serde_json","kind":"dev","features":["float_roundtrip"]}"#,
            "its tests' dependency requesting it",
        ),
        (
            r#"{"name":"serde_json","kind":null,"features":["alloc","float_roundtrip"]}"#,
            "its code's, beside another",
        ),
    ] {
        assert_eq!(gate(dependencies), Ok(()), "{what}");
    }
    for (dependencies, kind, what) in [
        (
            r#"{"name":"serde_json","kind":"dev"}"#,
            "dev",
            "no features listed",
        ),
        (
            r#"{"name":"serde_json","kind":"dev","features":[]}"#,
            "dev",
            "its tests', none",
        ),
        (
            r#"{"name":"serde_json","kind":null,"features":["alloc"]}"#,
            "normal",
            "its code's, another only",
        ),
        (
            r#"{"name":"serde_json","kind":"build","features":["float"]}"#,
            "build",
            "a build dependency, a name like it",
        ),
        (
            r#"{"name":"serde_json","kind":"dev","features":[1]}"#,
            "dev",
            "not a name",
        ),
    ] {
        assert_eq!(
            gate(dependencies),
            features_failed(&[&every_dependent("audio-core", kind)]),
            "{what}"
        );
    }
    // Two dependencies of two kinds, each without it: both said.
    assert_eq!(
        gate(r#"{"name":"serde_json","kind":null},{"name":"serde_json","kind":"dev"}"#),
        features_failed(&[
            &every_dependent("audio-core", "normal"),
            &every_dependent("audio-core", "dev"),
        ]),
        "each kind"
    );
}

#[test]
fn refuses_each_way_a_crate_leaves_a_feature_it_relies_on_to_others() {
    let tested = r#"{"name":"serde_json","kind":"dev","features":["float_roundtrip"]}"#;
    let gate_with = |cli: &str, patch: &str, host: &str| {
        crate::features_gate(&format!(
            r#"{{"packages":[{cli}{{"name":"audio-patch","dependencies":[{patch}]}},{{"name":"audio-host","dependencies":[{host}]}}]}}"#
        ))
    };
    let gate = |cli: &str, patch: &str| gate_with(cli, patch, tested);
    let requested = r#"{"name":"serde_json","kind":null,"features":["alloc","float_roundtrip"]}"#;
    let cli = format!(r#"{{"name":"audio-cli","dependencies":[{requested}]}},"#);
    assert_eq!(
        gate(&cli, requested),
        Ok(()),
        "each requests it, beside another, audio-host's tests through their own"
    );
    for (host, problem, what) in [
        (
            requested,
            "no development dependency on serde_json, whose `float_roundtrip` it relies on \
             (RELIED_FEATURES)",
            "a tests' feature requested by the code's dependency only",
        ),
        (
            r#"{"name":"serde_json","kind":"dev","features":["alloc"]}"#,
            "its dependency on serde_json does not request `float_roundtrip`, which it relies \
             on: add `features = [\"float_roundtrip\"]` to it in its Cargo.toml",
            "its tests' dependency requesting another feature",
        ),
    ] {
        assert_eq!(
            gate_with(&cli, requested, host),
            features_failed(&[&format!("audio-host: {problem}")]),
            "{what}"
        );
    }
    let relies = "whose `float_roundtrip` it relies on (RELIED_FEATURES)";
    for (patch, what) in [
        (
            r#"{"name":"serde_json","kind":"dev","features":["float_roundtrip"]}"#,
            "only as a development dependency",
        ),
        (
            r#"{"name":"serde_json","kind":"build","features":["float_roundtrip"]}"#,
            "only as a build dependency",
        ),
        (
            r#"{"name":"serde","features":["float_roundtrip"]}"#,
            "another dependency",
        ),
        ("", "no dependency"),
    ] {
        assert_eq!(
            gate(&cli, patch),
            features_failed(&[&format!(
                "audio-patch: no normal dependency on serde_json, {relies}"
            )]),
            "{what}"
        );
    }
    let unrequested = "its dependency on serde_json does not request `float_roundtrip`, which \
                       it relies on: add `features = [\"float_roundtrip\"]` to it in its \
                       Cargo.toml";
    for (patch, what) in [
        (r#"{"name":"serde_json"}"#, "no features listed"),
        (r#"{"name":"serde_json","features":[]}"#, "none requested"),
        (
            r#"{"name":"serde_json","features":["float"]}"#,
            "another feature",
        ),
        (r#"{"name":"serde_json","features":[1]}"#, "not a name"),
    ] {
        assert_eq!(
            gate(&cli, patch),
            features_failed(&[&format!("audio-patch: {unrequested}")]),
            "{what}"
        );
    }
    assert_eq!(
        gate("", r#"{"name":"serde_json"}"#),
        features_failed(&[
            "audio-cli: not in the cargo metadata, so its features cannot be checked",
            &format!("audio-patch: {unrequested}"),
        ]),
        "a crate missing, and every problem told"
    );
    assert_eq!(
        crate::features_gate("[]").map_err(|failure| failure.summary),
        Err("cargo metadata lists no packages".to_owned()),
        "the metadata's error"
    );
}

#[test]
fn reviews_a_vendored_crates_build_script_as_third_party_code() {
    let [vendored, _] = crate::vendored::VENDORED_CRATES;
    let package = |dir: &str| {
        format!(
            r#"{{"name":"wgpu-hal","version":"30.0.2","source":null,"manifest_path":"/r/{dir}/Cargo.toml","targets":[{{"kind":["custom-build"]}}]}}"#
        )
    };
    let gpu = format!(
        r#"{{"packages":[{},{},{{"name":"visual-gpu","version":"0.1.0","source":null,"targets":[{{"kind":["custom-build"]}}]}}]}}"#,
        package(vendored.dir),
        package(&format!("{}x", vendored.dir)),
    );
    let reviewed = "wgpu-hal@30.0.2 (build script) -- emits cfgs\n";
    assert_eq!(
        crate::build_time_gate(core::slice::from_ref(&gpu), reviewed),
        Ok(()),
        "the copy's reviewed; a path package beside it and one with no manifest are ours"
    );
    assert_eq!(
        crate::build_time_gate(&[gpu], ""),
        found(
            "code third-party crates run at build time must be reviewed in build-time-code.txt",
            &["not reviewed: wgpu-hal@30.0.2 (build script)".to_owned()]
        ),
        "the copy's build script unreviewed"
    );
}

/// What the real `cargo metadata` says of the standalone fixture workspace, which takes the
/// places of the WGSL tools and of a crate of the project, and the root it names.
fn standalone_metadata() -> (String, String) {
    use crate::runner::Runner as _;
    let metadata = crate::tests::system(crate::tests::fixture("standalone"))
        .capture(&crate::metadata_command(crate::Checked::Tested(
            crate::CargoWorkspace::Root,
        )))
        .expect("cargo metadata");
    let root = crate::math_layer::workspace_root(&metadata).expect("a workspace root");
    (metadata, root)
}

#[test]
fn keeps_the_wgsl_tools_apart_from_every_other_part_in_real_cargo_metadata() {
    let (metadata, root) = standalone_metadata();
    let core = format!("{root}/crates/visual-core");
    let outside = |name: &str, kind: &str| {
        format!(
            "{name} depends on visual-core ({kind}, {core}): the WGSL tools depend on no other \
             part of the project, so that each can be published alone and its mutants tested \
             in copies of its workspace; move what it needs into tooling/wgsl, or the \
             dependency out of it"
        )
    };
    assert_eq!(
        crate::wgsl_standalone_gate(&metadata),
        step_found(&[
            outside("wgsl-test", "normal"),
            outside("wgsl-test-fuzz", "dev")
        ]),
        "a dependency of the tools and one of their fuzzing crate's tests, both out of the \
         suite; the fuzzing crate's on wgsl-test, and visual-core's own, accepted"
    );
    let within = metadata.replace(&format!("\"path\":\"{core}\""), "\"name\":\"none\"");
    assert_eq!(
        crate::wgsl_standalone_gate(&within),
        Ok(()),
        "no path out of the suite"
    );
    let dotted = metadata.replace(
        &format!("\"path\":\"{core}\""),
        &format!("\"path\":\"{root}/tooling/wgsl/../../crates/visual-core\""),
    );
    let dotted_path = format!("{root}/tooling/wgsl/../../crates/visual-core");
    assert_eq!(
        crate::wgsl_standalone_gate(&dotted),
        step_found(&[
            format!(
                "wgsl-test depends on visual-core (normal) by a path that is not as cargo \
                 writes it: {dotted_path}"
            ),
            format!(
                "wgsl-test-fuzz depends on visual-core (dev) by a path that is not as cargo \
                 writes it: {dotted_path}"
            ),
        ]),
        "a path below the suite only in its text, refused unread"
    );
    assert_eq!(
        crate::wgsl_standalone_gate(r#"{"workspace_root":"/r","packages":[{"name":"wgsl-test"}]}"#),
        failed("cargo metadata lists wgsl-test without a manifest"),
        "a package without its manifest"
    );
}

#[test]
fn holds_the_gpu_renderer_s_lock_and_the_wgsl_tools_to_each_other() {
    let gpu = metadata(&[("pollster", "0.4.1"), ("half", "2.7.1")]);
    let gate = |wgsl: &[(&str, &str)]| {
        crate::shared_versions_gate(
            (
                crate::CargoWorkspace::Apart(crate::ApartWorkspace::Gpu),
                &gpu,
            ),
            crate::ApartWorkspace::Wgsl,
            &metadata(wgsl),
        )
    };
    let refused = |problem: &str| {
        found(
            "the crates the GPU workspace and the WGSL tools workspace resolve must be at one \
             version in both lock files",
            &[problem.to_owned()],
        )
    };
    assert_eq!(
        gate(&[("pollster", "0.4.1"), ("half", "2.7.1"), ("libm", "0.2.16")]),
        Ok(()),
        "the crates both resolve at one version, a crate of the tools alone apart"
    );
    assert_eq!(
        gate(&[("pollster", "0.4.0")]),
        refused(
            "pollster: crates/visual-gpu/Cargo.lock resolves 0.4.1, tooling/wgsl/Cargo.lock \
             0.4.0: bring them to one version (see: cargo update --manifest-path \"$(git \
             rev-parse --show-toplevel)/tooling/wgsl/Cargo.toml\" -p pollster@0.4.0 --precise \
             0.4.1)"
        ),
        "a crate the root does not resolve, older in the tools' lock: the tools' moved"
    );
    assert_eq!(
        gate(&[("pollster", "0.4.2")]),
        refused(
            "pollster: crates/visual-gpu/Cargo.lock resolves 0.4.1, tooling/wgsl/Cargo.lock \
             0.4.2: bring them to one version (see: cargo update --manifest-path \"$(git \
             rev-parse --show-toplevel)/crates/visual-gpu/Cargo.toml\" -p pollster@0.4.1 \
             --precise 0.4.2)"
        ),
        "newer in the tools' lock: the renderer's moved, by its own manifest"
    );
    assert_eq!(
        gate(&[("pollster", "0.5.0")]),
        refused(
            "pollster: crates/visual-gpu/Cargo.lock resolves 0.4.1, tooling/wgsl/Cargo.lock \
             0.5.0: no release line is common to both: bring the GPU workspace's 0.4.1 to \
             0.5.0's release line (raise its requirement on the crate, or update the crate \
             requiring it), or move both workspaces to one line at once"
        ),
        "no line in common, the renderer's older: the leading workspace named"
    );
    assert_eq!(
        gate(&[("pollster", "0.3.9")]),
        refused(
            "pollster: crates/visual-gpu/Cargo.lock resolves 0.4.1, tooling/wgsl/Cargo.lock \
             0.3.9: no release line is common to both: bring the WGSL tools workspace's 0.3.9 \
             to 0.4.1's release line (raise its requirement on the crate, or update the crate \
             requiring it), or move both workspaces to one line at once"
        ),
        "no line in common, the tools' older"
    );
}

#[test]
fn names_each_workspace_and_its_lock_file() {
    assert_eq!(
        crate::CargoWorkspace::ALL.map(|workspace| (workspace.name(), workspace.lock())),
        [
            ("root workspace", "Cargo.lock"),
            ("GPU workspace", "crates/visual-gpu/Cargo.lock"),
            ("WGSL tools workspace", "tooling/wgsl/Cargo.lock"),
        ],
        "as the gates' messages say them"
    );
}
