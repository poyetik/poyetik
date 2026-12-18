//! Tests of the vendored crates: no gate of our code reads them, and their own gate holds each
//! to its published crate but its pinned patch.

use super::{
    SCRATCH_DENY, TAR_VARIABLES, VENDORED_CRATES, Vendored, advisory_problems, excluded_pathspecs,
    lock_problems, published_crate, scratch_manifest, unpack_command, vendored_gate,
};
use crate::steps::{Cmd, Dir, Failure};
use crate::tests::{DENY_SUMMARY, FAKE_CRATE, FAKE_UNPACKED, Fake, passing, scratch, system};
use crate::{Action, Runner, Step, run_steps};

/// A vendored crate of the tests, under a directory whose name a sibling extends.
const FIXTURE: Vendored = Vendored {
    dir: "crates/a/vendor/b",
    lock: "crates/a/Cargo.lock",
    name: "b",
    version: "1.2.3",
    checksum: "00",
    pinned: &[],
    removed: &[],
    reason: "a fix",
    removal: (1, 2),
};

#[test]
fn leaves_out_each_vendored_directory_literally() {
    let second = Vendored {
        dir: "c/[d]",
        ..FIXTURE
    };
    assert_eq!(
        excluded_pathspecs(&[FIXTURE, second]),
        [
            ":(exclude,literal)crates/a/vendor/b/",
            ":(exclude,literal)c/[d]/",
        ],
        "each directory, its name read literally"
    );
    assert_eq!(excluded_pathspecs(&[]), Vec::<String>::new(), "none");
}

#[test]
fn no_gate_reads_a_vendored_file() {
    let gate = || {
        vec![Step {
            name: "Unsafe code confined to the audited files".to_owned(),
            action: Action::UnsafeGate,
        }]
    };
    let [vendored, _] = VENDORED_CRATES;
    let raw_source = "/// A raw read.\npub unsafe fn read() {}\n".to_owned();

    let mut inside = passing();
    let _source = inside
        .files
        .insert(format!("{}/src/raw.rs", vendored.dir), raw_source.clone());
    assert_eq!(
        run_steps(&gate(), &mut inside, &mut Vec::new()),
        Ok(()),
        "the copy is not ours"
    );

    // The same file outside the copy, beside it, is refused: the gate would see it.
    let mut beside = passing();
    let _beside = beside
        .files
        .insert(format!("{}-raw.rs", vendored.dir), raw_source);
    assert_eq!(
        run_steps(&gate(), &mut beside, &mut Vec::new()).map_err(|failure| failure.summary),
        Err(format!(
            "Unsafe code confined to the audited files: the lint against unsafe code: {}-raw.rs:2: \
             names `unsafe` outside UNSAFE_FILES and the unit tests they declare: rustc does not \
             lint code expanded from another crate's macro, so unsafe code is written only where \
             Miri and the audit see it",
            vendored.dir
        )),
        "a file of ours"
    );
}

#[test]
fn every_copy_lies_in_the_workspace_apart_whose_lock_holds_it() {
    // So that a change to a copy reaches the workspace that builds it, whose mutants run
    // apart; the root's mutation diff leaves every copy out by name, whatever its place
    // (`a_change_to_the_wgsl_tools_copy_reaches_their_workspace_alone`).
    for vendored in VENDORED_CRATES {
        let Some(workspace) = vendored.lock.strip_suffix("/Cargo.lock") else {
            panic!("{} is a lock file", vendored.lock);
        };
        assert!(
            [
                crate::workspace::gpu_workspace!(),
                crate::workspace::wgsl_workspace!()
            ]
            .contains(&workspace)
                && vendored.dir.starts_with(&format!("{workspace}/vendor/")),
            "{} lies in the vendor/ of {workspace}, a workspace apart",
            vendored.dir
        );
    }
}

/// The copy of the vendored crate.
const COPY: &str = "crates/visual-gpu/vendor/wgpu-hal";

/// What the gate says of its problems.
const CONTEXT: &str =
    "every vendored crate is its published crate but its pinned patch, with no advisory";

/// The scratch package of the vendored crate.
const SCRATCH: &str = "target/xtask/vendored/wgpu-hal-30.0.2";

/// The fake's run of cargo-deny on the published crate.
const DENY: &str = "cargo deny --manifest-path target/xtask/vendored/wgpu-hal-30.0.2/Cargo.toml \
                    --config target/xtask/vendored/wgpu-hal-30.0.2/deny.toml --format json check \
                    advisories";

/// The fake's capture of cargo's metadata of the scratch package.
const METADATA: &str = "capture cargo metadata --format-version 1 --manifest-path \
                        target/xtask/vendored/wgpu-hal-30.0.2/Cargo.toml";

/// A change to the fake, in a case of a test.
type Edit = Box<dyn Fn(&mut Fake)>;

/// The change that puts `text` at `path`.
fn put(path: String, text: &'static str) -> Edit {
    Box::new(move |fake: &mut Fake| {
        let _file = fake.files.insert(path.clone(), text.to_owned());
    })
}

/// A report of cargo-deny that wrote `lines` and succeeded.
fn report(lines: &[&str]) -> crate::runner::Ran {
    crate::runner::Ran {
        stdout: String::new(),
        stderr: lines.join("\n"),
        ended: Ok(()),
    }
}

/// The gate over the real list, on `fake`.
fn gate(fake: &mut Fake) -> Result<(), Failure> {
    vendored_gate(fake, &VENDORED_CRATES)
}

/// The gate's verdict of `problems`.
fn refused(problems: &[String]) -> Result<(), Failure> {
    crate::steps::verdict(CONTEXT, problems.to_vec())
}

/// The summary of the gate's failure on `fake`, which must fail.
fn failure(fake: &mut Fake) -> String {
    gate(fake).map_or_else(|failure| failure.summary, |()| "passed".to_owned())
}

#[test]
fn passes_a_copy_that_is_its_published_crate_but_its_pins() {
    let mut fake = passing();
    assert_eq!(
        gate(&mut fake),
        Ok(()),
        "the copy as published, but its pins"
    );
    let [vendored, _] = VENDORED_CRATES;
    assert_eq!(
        fake.files.get(&format!("{SCRATCH}/Cargo.toml")),
        Some(&scratch_manifest(&vendored)),
        "a package of the published crate"
    );
    assert_eq!(
        fake.files.get(&format!("{SCRATCH}/deny.toml")),
        Some(&SCRATCH_DENY.to_owned()),
        "its advisories alone"
    );
    assert!(
        fake.files.contains_key(&format!("{SCRATCH}/src/lib.rs")),
        "its library"
    );
    for ran in [
        format!("fresh {FAKE_UNPACKED}"),
        METADATA.to_owned(),
        format!("TAR_OPTIONS= TAR_READER_OPTIONS= GZIP= tar -xzf {FAKE_CRATE} -C {FAKE_UNPACKED}"),
        DENY.to_owned(),
    ] {
        assert!(fake.ran.contains(&ran), "{ran}");
    }
    assert!(
        scratch_manifest(&vendored).contains(
            "\n[dependencies]\nwgpu-hal = { version = \"=30.0.2\", default-features = false }\n"
        ) && scratch_manifest(&vendored).ends_with("\n[workspace]\n"),
        "the published version exactly, in a workspace of its own"
    );
}

#[test]
fn refuses_a_patch_in_the_root_manifest() {
    let mut fake = passing();
    let root = fake.files.get_mut("Cargo.toml").expect("the root manifest");
    root.push_str("\n  [patch.crates-io]\nx = { path = \"y\" }\n");
    assert_eq!(
        gate(&mut fake),
        refused(&[
            "Cargo.toml: `[patch.crates-io]`: the root patches no crate (a vendored \
                   crate is patched in where it is used)"
                .to_owned()
        ]),
        "a patch of the root"
    );
}

#[test]
fn requires_the_lock_to_hold_the_copy_at_its_version() {
    let [vendored, _] = VENDORED_CRATES;
    let path = "[[package]]\nname = \"wgpu-hal\"\nversion = \"30.0.2\"\n";
    let registry =
        "[[package]]\nname = \"wgpu-hal\"\nversion = \"30.0.2\"\nsource = \"registry+x\"\n";
    let other = "[[package]]\nname = \"wgpu-hal-x\"\nversion = \"1.0.0\"\n";
    let lock = |packages: &[&str]| format!("version = 4\n\n{}", packages.join("\n"));
    let count = |found: usize| {
        vec![format!(
            "crates/visual-gpu/Cargo.lock holds {found} packages named wgpu-hal, not one: the \
             vendored copy alone"
        )]
    };
    assert_eq!(
        lock_problems(&lock(&[other, path]), &vendored),
        Vec::<String>::new(),
        "the copy, beside a crate its name prefixes"
    );
    assert_eq!(lock_problems(&lock(&[other]), &vendored), count(0), "none");
    assert_eq!(
        lock_problems(&lock(&[path, registry]), &vendored),
        count(2),
        "the registry's beside it, its patch unused"
    );
    assert_eq!(
        lock_problems(&lock(&[registry]), &vendored),
        vec![
            "crates/visual-gpu/Cargo.lock: wgpu-hal comes from a registry, not the vendored \
              copy: cargo dropped the patch"
                .to_owned()
        ],
        "the registry's alone"
    );
    assert_eq!(
        lock_problems(&lock(&[&path.replace("30.0.2", "30.0.3")]), &vendored),
        vec![
            "crates/visual-gpu/Cargo.lock: wgpu-hal is not at the vendored version 30.0.2"
                .to_owned()
        ],
        "another version"
    );
    // Each copy's own lock, the GPU renderer's and the WGSL tools'.
    for file in ["crates/visual-gpu/Cargo.lock", "tooling/wgsl/Cargo.lock"] {
        let mut fake = passing();
        let _lock = fake.files.insert(file.to_owned(), lock(&[registry]));
        assert_eq!(
            gate(&mut fake),
            refused(&[format!(
                "{file}: wgpu-hal comes from a registry, not the vendored copy: cargo dropped \
                 the patch"
            )]),
            "through the gate: {file}"
        );
    }
}

#[test]
fn holds_the_wgsl_tools_to_the_gpu_renderers_copy_byte_for_byte() {
    let [gpu, wgsl] = VENDORED_CRATES;
    assert_eq!(
        (gpu.dir, gpu.lock, wgsl.dir, wgsl.lock),
        (
            "crates/visual-gpu/vendor/wgpu-hal",
            "crates/visual-gpu/Cargo.lock",
            "tooling/wgsl/vendor/wgpu-hal",
            "tooling/wgsl/Cargo.lock"
        ),
        "each copy in its workspace, held by its lock"
    );
    assert_eq!(
        Vendored {
            dir: gpu.dir,
            lock: gpu.lock,
            ..wgsl
        },
        gpu,
        "the same published crate, the same pinned files"
    );
    // A pinned file of the WGSL tools' copy alone changed is refused there.
    let mut fake = passing();
    let Some((path, pin)) = wgsl.pinned.first() else {
        panic!("the copies pin their patched files");
    };
    let _digest = fake
        .files
        .insert(format!("sha256 {}/{path}", wgsl.dir), "00".to_owned());
    assert_eq!(
        gate(&mut fake),
        refused(&[format!(
            "tooling/wgsl/vendor/wgpu-hal/{path}: SHA-256 00, not its pinned {pin}"
        )]),
        "a copy that drifts from the other"
    );
}

#[test]
fn finds_the_published_crate_beside_the_sources_cargo_unpacked() {
    let [vendored, _] = VENDORED_CRATES;
    let package = |source: &str, manifest: &str| {
        format!(r#"{{"source":"{source}","manifest_path":"{manifest}"}}"#)
    };
    let crates_io = "registry+https://github.com/rust-lang/crates.io-index";
    let metadata = |packages: &[String]| format!(r#"{{"packages":[{}]}}"#, packages.join(","));
    assert_eq!(
        published_crate(
            &metadata(&[
                package(
                    "path+file:///r",
                    "/h/registry/src/i/wgpu-hal-30.0.2/Cargo.toml"
                ),
                package(crates_io, "/h/registry/src/i/wgpu-hal-30.0.1/Cargo.toml"),
                package(crates_io, "/h/git/checkouts/wgpu-hal-30.0.2/Cargo.toml"),
                package(crates_io, "/c/registry/src/j/wgpu-hal-30.0.2/Cargo.toml"),
            ]),
            &vendored
        ),
        Ok("/c/registry/cache/j/wgpu-hal-30.0.2.crate".to_owned()),
        "the published one, under the cargo home cargo uses"
    );
    let none = Err(Failure::from(
        "cargo's metadata names no wgpu-hal@30.0.2 of crates.io unpacked in a cargo home"
            .to_owned(),
    ));
    assert_eq!(
        published_crate(
            &metadata(&[package(
                "path+file:///r",
                "/h/registry/src/i/wgpu-hal-30.0.2/Cargo.toml"
            )]),
            &vendored
        ),
        none,
        "a path package"
    );
    assert_eq!(published_crate("{}", &vendored), none, "no packages");
    assert_eq!(
        published_crate("{", &vendored).map_err(|failure| failure.summary),
        Err("invalid cargo metadata: EOF while parsing an object at line 1 column 1".to_owned()),
        "not JSON"
    );
}

#[test]
fn refuses_a_published_crate_of_another_digest() {
    let mut fake = passing();
    let _digest = fake
        .files
        .insert(format!("sha256 {FAKE_CRATE}"), "00".to_owned());
    let [vendored, _] = VENDORED_CRATES;
    assert_eq!(
        gate(&mut fake),
        refused(&[format!(
            "{FAKE_CRATE}: SHA-256 00, not the pinned {}",
            vendored.checksum
        )]),
        "another crate"
    );
    assert!(
        !fake.ran.iter().any(|ran| ran.contains("tar -xzf")),
        "never unpacked"
    );
}

#[test]
fn refuses_every_file_the_copy_holds_otherwise() {
    let [vendored, _] = VENDORED_CRATES;
    let published = format!("{FAKE_UNPACKED}/wgpu-hal-30.0.2");
    let mod_rs = format!("{COPY}/src/metal/mod.rs");
    let mod_pin = vendored
        .pinned
        .iter()
        .find(|(path, _)| *path == "src/metal/mod.rs")
        .map(|(_, pin)| *pin)
        .expect("pinned");
    let cases: Vec<(Edit, String, &str)> = vec![
        (
            put(format!("{COPY}/src/new.rs"), ""),
            format!(
                "{COPY}/src/new.rs: not in the published crate, and neither pinned nor removed"
            ),
            "a file added, not pinned",
        ),
        (
            // What a file manager leaves, never tracked: the copy is walked on disk, as cargo
            // builds it, not as git lists it.
            put(format!("{COPY}/.DS_Store"), ""),
            format!("{COPY}/.DS_Store: not in the published crate, and neither pinned nor removed"),
            "a file on disk git does not track",
        ),
        (
            // The WGSL tools' copy holding it, the GPU renderer's alone without it.
            {
                let published = published.clone();
                Box::new(move |fake: &mut Fake| {
                    for path in [
                        format!("{published}/README.md"),
                        "tooling/wgsl/vendor/wgpu-hal/README.md".to_owned(),
                    ] {
                        let _file = fake.files.insert(path, String::new());
                    }
                })
            },
            format!(
                "{COPY}/README.md: missing, a file of the published crate not listed as removed"
            ),
            "a file of the crate left out of one copy",
        ),
        (
            put(format!("{COPY}/Cargo.lock"), ""),
            format!("{COPY}/Cargo.lock: listed as removed, yet in the copy"),
            "a removed file kept",
        ),
        (
            {
                let key = format!("sha256 {mod_rs}");
                Box::new(move |fake: &mut Fake| {
                    let _digest = fake.files.remove(&key);
                })
            },
            format!(
                "{mod_rs}: SHA-256 e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855, not its pinned {mod_pin}"
            ),
            "a pinned file changed",
        ),
        (
            {
                let path = mod_rs.clone();
                Box::new(move |fake: &mut Fake| {
                    let _file = fake.files.remove(&path);
                })
            },
            format!("{mod_rs}: pinned, yet not in the copy"),
            "a pinned file gone",
        ),
        (
            put(format!("{FAKE_UNPACKED}/stray"), ""),
            format!("{FAKE_CRATE} holds stray, outside wgpu-hal-30.0.2/"),
            "an archive holding a file beside its crate",
        ),
    ];
    for (edit, problem, what) in cases {
        let mut fake = passing();
        edit(&mut fake);
        assert_eq!(gate(&mut fake), refused(&[problem]), "{what}");
    }
    // A removal of no file, which both copies list.
    let mut fake = passing();
    let _gone = fake.files.remove(&format!("{published}/Cargo.lock"));
    assert_eq!(
        gate(&mut fake),
        refused(&[COPY, "tooling/wgsl/vendor/wgpu-hal"].map(|copy| format!(
            "{copy}/Cargo.lock: listed as removed, but the published crate holds no such file"
        ))),
        "a removal of no file"
    );
}

#[test]
fn holds_a_file_as_published_in_each_copy() {
    let published = format!("{FAKE_UNPACKED}/wgpu-hal-30.0.2");
    // A file of the published crate and of each copy, as published, then changed in one.
    let mut same = passing();
    for path in [
        format!("{published}/README.md"),
        format!("{COPY}/README.md"),
        "tooling/wgsl/vendor/wgpu-hal/README.md".to_owned(),
    ] {
        let _file = same.files.insert(path, "# wgpu-hal\n".to_owned());
    }
    assert_eq!(gate(&mut same), Ok(()), "a file as published");
    let _changed = same
        .files
        .insert(format!("{COPY}/README.md"), "# ours\n".to_owned());
    assert_eq!(
        gate(&mut same),
        refused(&[format!(
            "{COPY}/README.md: differs from the published crate's, and is not pinned"
        )]),
        "a file changed, not pinned"
    );
}

#[test]
fn refuses_an_advisory_of_the_published_crate() {
    let mut fake = passing();
    // cargo-deny fails, as it does on any advisory: its report says which crate's.
    fake.fail = Some(DENY.to_owned());
    let _report = fake.files.insert(
        format!("stderr {DENY}"),
        format!(
            "{}\n{DENY_SUMMARY}\n",
            diagnostic("error", "wgpu-hal", "30.0.2")
        ),
    );
    assert_eq!(
        gate(&mut fake),
        refused(&[
            "wgpu-hal@30.0.2: RUSTSEC-0000-0001: A flaw (cargo-deny, the published crate's \
                   advisories)"
                .to_owned()
        ]),
        "the vendored crate's advisory"
    );
}

/// One error diagnostic of cargo-deny's JSON report, of `severity`, on `name`@`version`.
fn diagnostic(severity: &str, name: &str, version: &str) -> String {
    format!(
        r#"{{"fields":{{"advisory":{{"id":"RUSTSEC-0000-0001"}},"code":"vulnerability","graphs":[{{"Krate":{{"name":"{name}","version":"{version}"}},"parents":[]}}],"message":"A flaw","severity":"{severity}"}},"type":"diagnostic"}}"#
    )
}

#[test]
fn reads_only_the_vendored_crates_advisories_in_a_whole_report() {
    let [vendored, _] = VENDORED_CRATES;
    let (own, other, older) = (
        diagnostic("error", "wgpu-hal", "30.0.2"),
        diagnostic("error", "naga", "30.0.0"),
        diagnostic("error", "wgpu-hal", "30.0.1"),
    );
    let own_finding = "wgpu-hal@30.0.2: RUSTSEC-0000-0001: A flaw (cargo-deny, the published \
                       crate's advisories)"
        .to_owned();
    let no_summary = |count: usize| {
        format!(
            "cargo-deny wrote {count} summaries of its advisories check, not one: it did not run to its end"
        )
    };
    let config = r#"{"fields":{"code":"unexpected-keys","message":"found 1 unexpected keys","severity":"error"},"type":"diagnostic"}"#;
    let coded = r#"{"fields":{"code":"yanked","graphs":[{"Krate":{"name":"wgpu-hal","version":"30.0.2"}}],"message":"yanked","severity":"error"},"type":"diagnostic"}"#;
    let logged_error = r#"{"fields":{"level":"ERROR","message":"no database"},"type":"log"}"#;
    let logged_warning = r#"{"fields":{"level":"WARN","message":"stale database"},"type":"log"}"#;
    for (lines, problems, what) in [
        (
            vec![DENY_SUMMARY, ""],
            vec![],
            "a clean report, a blank line ignored",
        ),
        (
            vec![own.as_str(), DENY_SUMMARY],
            vec![own_finding],
            "its own advisory",
        ),
        (
            vec![other.as_str(), older.as_str(), DENY_SUMMARY],
            vec![],
            "another crate's, or another version's: the tree resolved that day changes nothing",
        ),
        (
            vec![
                diagnostic("warning", "wgpu-hal", "30.0.2").as_str(),
                DENY_SUMMARY,
            ],
            vec![],
            "a warning, which fails no check",
        ),
        (
            vec![coded, DENY_SUMMARY],
            vec![
                "wgpu-hal@30.0.2: yanked: yanked (cargo-deny, the published crate's advisories)"
                    .to_owned(),
            ],
            "a finding of no advisory named by its code",
        ),
        (
            vec![config, DENY_SUMMARY],
            vec!["cargo-deny: found 1 unexpected keys".to_owned()],
            "an error of no crate",
        ),
        (
            vec![logged_error, logged_warning, DENY_SUMMARY],
            vec!["cargo-deny: no database".to_owned()],
            "an error it logs, not a warning",
        ),
        (
            vec!["error: no JSON", r#"{"type":"other"}"#, DENY_SUMMARY],
            vec![
                "cargo-deny wrote `error: no JSON`, not a record of its JSON report".to_owned(),
                r#"cargo-deny wrote `{"type":"other"}`, not a record of its JSON report"#
                    .to_owned(),
            ],
            "a line that is no record of its report",
        ),
        (
            vec![logged_error],
            vec!["cargo-deny: no database".to_owned(), no_summary(0)],
            "no summary",
        ),
        (
            vec![DENY_SUMMARY, DENY_SUMMARY],
            vec![no_summary(2)],
            "two summaries",
        ),
    ] {
        assert_eq!(
            advisory_problems(&report(&lines), &vendored),
            problems,
            "{what}"
        );
    }
}

#[test]
fn reads_the_report_whatever_cargo_deny_exits() {
    let [vendored, _] = VENDORED_CRATES;
    let other = diagnostic("error", "naga", "30.0.0");
    // Its exit says nothing: another crate's advisory fails it.
    let mut failed = report(&[other.as_str(), DENY_SUMMARY]);
    failed.ended = Err(crate::runner::CommandFailure::of(
        &Cmd::new("cargo", &["deny"], Dir::Root),
        crate::runner::Failed::Ended {
            exit: crate::runner::Exit::Code(1),
            reason: None,
        },
    ));
    assert_eq!(
        advisory_problems(&failed, &vendored),
        Vec::<String>::new(),
        "failed for another crate"
    );
    // But it must have started.
    let unstarted = crate::runner::CommandFailure::of(
        &Cmd::new("cargo", &["deny"], Dir::Root),
        crate::runner::Failed::NotStarted("no such file".to_owned()),
    );
    failed.ended = Err(unstarted.clone());
    assert_eq!(
        advisory_problems(&failed, &vendored),
        vec![format!("cannot run cargo-deny: {unstarted}")],
        "not started"
    );
}

#[test]
fn says_why_it_cannot_check_a_copy() {
    let broken = |line: String| {
        let mut fake = passing();
        fake.broken = Some(line);
        failure(&mut fake)
    };
    for (line, starts) in [
        (
            "read Cargo.toml".to_owned(),
            "cannot read Cargo.toml: ".to_owned(),
        ),
        (
            "read crates/visual-gpu/Cargo.lock".to_owned(),
            "cannot read crates/visual-gpu/Cargo.lock: ".to_owned(),
        ),
        (
            format!("fresh {FAKE_UNPACKED}"),
            format!("cannot empty {FAKE_UNPACKED}: busy"),
        ),
        (
            format!("write {SCRATCH}/deny.toml"),
            format!("cannot write {SCRATCH}/deny.toml: read-only"),
        ),
        (
            METADATA.trim_start_matches("capture ").to_owned(),
            "cannot fetch wgpu-hal@30.0.2: ".to_owned(),
        ),
        (
            format!("sha256 {FAKE_CRATE}"),
            format!("cannot read {FAKE_CRATE}: unreadable"),
        ),
        (
            format!(
                "TAR_OPTIONS= TAR_READER_OPTIONS= GZIP= tar -xzf {FAKE_CRATE} -C {FAKE_UNPACKED}"
            ),
            format!("cannot unpack {FAKE_CRATE}: "),
        ),
        (
            format!("walk {FAKE_UNPACKED}"),
            format!("cannot walk {FAKE_UNPACKED}: unreadable"),
        ),
        (
            format!("walk {COPY}"),
            format!("cannot walk {COPY}: unreadable"),
        ),
        (
            format!("sha256 {COPY}/src/metal/mod.rs"),
            format!("cannot read {COPY}/src/metal/mod.rs: unreadable"),
        ),
    ] {
        let summary = broken(line.clone());
        assert!(summary.starts_with(&starts), "{line}: {summary}");
    }
    // A file of both that cannot be read, on either side.
    let published = format!("{FAKE_UNPACKED}/wgpu-hal-30.0.2/README.md");
    for side in [format!("{COPY}/README.md"), published.clone()] {
        let mut fake = passing();
        for path in [published.clone(), format!("{COPY}/README.md")] {
            let _file = fake.files.insert(path, String::new());
        }
        fake.broken = Some(format!("read {side}"));
        assert_eq!(
            failure(&mut fake),
            format!("cannot read {side}: not UTF-8"),
            "{side}"
        );
    }
    // A link in the copy.
    let mut linked = passing();
    linked.not_files = vec![format!("{COPY}/src/link.rs")];
    assert_eq!(
        failure(&mut linked),
        format!("cannot walk {COPY}: {COPY}/src/link.rs: neither a regular file nor a directory"),
        "a link"
    );
    // The published crate absent from the cargo home.
    let mut absent = passing();
    let _digest = absent.files.remove(&format!("sha256 {FAKE_CRATE}"));
    assert_eq!(
        failure(&mut absent),
        format!("cannot read {FAKE_CRATE}: not found"),
        "no crate"
    );
}

#[test]
fn refuses_a_vendored_crate_through_its_step() {
    let [vendored, _] = VENDORED_CRATES;
    let mut fake = passing();
    let _digest = fake
        .files
        .insert(format!("sha256 {FAKE_CRATE}"), "00".to_owned());
    let step = Step {
        name: "Every vendored crate is its published crate but its pinned patch".to_owned(),
        action: Action::VendoredGate,
    };
    assert_eq!(
        run_steps(&[step], &mut fake, &mut Vec::new()).map_err(|failure| failure.summary),
        Err(format!(
            "Every vendored crate is its published crate but its pinned patch: {CONTEXT}: \
             {FAKE_CRATE}: SHA-256 00, not the pinned {}",
            vendored.checksum
        )),
        "refused through its step"
    );
}

#[test]
fn empties_each_variable_that_changes_what_tar_extracts() {
    assert_eq!(
        unpack_command("a.crate", "d").line(),
        "TAR_OPTIONS= TAR_READER_OPTIONS= GZIP= tar -xzf a.crate -C d",
        "each emptied"
    );
    // Two archives one after the other: tar stops at the first's end, unless a variable tells
    // it to read on (GNU tar's `--ignore-zeros`, libarchive's `read_concatenated_archives`),
    // which would unpack files the published crate's listing never shows.
    let dir = scratch("vendored-tar");
    let mut runner = system(dir.path());
    for (part, file) in [("one", "f.txt"), ("two", "g.txt")] {
        std::fs::create_dir_all(dir.join(format!("{part}/top"))).expect("a tree");
        std::fs::write(dir.join(format!("{part}/top/{file}")), "text\n").expect("a file");
        let pack = Cmd::new(
            "tar",
            &["-cf", &format!("{part}.tar"), "-C", part, "top"],
            Dir::Root,
        );
        runner.run(&pack).expect("packed");
    }
    let joined: Vec<u8> = ["one.tar", "two.tar"]
        .iter()
        .flat_map(|part| std::fs::read(dir.join(part)).expect("an archive"))
        .collect();
    std::fs::write(dir.join("both.tar"), joined).expect("joined");
    runner
        .run(&Cmd::new("gzip", &["-n", "both.tar"], Dir::Root))
        .expect("compressed");
    let unpack = |walker: &mut dyn Runner, env: Vec<(&'static str, String)>| {
        walker.fresh_dir("out").expect("emptied");
        let mut cmd = unpack_command("both.tar.gz", "out");
        cmd.env = env;
        walker
            .run(&cmd)
            .map_or(None, |()| walker.files_below("out").ok())
    };
    let plain = unpack(&mut runner, Vec::new());
    assert_eq!(
        plain,
        Some(vec!["top/f.txt".to_owned()]),
        "the first archive"
    );
    let mut effective = Vec::new();
    for (name, value) in [
        ("TAR_OPTIONS", "--ignore-zeros"),
        ("TAR_READER_OPTIONS", "read_concatenated_archives"),
        ("GZIP", "--no-such-option"),
    ] {
        let set = vec![(name, value.to_owned())];
        if unpack(&mut runner, set.clone()) != plain {
            effective.push(name);
        }
        let emptied: Vec<(&'static str, String)> =
            set.into_iter().chain(unpack_command("", "").env).collect();
        assert_eq!(unpack(&mut runner, emptied), plain, "{name} emptied");
    }
    assert!(
        !effective.is_empty(),
        "this machine's tar reads one of {TAR_VARIABLES:?}"
    );
}

#[test]
fn a_change_to_a_copy_reaches_the_gpu_workspace() {
    let changed = format!("{COPY}/src/metal/mod.rs");
    // The native check's GPU part, which runs the GPU workspace's tests.
    let mut native = crate::tests::native_fake(&[changed.as_str()]);
    let mut said = Vec::new();
    let parts = crate::changes::native_parts(
        &mut native,
        &mut said,
        "c0ffee0c0ffee0c0ffee0c0ffee0c0ffee0c0ffe",
        "aarch64-apple-darwin",
    )
    .map_err(|failure| failure.summary);
    assert!(
        parts
            .as_ref()
            .is_ok_and(|parts| parts.contains(&crate::NativePart::Gpu)),
        "the GPU part runs: {parts:?}, {}",
        String::from_utf8_lossy(&said)
    );
    // Its mutants: the GPU workspace's, whole.
    let mut fake = passing();
    let _change = fake.files.insert(
        format!("capture {}", crate::tests::CHANGES.0),
        crate::tests::one_line_change(&changed),
    );
    let _report = fake.files.insert(
        format!("{}/mutants.out/unviable.txt", crate::GPU_MUTANTS_OUT),
        String::new(),
    );
    let _none = fake.files.remove(crate::UNVIABLE_REPORT);
    let mutation: Vec<Step> = crate::tests::rust_mutation_of_changes()
        .into_iter()
        .take(1)
        .collect();
    assert_eq!(
        run_steps(&mutation, &mut fake, &mut Vec::new()),
        Ok(()),
        "mutated"
    );
    assert!(
        fake.ran
            .contains(&crate::apart_mutants_command(crate::ApartWorkspace::Gpu).line()),
        "every mutant of the GPU workspace: {:?}",
        fake.ran
    );
}

#[test]
fn a_change_to_the_wgsl_tools_copy_reaches_their_workspace_alone() {
    let changed = "tooling/wgsl/vendor/wgpu-hal/src/metal/mod.rs";
    // The native check's WGSL part, which runs the WGSL tools' tests, and not the GPU's.
    let mut native = crate::tests::native_fake(&[changed]);
    let mut said = Vec::new();
    let parts = crate::changes::native_parts(
        &mut native,
        &mut said,
        "c0ffee0c0ffee0c0ffee0c0ffee0c0ffee0c0ffe",
        "aarch64-apple-darwin",
    )
    .map_err(|failure| failure.summary);
    assert!(
        parts.as_ref().is_ok_and(|parts| {
            parts.contains(&crate::NativePart::Wgsl) && !parts.contains(&crate::NativePart::Gpu)
        }),
        "the WGSL part runs, the GPU's not: {parts:?}, {}",
        String::from_utf8_lossy(&said)
    );
    // Its mutants: the WGSL tools' workspace's, whole, and none of the root's: the fake
    // answers the root's diff as git does, the copies' directories left out.
    let mut fake = passing();
    let _change = fake.files.insert(
        format!("capture {}", crate::tests::CHANGES.0),
        crate::tests::one_line_change(changed),
    );
    let _report = fake.files.insert(
        format!("{}/mutants.out/unviable.txt", crate::WGSL_MUTANTS_OUT),
        String::new(),
    );
    let _none = fake.files.remove(crate::UNVIABLE_REPORT);
    let mutation: Vec<Step> = crate::tests::rust_mutation_of_changes()
        .into_iter()
        .take(1)
        .collect();
    assert_eq!(
        run_steps(&mutation, &mut fake, &mut Vec::new()),
        Ok(()),
        "mutated"
    );
    // Exactly one mutation run, the WGSL tools' workspace's whole (pass 4b of the fourth deep
    // review of the WGSL proof suite's catch-up, its finding C4b-40): neither the GPU's nor the
    // root's over the copy's lines, third-party code no mutation gate of ours reads.
    let wgsl = crate::apart_mutants_command(crate::ApartWorkspace::Wgsl).line();
    let runs: Vec<&String> = fake
        .ran
        .iter()
        .filter(|line| line.starts_with("cargo mutants"))
        .collect();
    assert_eq!(
        runs,
        [&wgsl],
        "every mutant of the WGSL tools' workspace, and no other run: {:?}",
        fake.ran
    );
}

#[test]
fn checks_each_release_the_copies_hold_once_and_each_copy_against_it() {
    let [gpu, wgsl] = VENDORED_CRATES;
    // The cheat: copies grouped by name alone, or every copy held to the first one's
    // release. A copy of another version is a release of its own, fetched for itself.
    let other = Vendored {
        version: "30.0.3",
        ..wgsl
    };
    let mut fake = passing();
    let _lock = fake.files.insert(
        "tooling/wgsl/Cargo.lock".to_owned(),
        "version = 4\n\n[[package]]\nname = \"wgpu-hal\"\nversion = \"30.0.3\"\n".to_owned(),
    );
    assert_eq!(
        vendored_gate(&mut fake, &[gpu, other]).map_err(|failure| failure.summary),
        Err(
            "cannot fetch wgpu-hal@30.0.3: `cargo metadata --format-version 1 --manifest-path \
             target/xtask/vendored/wgpu-hal-30.0.3/Cargo.toml` exited with code 1: failed"
                .to_owned()
        ),
        "the second release fetched for itself, which the fake does not answer"
    );
    // Two copies of one release pinning two archives: one of them is wrong, which the gate
    // cannot tell, and the pins are xtask's table's, not the directories' (pass 4b of the
    // fourth deep review of the WGSL proof suite's catch-up, its finding C4b-42).
    let drifted = Vendored {
        checksum: "00",
        ..wgsl
    };
    assert_eq!(
        vendored_gate(&mut passing(), &[gpu, drifted]),
        refused(&[format!(
            "VENDORED_CRATES pins more than one checksum for wgpu-hal@30.0.2 \
             (crates/visual-gpu/vendor/wgpu-hal: {}; tooling/wgsl/vendor/wgpu-hal: 00): one \
             release has one archive; pin every copy to the published .crate's SHA-256",
            gpu.checksum
        )])
    );
    // The release fetched, unpacked and checked against the advisories once for both of
    // its copies, as the gate's doc promises: a gate fetching it again for each copy passes
    // every check twice the same, which only a count sees.
    let mut once = passing();
    assert_eq!(
        vendored_gate(&mut once, &[gpu, wgsl]),
        Ok(()),
        "both copies held"
    );
    let count = |what: &str| once.ran.iter().filter(|line| line.contains(what)).count();
    assert_eq!(
        [
            count("cargo metadata --format-version 1 --manifest-path target/xtask/vendored/"),
            count("tar -xzf"),
            count("cargo deny --manifest-path target/xtask/vendored/"),
        ],
        [1, 1, 1],
        "once each: {:?}",
        once.ran
    );
}
