//! Tests of the pinned tools and the environment the check refuses, checked before any step.

use std::ffi::OsString;
use std::path::Path;

use crate::tests::{
    CHANGES_MODE, QUALITY, TOOLCHAIN, failed, found, passing, restore, scratch, system, tool_answer,
};
use crate::{
    CommandFailure, Exit, Failed, Failure, Runner, check_steps, preflight_gate, run_steps,
};

/// An environment that lets the checks run: no build variable, no Cargo configuration from
/// outside the repository.
const CLEAN: crate::Environment = crate::Environment {
    os: "linux",
    variables: Vec::new(),
    cargo_configs: Vec::new(),
    node_configs: Vec::new(),
    vulkan_searched: None,
    vulkan_overrides: Vec::new(),
    foreign_library_dirs: Vec::new(),
};

/// Answers each tool the gate asks with the next of `answers`, in the order it asks them,
/// and past their end with a failure naming the tool, which a test's exact expectation then
/// shows.
fn in_order(
    answers: &[Result<String, CommandFailure>],
) -> impl FnMut(&crate::Tool) -> Result<String, CommandFailure> + '_ {
    let mut next = answers.iter();
    move |tool| {
        next.next().cloned().unwrap_or_else(|| {
            Err(CommandFailure {
                line: format!("{} past the answers", tool.program),
                failed: Failed::NotStarted("not answered".to_owned()),
            })
        })
    }
}

/// A root manifest naming the pnpm release the fake's `pnpm` answers ([`tool_answer`]).
const MANIFEST: &str = r#"{"packageManager": "pnpm@1.2.3+sha512.0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}"#;

/// The preflight of every command: every tool, a Vulkan driver required, Windows refused.
fn required(
    answers: &[Result<String, CommandFailure>],
    node_version: &str,
    toolchain: &str,
    manifest: &str,
    environment: &crate::Environment,
) -> Result<(), Failure> {
    preflight_gate(
        &mut in_order(answers),
        node_version,
        toolchain,
        manifest,
        environment,
        &crate::Preflight::every(),
        crate::MutationRun::Absent,
    )
}

#[test]
fn checks_the_tools_and_the_platform_first() {
    let present = |node: &str| -> Vec<Result<String, CommandFailure>> {
        crate::TOOLS
            .iter()
            .map(|tool| {
                Ok(if tool.program == "node" {
                    node.to_owned()
                } else {
                    tool_answer(tool.program, tool.args.first().copied())
                })
            })
            .collect()
    };
    assert_eq!(
        required(
            &present("v22.23.4\n"),
            "22.23.4\n",
            TOOLCHAIN,
            MANIFEST,
            &crate::Environment {
                os: "macos",
                ..CLEAN
            }
        ),
        Ok(()),
        "the release of .node-version"
    );
    for (node, pinned) in [
        ("v22.24.0", "22.23.4"),
        ("v22.23.3", "22.23.4"),
        ("v24.1.0", "22.23.4"),
        ("garbage", "22.23.4"),
        ("v22.23.4", "22.23"),
    ] {
        assert_eq!(
            required(&present(node), pinned, TOOLCHAIN, MANIFEST, &CLEAN),
            found(
                "the checks cannot run here",
                &[format!(
                    "Node.js {node} is installed, the checks need {pinned}: install the Node.js \
                     release of .node-version (fnm, nvm and volta read it)"
                )]
            ),
            "{node} against {pinned}"
        );
    }
    let mut missing = present("v22.23.4");
    missing[6] = Err(CommandFailure {
        line: "cargo mutants --version".to_owned(),
        failed: Failed::Ended {
            exit: Exit::Code(101_i32),
            reason: Some("error: no such command: `mutants`".to_owned()),
        },
    });
    assert_eq!(
        required(&missing, "22.23.4", TOOLCHAIN, MANIFEST, &crate::Environment { os: "windows", ..CLEAN }),
        found("the checks cannot run here", &[
            "this command runs on macOS and Linux: on Windows, run it in WSL2".to_owned(),
            "`cargo mutants --version` exited with code 101: error: no such command: `mutants`; to install: cargo install --locked cargo-mutants@27.1.0".to_owned(),
        ]),
        "platform, and a missing tool with its own reason and how to install it"
    );
    assert_eq!(
        preflight_gate(&mut in_order(&missing), "22.23.4", TOOLCHAIN, MANIFEST, &crate::Environment { os: "windows", ..CLEAN }, &crate::Preflight::of(
                &crate::TOOLS.map(|tool| tool.id),
                crate::GpuDriver::Required,
                crate::Windows::Accepted
            ), crate::MutationRun::Absent),
        found("the checks cannot run here", &[
            "`cargo mutants --version` exited with code 101: error: no such command: `mutants`; to install: cargo install --locked cargo-mutants@27.1.0".to_owned(),
        ]),
        "Windows accepted where the Windows part runs, every tool still required"
    );
    assert_eq!(
        crate::NODE_FLOOR,
        (22, 18),
        "the engines of every package.json"
    );
}

#[test]
fn asks_every_tool_the_preflight_requires_and_no_other() {
    // Finding C4b-23 of the fourth deep review of the WGSL proof suite: the gate zipped answers
    // asked elsewhere with the tools it requires, so that answers one short passed, the last tool
    // never checked. It asks each itself, in the order of the tools, and no other, every command's
    // and one part's alike.
    use crate::ToolId::{
        Cargo, Deny, Fuzz, Git, Grep, LlvmCov, Miri, Mutants, Nextest, Nightly, Node, Pnpm,
        Prlimit, Rustc, Tar,
    };
    // The orders written as facts, never read from the preflight under test (the targeted
    // review of the fixes of the fourth deep review of the WGSL proof suite): every tool in
    // the order of the tools, and a part's three with what they need, Node for pnpm and the
    // compiler for cargo, in that same order.
    let every = [
        Git, Grep, Cargo, Nightly, Miri, LlvmCov, Mutants, Deny, Nextest, Fuzz, Node, Pnpm,
        Prlimit, Rustc, Tar,
    ];
    let part = crate::Preflight::of(
        &[Git, Pnpm, Cargo],
        crate::GpuDriver::Unneeded,
        crate::Windows::Refused,
    );
    for (preflight, expected, what) in [
        (
            crate::Preflight::every(),
            every.as_slice(),
            "every command's",
        ),
        (part, [Git, Cargo, Node, Pnpm, Rustc].as_slice(), "a part's"),
    ] {
        let mut asked = Vec::new();
        let result = preflight_gate(
            &mut |tool| {
                asked.push(tool.id);
                Ok(tool_answer(tool.program, tool.args.first().copied()))
            },
            "22.23.4",
            TOOLCHAIN,
            MANIFEST,
            &crate::Environment {
                os: "macos",
                ..CLEAN
            },
            &preflight,
            crate::MutationRun::Absent,
        );
        assert_eq!((result, asked.as_slice()), (Ok(()), expected), "{what}");
    }
}

#[test]
fn requires_prlimit_on_linux_only() {
    let mut answers: Vec<Result<String, CommandFailure>> = crate::TOOLS
        .iter()
        .map(|tool| Ok(tool_answer(tool.program, tool.args.first().copied())))
        .collect();
    let at = crate::TOOLS
        .iter()
        .position(|tool| tool.program == "prlimit")
        .expect("prlimit among the tools");
    assert_eq!(crate::TOOLS[at].args, ["--version"], "asked its version");
    for os in ["linux", "macos"] {
        assert_eq!(
            required(
                &answers,
                "22.23.4",
                TOOLCHAIN,
                MANIFEST,
                &crate::Environment { os, ..CLEAN }
            ),
            Ok(()),
            "{os}: installed"
        );
    }
    answers[at] = Err(CommandFailure {
        line: "prlimit --version".to_owned(),
        failed: Failed::NotStarted("No such file or directory (os error 2)".to_owned()),
    });
    assert_eq!(
        required(
            &answers,
            "22.23.4",
            TOOLCHAIN,
            MANIFEST,
            &crate::Environment {
                os: "macos",
                ..CLEAN
            }
        ),
        Ok(()),
        "not read off Linux, where the mutation tests run without it"
    );
    assert_eq!(
        required(&answers, "22.23.4", TOOLCHAIN, MANIFEST, &CLEAN),
        failed(
            "the checks cannot run here: cannot run `prlimit --version`: No such file or \
             directory (os error 2); to install: install util-linux (its prlimit bounds the \
             memory of each test program of the mutation tests)"
        ),
        "missing on Linux, with how to install it"
    );
}

#[test]
fn requires_a_vulkan_driver_on_linux_only() {
    let answers: Vec<Result<String, CommandFailure>> = crate::TOOLS
        .iter()
        .map(|tool| Ok(tool_answer(tool.program, tool.args.first().copied())))
        .collect();
    let missing = crate::Environment {
        vulkan_searched: Some(vec![
            "/etc/vulkan/icd.d".to_owned(),
            "/usr/share/vulkan/icd.d".to_owned(),
        ]),
        ..CLEAN
    };
    assert_eq!(
        required(
            &answers,
            "22.23.4",
            TOOLCHAIN,
            MANIFEST,
            &crate::Environment {
                os: "macos",
                ..missing.clone()
            }
        ),
        Ok(()),
        "not read off Linux, where Metal needs no driver to install"
    );
    assert_eq!(
        required(&answers, "22.23.4", TOOLCHAIN, MANIFEST, &missing),
        failed(
            "the checks cannot run here: no Vulkan driver declared to the loader (searched \
             /etc/vulkan/icd.d, /usr/share/vulkan/icd.d; VK_DRIVER_FILES and VK_ICD_FILENAMES \
             unset); to install: install a Vulkan driver, which the tests of the workspaces \
             apart render on (on Ubuntu, mesa-vulkan-drivers: lavapipe renders on the CPU), or \
             name its manifest with VK_DRIVER_FILES if your loader searches other system \
             directories than these"
        ),
        "missing on Linux, with where the loader looked and how to install one"
    );
    assert_eq!(
        required(&answers, "22.23.4", TOOLCHAIN, MANIFEST, &CLEAN),
        Ok(()),
        "a driver declared"
    );
    assert_eq!(
        preflight_gate(
            &mut in_order(&answers),
            "22.23.4",
            TOOLCHAIN,
            MANIFEST,
            &missing,
            &crate::Preflight::of(
                &crate::TOOLS.map(|tool| tool.id),
                crate::GpuDriver::Unneeded,
                crate::Windows::Refused
            ),
            crate::MutationRun::Absent
        ),
        Ok(()),
        "not required where nothing renders on the GPU (the final part of CI)"
    );
}

#[test]
fn a_driver_added_beside_the_systems_declares_none() {
    // `VK_ADD_DRIVER_FILES` is refused, and it does not hide that the system declares no driver.
    let variable =
        |name: &str| (name == "VK_ADD_DRIVER_FILES").then(|| OsString::from("/opt/icd.json"));
    assert!(
        crate::preflight::vulkan_searched(&variable, &|_| false).is_some(),
        "the directories are still reported as searched"
    );
}

#[test]
fn looks_for_vulkan_drivers_where_the_loader_does() {
    use std::ffi::OsString;
    let lookup = |pairs: &[(&str, &str)]| {
        let pairs: Vec<(String, OsString)> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), OsString::from(value)))
            .collect();
        move |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        }
    };
    let dirs = |pairs: &[(&str, &str)]| -> Vec<String> {
        crate::preflight::vulkan_driver_dirs(&lookup(pairs))
            .into_iter()
            .map(|dir| dir.display().to_string())
            .collect()
    };
    assert_eq!(
        dirs(&[("HOME", "/home/u")]),
        [
            "/home/u/.config/vulkan/icd.d",
            "/etc/xdg/vulkan/icd.d",
            "/usr/local/etc/vulkan/icd.d",
            "/etc/vulkan/icd.d",
            "/home/u/.local/share/vulkan/icd.d",
            "/usr/local/share/vulkan/icd.d",
            "/usr/share/vulkan/icd.d",
        ],
        "the loader's defaults: the XDG directories, then the system's"
    );
    assert_eq!(
        dirs(&[
            ("XDG_CONFIG_HOME", "/c"),
            ("XDG_CONFIG_DIRS", "/d1:/d2"),
            ("XDG_DATA_HOME", "/h"),
            ("XDG_DATA_DIRS", "/nix/store/x/share"),
        ]),
        [
            "/c/vulkan/icd.d",
            "/d1/vulkan/icd.d",
            "/d2/vulkan/icd.d",
            "/usr/local/etc/vulkan/icd.d",
            "/etc/vulkan/icd.d",
            "/h/vulkan/icd.d",
            "/nix/store/x/share/vulkan/icd.d",
        ],
        "each XDG variable set, no home: as the loader reads them (NixOS's data directories)"
    );
    assert_eq!(
        dirs(&[("XDG_CONFIG_DIRS", ""), ("XDG_DATA_DIRS", "")]),
        [
            "/etc/xdg/vulkan/icd.d",
            "/usr/local/etc/vulkan/icd.d",
            "/etc/vulkan/icd.d",
            "/usr/local/share/vulkan/icd.d",
            "/usr/share/vulkan/icd.d",
        ],
        "an empty list is unset, as XDG says"
    );
    // Which directories hold a manifest, asked of a stand-in: the search never reads this
    // machine's own drivers.
    let searched = |pairs: &[(&str, &str)], holding: Option<&str>| {
        crate::preflight::vulkan_searched(&lookup(pairs), &|dir: &Path| {
            holding.is_some_and(|holding| dir == Path::new(holding))
        })
    };
    let home = [("HOME", "/home/u")];
    assert_eq!(
        searched(&home, None),
        Some(dirs(&home)),
        "no manifest: every directory searched named"
    );
    assert_eq!(
        searched(&home, Some("/home/u/.local/share/vulkan/icd.d")),
        None,
        "a driver's manifest in one of them"
    );
    assert_eq!(
        searched(&home, Some("/opt/vulkan/icd.d")),
        Some(dirs(&home)),
        "a manifest where the loader does not look is none"
    );
    for variable in ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"] {
        assert_eq!(
            searched(
                &[variable, "HOME"].map(|name| (name, "/opt/icd.json")),
                None
            ),
            None,
            "{variable} names a driver to the loader directly"
        );
    }
    assert_eq!(
        searched(&[("VK_DRIVER_FILES", ""), ("HOME", "/home/u")], None),
        Some(dirs(&home)),
        "an empty variable names none"
    );
}

#[test]
fn takes_an_empty_xdg_home_as_unset() {
    let dirs: Vec<String> = crate::preflight::vulkan_driver_dirs(&|name: &str| match name {
        "HOME" => Some(OsString::from("/h")),
        "XDG_CONFIG_HOME" | "XDG_DATA_HOME" => Some(OsString::new()),
        _ => None,
    })
    .into_iter()
    .map(|dir| dir.display().to_string())
    .collect();
    assert_eq!(
        dirs,
        [
            "/h/.config/vulkan/icd.d",
            "/etc/xdg/vulkan/icd.d",
            "/usr/local/etc/vulkan/icd.d",
            "/etc/vulkan/icd.d",
            "/h/.local/share/vulkan/icd.d",
            "/usr/local/share/vulkan/icd.d",
            "/usr/share/vulkan/icd.d",
        ],
        "an empty home is unset, as XDG says: never a directory relative to where xtask \
         runs, which the loader never searches"
    );
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "shows what the ban of DirEntry::file_type in clippy.toml keeps out of the lookup of Vulkan manifests, which also proves the lint fires: the entry's type is the link's, never its target's"
)]
fn a_directory_entry_s_type_is_the_link_s_own() {
    let target = scratch("entry-type-target");
    std::fs::write(target.0.join("driver.json"), "{}").expect("a manifest");
    let dir = scratch("entry-type");
    std::os::unix::fs::symlink(target.0.join("driver.json"), dir.0.join("icd.json"))
        .expect("a link");
    let entry = std::fs::read_dir(&dir.0)
        .expect("the directory")
        .next()
        .expect("one entry")
        .expect("readable");
    let kind = entry.file_type().expect("its type");
    assert!(
        (kind.is_symlink(), kind.is_file(), entry.path().is_file()) == (true, false, true),
        "a link to a file is no file to DirEntry::file_type, one to Path::is_file"
    );
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "shows what the ban of DirEntry::metadata in clippy.toml keeps out of the lookup of Vulkan manifests, which also proves the lint fires: the entry's metadata is the link's, never its target's, a sibling of DirEntry::file_type (finding F17-4 of the fourth deep review of visual block 2)"
)]
fn a_directory_entry_s_metadata_is_the_link_s_own() {
    let target = scratch("entry-metadata-target");
    std::fs::write(target.0.join("driver.json"), "{}").expect("a manifest");
    let dir = scratch("entry-metadata");
    std::os::unix::fs::symlink(target.0.join("driver.json"), dir.0.join("icd.json"))
        .expect("a link");
    let entry = std::fs::read_dir(&dir.0)
        .expect("the directory")
        .next()
        .expect("one entry")
        .expect("readable");
    let kind = entry.metadata().expect("its metadata").file_type();
    assert!(
        (kind.is_symlink(), kind.is_file(), entry.path().is_file()) == (true, false, true),
        "a link to a file is no file to DirEntry::metadata, one to Path::is_file"
    );
}

/// A link to a manifest in a directory of its own, its target in another, both kept while
/// the guards live.
fn linked_manifest(
    name: &str,
) -> (
    crate::tests::Scratch,
    crate::tests::Scratch,
    std::path::PathBuf,
) {
    let target = scratch(&format!("{name}-target"));
    std::fs::write(target.0.join("driver.json"), "{}").expect("a manifest");
    let dir = scratch(name);
    let link = dir.0.join("icd.json");
    std::os::unix::fs::symlink(target.0.join("driver.json"), &link).expect("a link");
    (target, dir, link)
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "shows what the ban of std::fs::symlink_metadata in clippy.toml keeps out, which also proves the lint fires: the metadata is the link's, never its target's, a sibling of DirEntry::metadata (finding H11-5 of the fifth deep review of visual block 2)"
)]
fn a_link_s_metadata_is_its_own() {
    let (_target, _dir, link) = linked_manifest("link-metadata");
    let kind = std::fs::symlink_metadata(&link)
        .expect("its metadata")
        .file_type();
    assert!(
        (kind.is_symlink(), kind.is_file(), link.is_file()) == (true, false, true),
        "a link to a file is no file to symlink_metadata, one to Path::is_file"
    );
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "shows what the ban of Path::symlink_metadata in clippy.toml keeps out, which also proves the lint fires: the metadata is the link's, never its target's, a sibling of DirEntry::metadata (finding H11-5 of the fifth deep review of visual block 2)"
)]
fn a_path_s_link_metadata_is_its_own() {
    let (_target, _dir, link) = linked_manifest("path-link-metadata");
    let kind = link.symlink_metadata().expect("its metadata").file_type();
    assert!(
        (kind.is_symlink(), kind.is_file(), link.is_file()) == (true, false, true),
        "a link to a file is no file to Path::symlink_metadata, one to Path::is_file"
    );
}

#[test]
fn reads_a_vulkan_driver_directory_for_its_manifests() {
    use crate::preflight::holds_a_manifest;
    let dir = scratch("vulkan");
    assert!(!holds_a_manifest(&dir.0.join("absent")), "no directory");
    std::fs::write(dir.0.join("notes.txt"), "").expect("not a manifest");
    std::fs::create_dir_all(dir.0.join("nested.json")).expect("a directory named alike");
    assert!(!holds_a_manifest(&dir.0), "no manifest file");
    std::fs::write(dir.0.join("lvp_icd.x86_64.json"), "{}").expect("a manifest");
    assert!(holds_a_manifest(&dir.0), "a driver's manifest");
    // The loader opens each manifest by its path (`fopen`), which follows links: a
    // directory of links to manifests elsewhere (NixOS, Guix, a driver managed by links)
    // declares drivers, a dangling link or a link to a directory does not.
    let target = scratch("vulkan-target");
    std::fs::write(target.0.join("driver.json"), "{}").expect("a manifest elsewhere");
    let links = |name: &str, to: &Path| {
        let linking = scratch(name);
        std::os::unix::fs::symlink(to, linking.0.join("icd.json")).expect("a link");
        holds_a_manifest(&linking.0)
    };
    assert!(
        links("vulkan-linked", &target.0.join("driver.json")),
        "a link to a manifest"
    );
    assert!(
        !links("vulkan-dangling", &target.0.join("absent.json")),
        "a dangling link"
    );
    assert!(
        !links("vulkan-to-dir", &target.0),
        "a link to a directory named as a manifest"
    );
}

#[test]
fn requires_the_rust_release_of_the_toolchain_file() {
    let answers = |rustc: &str| -> Vec<Result<String, CommandFailure>> {
        crate::TOOLS
            .iter()
            .map(|tool| {
                Ok(if tool.program == "rustc" {
                    rustc.to_owned()
                } else {
                    tool_answer(tool.program, tool.args.first().copied())
                })
            })
            .collect()
    };
    assert_eq!(
        required(
            &answers("rustc 1.99.1 (58cf8f9c3 2026-10-13)\n"),
            "22.23.4",
            TOOLCHAIN,
            MANIFEST,
            &CLEAN
        ),
        Ok(()),
        "the channel of rust-toolchain.toml"
    );
    let hint = "the release of rust-toolchain.toml, which rustup installs: \
                remove what overrides it (`rustup override unset`)";
    for (rustc, toolchain) in [
        ("rustc 1.98.0 (aaaaaaaaa 2026-09-01)", TOOLCHAIN),
        ("rustc 1.99.1-beta.2 (bbbbbbbbb 2026-10-01)", TOOLCHAIN),
        ("rustc 1.100.0-nightly (ccccccccc 2026-11-01)", TOOLCHAIN),
        (
            "rustc 1.99.1 (58cf8f9c3 2026-10-13)",
            "[toolchain]\nchannel = \"1.99.10\"\n",
        ),
        ("rustc", TOOLCHAIN),
    ] {
        let channel = crate::toolchain_channel(toolchain).unwrap_or_default();
        assert_eq!(
            required(&answers(rustc), "22.23.4", toolchain, MANIFEST, &CLEAN),
            found(
                "the checks cannot run here",
                &[format!(
                    "{rustc} is installed, the checks need {channel} of rust-toolchain.toml: {hint}"
                )]
            ),
            "{rustc} against {toolchain:?}"
        );
    }
    for toolchain in [
        "[toolchain]\nprofile = \"minimal\"\n",
        "[toolchain]\nchannel = 1.99.1\n",
        "[toolchain]\nchannels = \"1.99.1\"\n",
        "[toolchain]\nchannel = \"\"\n",
    ] {
        assert_eq!(crate::toolchain_channel(toolchain), None, "{toolchain:?}");
        assert_eq!(
            required(
                &answers("rustc 1.99.1 (58cf8f9c3 2026-10-13)"),
                "22.23.4",
                toolchain,
                MANIFEST,
                &CLEAN
            ),
            found(
                "the checks cannot run here",
                &["rust-toolchain.toml must pin one release: channel = \"X.Y.Z\"".to_owned()]
            ),
            "{toolchain:?}"
        );
    }
    assert_eq!(crate::toolchain_channel(TOOLCHAIN), Some("1.99.1"), "read");
    assert_eq!(
        crate::toolchain_channel("[toolchain]\n  channel   =   \"1.99.1\"  \n"),
        Some("1.99.1"),
        "spaces around"
    );
    let without = crate::runner::command("rustc", Path::new("."), &[]);
    assert!(
        without
            .get_envs()
            .any(|(name, value)| name == "RUSTUP_TOOLCHAIN" && value.is_none()),
        "no command inherits the toolchain rustup chose for xtask itself"
    );
}

#[test]
fn refuses_what_changes_cargo_from_outside_the_repository() {
    let answers: Vec<Result<String, CommandFailure>> = crate::TOOLS
        .iter()
        .map(|tool| Ok(tool_answer(tool.program, tool.args.first().copied())))
        .collect();
    let refused = [
        "RUSTFLAGS",
        "RUSTDOCFLAGS",
        "CARGO_ENCODED_RUSTFLAGS",
        "CARGO_ENCODED_RUSTDOCFLAGS",
        "CARGO_BUILD_TARGET",
        "CARGO_BUILD_RUSTFLAGS",
        "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS",
        "CARGO_PROFILE_RELEASE_OPT_LEVEL",
        "CARGO_UNSTABLE_BUILD_STD",
        // Nextest's own settings: a retried test, another profile, no test accepted.
        "NEXTEST_RETRIES",
        "NEXTEST_PROFILE",
        "NEXTEST_NO_TESTS",
        "RUSTC",
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
        "RUSTDOC",
        "CLIPPY_CONF_DIR",
        // The compiler acting as a nightly one, which only the doc tests of the codes set.
        "RUSTC_BOOTSTRAP",
        // The engine block a build names: the checks build every engine block.
        "POYETIK_ENGINE_BLOCK",
    ];
    let accepted = [
        "CARGO_TARGET_DIR",
        "CARGO_HOME",
        "CARGO_MANIFEST_DIR",
        "RUSTUP_TOOLCHAIN",
        "RUSTUP_HOME",
        "RUSTC_BOOTSTRAP_X",
        "XRUSTFLAGS",
        "rustflags",
        "CARGO_TARGET",
        "POYETIK_ENGINE_BLOCKS",
        "NEXTESTX",
        "PATH",
    ];
    for name in refused {
        assert!(crate::refused_variable(name), "{name}");
    }
    for name in accepted {
        assert!(!crate::refused_variable(name), "{name}");
    }
    let hostile = crate::Environment {
        os: "linux",
        variables: refused
            .iter()
            .chain(&accepted)
            .map(|name| (*name).to_owned())
            .collect(),
        cargo_configs: vec!["/home/x/.cargo/config.toml".to_owned()],
        node_configs: Vec::new(),
        vulkan_searched: None,
        vulkan_overrides: Vec::new(),
        foreign_library_dirs: Vec::new(),
    };
    let mut problems: Vec<String> = refused
        .iter()
        .map(|name| {
            format!("{name} is set, which changes what cargo builds or how it lints: unset it")
        })
        .collect();
    problems.push(
        "/home/x/.cargo/config.toml configures every cargo command here: move it away (the \
         configuration of the repository is .cargo/config.toml)"
            .to_owned(),
    );
    assert_eq!(
        required(&answers, "22.23.4", TOOLCHAIN, MANIFEST, &hostile),
        found("the checks cannot run here", &problems),
        "each by name"
    );
    let mut fake = passing();
    fake.environment.variables = vec!["RUSTFLAGS".to_owned()];
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut fake, &mut Vec::new()),
        failed(
            "Tools and platform: the checks cannot run here: RUSTFLAGS is set, which changes \
             what cargo builds or how it lints: unset it"
        ),
        "the check reads the environment of its runner"
    );
}

#[test]
fn lists_the_npm_and_pnpm_configurations_of_the_user_and_the_machine() {
    let configs_of = |home: Option<&str>,
                      xdg: Option<&str>,
                      path: Option<&str>,
                      node: Option<&str>|
     -> Vec<String> {
        crate::node_config_candidates(
            home.map(OsString::from),
            xdg.map(OsString::from),
            path.map(OsString::from).as_deref(),
            node.map(Path::new),
        )
        .iter()
        .map(|candidate| candidate.display().to_string())
        .collect()
    };
    let configs = |home: Option<&str>, xdg: Option<&str>, path: Option<&str>| {
        configs_of(home, xdg, path, None)
    };
    assert_eq!(
        configs(Some("/home/x"), None, Some("/opt/node/bin:/usr/bin")),
        [
            "/home/x/.config/pnpm/rc",
            "/home/x/.npmrc",
            "/home/x/Library/Preferences/pnpm/rc",
            "/opt/node/etc/npmrc",
            "/usr/etc/npmrc",
        ],
        "the user's npm and pnpm files, and the global npm file beside each directory of \
         programs (npm's prefix holds Node.js)"
    );
    assert_eq!(
        configs(Some("/home/x"), Some("/xdg"), None),
        [
            "/home/x/.npmrc",
            "/home/x/Library/Preferences/pnpm/rc",
            "/xdg/pnpm/rc"
        ],
        "pnpm's below XDG_CONFIG_HOME when set"
    );
    assert_eq!(
        configs(None, None, Some("/")),
        Vec::<String>::new(),
        "no home, a root"
    );
    // Findings K4-2, K1-10, K11-5 and L2-n1 of the sixth deep review of visual block 2 (#34):
    // pnpm takes npm's prefix from the Node.js that runs, not from a shim's directory, and
    // reads an empty XDG_CONFIG_HOME as none.
    assert_eq!(
        configs_of(
            None,
            None,
            Some("/home/x/.shims/bin"),
            Some("/home/x/.tools/node/22.23.4/bin/node")
        ),
        [
            "/home/x/.shims/etc/npmrc",
            "/home/x/.tools/node/22.23.4/etc/npmrc"
        ],
        "a shim in PATH, and the Node.js it runs"
    );
    assert_eq!(
        configs_of(None, None, None, Some("/node")),
        Vec::<String>::new(),
        "a Node.js with no directory above its own"
    );
    assert_eq!(
        configs(Some("/home/x"), Some(""), None),
        [
            "/home/x/.config/pnpm/rc",
            "/home/x/.npmrc",
            "/home/x/Library/Preferences/pnpm/rc"
        ],
        "an empty XDG_CONFIG_HOME is none"
    );
}

#[test]
fn lists_the_cargo_configurations_outside_the_repository() {
    let root = Path::new("/a/b/repo");
    let configs = |cargo_home: Option<&str>, home: Option<&str>| -> Vec<String> {
        crate::cargo_config_candidates(
            root,
            cargo_home.map(OsString::from),
            home.map(OsString::from),
        )
        .iter()
        .map(|path| path.display().to_string())
        .collect()
    };
    let ancestors = [
        "/.cargo/config",
        "/.cargo/config.toml",
        "/a/.cargo/config",
        "/a/.cargo/config.toml",
        "/a/b/.cargo/config",
        "/a/b/.cargo/config.toml",
        "/a/b/repo/.cargo/config",
    ];
    let with = |home: &[&str]| -> Vec<String> {
        let mut all: Vec<String> = home
            .iter()
            .chain(&ancestors)
            .map(|path| (*path).to_owned())
            .collect();
        all.sort();
        all
    };
    assert_eq!(
        configs(Some("/c"), Some("/h")),
        with(&["/c/config", "/c/config.toml"]),
        "CARGO_HOME, and every directory from the root up, the repository's own file apart"
    );
    assert_eq!(
        configs(None, Some("/h")),
        with(&["/h/.cargo/config", "/h/.cargo/config.toml"]),
        "else the .cargo of the home directory"
    );
    assert_eq!(configs(None, None), with(&[]), "no home at all");
    assert_eq!(
        configs(Some("/a/.cargo"), None),
        with(&[]),
        "each file once"
    );

    let dir = scratch("cargo-configs");
    let repo = dir.join("repo");
    std::fs::create_dir_all(repo.join(".cargo")).expect("repository");
    std::fs::create_dir_all(dir.join(".cargo")).expect("above");
    for path in [
        dir.join(".cargo/config.toml"),
        repo.join(".cargo/config"),
        repo.join(".cargo/config.toml"),
    ] {
        std::fs::write(path, "").expect("configuration");
    }
    std::fs::create_dir_all(repo.join("x")).expect("a folder to walk out of");
    let environment = system(repo.join("x/..")).environment();
    let missing = system(dir.join("missing")).environment();
    assert_eq!(
        environment.os,
        std::env::consts::OS,
        "the operating system it runs on"
    );
    let canonical = std::fs::canonicalize(&dir).expect("canonical");
    let listed = |path: &str| {
        environment
            .cargo_configs
            .contains(&canonical.join(path).display().to_string())
    };
    assert!(listed(".cargo/config.toml"), "above: {environment:?}");
    assert!(
        listed("repo/.cargo/config"),
        "the other name: {environment:?}"
    );
    assert!(
        !listed("repo/.cargo/config.toml"),
        "its own: {environment:?}"
    );
    assert!(
        environment
            .variables
            .contains(&"CARGO_MANIFEST_DIR".to_owned()),
        "the names of the variables: {environment:?}"
    );
    assert!(
        missing
            .cargo_configs
            .contains(&dir.join(".cargo/config.toml").display().to_string()),
        "a root that cannot be resolved is walked up as it is: {missing:?}"
    );
}

#[test]
fn refuses_cargo_tools_at_other_versions() {
    let answers: Vec<Result<String, CommandFailure>> = crate::TOOLS
        .iter()
        .map(|tool| Ok(tool_answer(tool.program, tool.args.first().copied())))
        .collect();
    assert_eq!(
        required(&answers, "22.23.4", TOOLCHAIN, MANIFEST, &CLEAN),
        Ok(()),
        "the pinned versions"
    );
    let mut older = answers;
    older[6] = Ok("cargo-mutants 26.0.0\n".to_owned());
    older[7] = Ok("cargo-deny".to_owned());
    assert_eq!(
        required(&older, "22.23.4", TOOLCHAIN, MANIFEST, &CLEAN),
        found("the checks cannot run here", &[
            "cargo-mutants 26.0.0 is installed, the checks need cargo-mutants 27.1.0: \
             cargo install --locked cargo-mutants@27.1.0".to_owned(),
            "cargo-deny is installed, the checks need cargo-deny 0.20.2: cargo install --locked cargo-deny@0.20.2".to_owned(),
        ]),
        "another version, no version"
    );
}

#[test]
fn renders_install_hints_from_the_pins() {
    use crate::{Install, NIGHTLY_TOOLCHAIN, Need, PINNED_TOOLS, TOOLS};
    for pin in PINNED_TOOLS {
        let tool = TOOLS
            .iter()
            .find(|tool| tool.need == Need::Pinned(pin))
            .expect("every pinned tool is checked");
        assert_eq!(
            tool.install.to_string(),
            format!("cargo install --locked {}@{}", pin.0, pin.1),
            "{}: installed at the version the checks need",
            pin.0
        );
    }
    let nightly = NIGHTLY_TOOLCHAIN.trim_start_matches('+');
    for tool in TOOLS
        .iter()
        .filter(|tool| tool.args.contains(&NIGHTLY_TOOLCHAIN))
    {
        assert_eq!(tool.need, Need::Present, "any build of the pinned nightly");
        assert!(
            tool.install.to_string().contains(nightly),
            "{:?}: installs the pinned nightly",
            tool.args
        );
    }
    assert_eq!(
        Install::Nightly(&["a", "b"]).to_string(),
        format!("rustup toolchain install {nightly} --component a --component b"),
        "a toolchain with its components"
    );
    crate::tests::stops_at_a_refused_write(&Install::Nightly(&["a", "b"]));
    assert_eq!(
        Install::NightlyComponents(&["a", "b"]).to_string(),
        format!("rustup component add --toolchain {nightly} a b"),
        "components of the toolchain"
    );
    assert_eq!(
        Install::Node.to_string(),
        "install the Node.js release of .node-version (fnm, nvm and volta read it)",
        "Node.js from its pin"
    );
    assert_eq!(
        Install::Text("install git").to_string(),
        "install git",
        "what to do, in words"
    );
}

#[test]
fn reads_node_releases_alike_everywhere() {
    for (text, release) in [
        ("v22.18.0\n", Some((22, 18, 0))),
        ("22.23.4", Some((22, 23, 4))),
        ("v24.1.0", Some((24, 1, 0))),
        ("v22.18.0-nightly", None),
        ("v22.x", None),
        ("22.18", None),
        ("vv22.18.0", None),
        ("22.23.4.1", None),
    ] {
        assert_eq!(
            crate::node_release(text).map(|version| (version.major, version.minor, version.patch)),
            release,
            "{text:?}"
        );
        let answers: Vec<Result<String, CommandFailure>> = crate::TOOLS
            .iter()
            .map(|tool| {
                Ok(if tool.program == "node" {
                    text.to_owned()
                } else {
                    tool_answer(tool.program, tool.args.first().copied())
                })
            })
            .collect();
        assert_eq!(
            required(&answers, text, TOOLCHAIN, MANIFEST, &CLEAN).is_ok(),
            crate::workflow_gate(
                &[crate::WORKFLOW.to_owned()],
                QUALITY,
                crate::tests::WINDOWS,
                text
            )
            .is_ok(),
            "{text:?}: the same verdict from the preflight and the workflow gate"
        );
    }
}

#[test]
fn requires_the_exact_cargo_configuration() {
    assert_eq!(
        crate::cargo_config_gate(crate::CARGO_CONFIG),
        Ok(()),
        "the alias"
    );
    for config in [
        crate::CARGO_CONFIG.replace(" --locked", ""),
        format!(
            "{}[build]\nrustflags = [\"-A{}_{}\"]\n",
            crate::CARGO_CONFIG,
            "unsafe",
            "code"
        ),
    ] {
        assert_eq!(
            crate::cargo_config_gate(&config),
            Err(Failure {
                summary: ".cargo/config.toml differs from the configuration xtask expects (no \
                          build flag, a locked alias)"
                    .to_owned(),
                details: vec![
                    "expected:".to_owned(),
                    crate::CARGO_CONFIG.to_owned(),
                    "found:".to_owned(),
                    config.clone(),
                ],
                usage: false,
            }),
            "{config}"
        );
    }
}

/// The GPU workspace, as the check names it.
const GPU_WORKSPACE: crate::Checked =
    crate::Checked::Tested(crate::CargoWorkspace::Apart(crate::ApartWorkspace::Gpu));

/// The WGSL tools workspace, as the check names it.
const WGSL_WORKSPACE: crate::Checked =
    crate::Checked::Tested(crate::CargoWorkspace::Apart(crate::ApartWorkspace::Wgsl));

/// A root manifest holding the tables the GPU workspace's shares.
const ROOT_MANIFEST: &str = "[workspace]\n\n[workspace.package]\nversion = \"1.0.0\"\n\n[workspace.dependencies]\nx = 1\n\n[workspace.lints.rust]\nwarnings = \"deny\"\n\n[workspace.lints.rustdoc]\nbare_urls = \"deny\"\n\n[workspace.lints.clippy]\nall = \"deny\"\n\n[profile.dev]\ndebug = \"line-tables-only\"\n\n[profile.release]\nlto = true\n";

/// A GPU workspace's manifest the gate accepts against [`ROOT_MANIFEST`].
const GPU_MANIFEST_TEXT: &str = "# Why.\n[workspace]\nresolver = \"3\"\nmembers = [\".\"]\nexclude = [\"vendor\"]\n\n[workspace.package]\nversion = \"1.0.0\"\n\n[workspace.lints.rust]\nwarnings = \"deny\"\n\n[workspace.lints.rustdoc]\nbare_urls = \"deny\"\n\n[workspace.lints.clippy]\nall = \"deny\"\n\n[profile.dev]\ndebug = \"line-tables-only\"\n\n[package]\nname = \"g\"\n\n[dependencies]\nwgpu = \"1\"\n\n[dev-dependencies]\n\n[lints]\nworkspace = true\n\n[patch.crates-io]\n# Why.\nwgpu-hal = { path = \"vendor/wgpu-hal\" }\n";

#[test]
fn requires_the_gpu_workspace_to_share_the_roots_development_profile() {
    // The span the gate compares named, from the lints up to the release profile: a development
    // profile apart is no difference in `[workspace.lints.rust]` (finding C4b-62 of the fourth deep
    // review of the WGSL proof suite).
    let lints = "crates/visual-gpu/Cargo.toml does not hold exactly the root's Cargo.toml from \
                 [workspace.lints.rust] up to, not including, [profile.release]";
    for (edited, what) in [
        (
            GPU_MANIFEST_TEXT.replace("line-tables-only", "full"),
            "another debug information in the development profile",
        ),
        (
            GPU_MANIFEST_TEXT.replace(
                "debug = \"line-tables-only\"\n",
                "debug = \"line-tables-only\"\nopt-level = 1\n",
            ),
            "a setting added to the development profile",
        ),
    ] {
        assert_eq!(
            crate::apart_manifest_gate(ROOT_MANIFEST, GPU_WORKSPACE, &edited),
            crate::steps::verdict(
                "the GPU workspace shares the root's package fields and lints",
                vec![lints.to_owned()],
            ),
            "{what}"
        );
    }
}

#[test]
fn requires_the_gpu_workspace_to_share_the_roots_settings() {
    let (root, gpu) = (ROOT_MANIFEST, GPU_MANIFEST_TEXT);
    let gate = |text: &str| crate::apart_manifest_gate(root, GPU_WORKSPACE, text);
    let refused = |problems: &[&str]| {
        crate::steps::verdict(
            "the GPU workspace shares the root's package fields and lints",
            problems.iter().map(|&problem| problem.to_owned()).collect(),
        )
    };
    assert_eq!(
        gate(gpu),
        Ok(()),
        "both tables held, and nothing else but its package and dependencies"
    );
    assert_eq!(
        gate(&gpu.replace("wgpu = \"1\"", "wgpu = \"2\"\nbytes = \"1\"")),
        Ok(()),
        "its own dependencies, which Dependabot updates"
    );
    let package = "crates/visual-gpu/Cargo.toml does not hold exactly the root's Cargo.toml from [workspace.package] up to, not including, [workspace.dependencies]";
    let lints = "crates/visual-gpu/Cargo.toml does not hold exactly the root's Cargo.toml from [workspace.lints.rust] up to, not including, [profile.release]";
    let sections = "crates/visual-gpu/Cargo.toml holds other sections than [workspace], \
                    [workspace.package], [workspace.lints.rust], [workspace.lints.rustdoc], \
                    [workspace.lints.clippy], [profile.dev], [package], [dependencies], \
                    [dev-dependencies], [lints], [patch.crates-io], in that order";
    let workspace = "crates/visual-gpu/Cargo.toml: its [workspace] table is not exactly \
                     `resolver = \"3\"`, `members = [\".\"]` and `exclude = [\"vendor\"]`";
    let own_lints =
        "crates/visual-gpu/Cargo.toml: its [lints] table is not exactly `workspace = true`";
    let patch = "crates/visual-gpu/Cargo.toml: its [patch.crates-io] table is not exactly one \
                 line for each vendored copy: wgpu-hal = { path = \"vendor/wgpu-hal\" }";
    for (edited, problems, what) in [
        (
            gpu.replace("1.0.0", "1.0.1"),
            vec![package],
            "another version",
        ),
        (gpu.replace("deny", "warn"), vec![lints], "another lint"),
        (
            gpu.replace(
                "all = \"deny\"\n\n[profile.dev]",
                "all = \"deny\"\n\nfloat_cmp = \"allow\"\n[profile.dev]",
            ),
            vec![lints],
            "a lint after the root's table, before the profile",
        ),
        (
            format!("{gpu}\n[profile.test]\nopt-level = 3\n"),
            // Its body read as the patch's too.
            vec![sections, patch],
            "a profile",
        ),
        (
            format!("{gpu}\n[patch.crates-io]\nwgpu = {{ path = \"../w\" }}\n"),
            // Its body read as the first patch's too.
            vec![sections, patch],
            "a second patch",
        ),
        (
            format!("{gpu}\n  [profile.dev]\ndebug = false\n"),
            // Its body read as the patch's too.
            vec![sections, patch],
            "an indented header",
        ),
        (
            gpu.replace("members = [\".\"]", "members = [\".\", \"x\"]"),
            vec![workspace],
            "another member",
        ),
        (
            gpu.replace(
                "workspace = true\n",
                "workspace = true\nrust.unsafe_code = \"allow\"\n",
            ),
            vec![own_lints],
            "a lint of its own",
        ),
    ] {
        assert_eq!(gate(&edited), refused(&problems), "{what}");
    }
    assert_eq!(
        crate::apart_manifest_gate(
            &root.replace("[profile.release]", "[profile.bench]"),
            GPU_WORKSPACE,
            gpu
        ),
        refused(&["Cargo.toml has no [workspace.lints.rust] table followed by [profile.release]"]),
        "a root without the table's end"
    );
    assert_eq!(
        crate::apart_manifest_gate("", GPU_WORKSPACE, gpu),
        refused(&[
            "Cargo.toml has no [workspace.package] table followed by [workspace.dependencies]",
            "Cargo.toml has no [workspace.lints.rust] table followed by [profile.release]",
        ]),
        "a root without either table"
    );
    assert_eq!(crate::GPU_MANIFEST, "crates/visual-gpu/Cargo.toml");
}

#[test]
fn refuses_a_source_left_mutated_by_a_stopped_run() {
    use crate::preflight::{
        MUTANT_MARKER, mutant_left_gate, mutant_search_command, mutant_search_in,
    };
    assert_eq!(
        MUTANT_MARKER, "/* ~ changed by cargo-mutants ~ */",
        "the marker of the pinned cargo-mutants, after every span it mutates"
    );
    assert_eq!(
        mutant_search_command().line(),
        "grep -rnF --include=*.rs --exclude-dir=target -e /* ~ changed by cargo-mutants ~ */ -- \
         crates/visual-gpu",
        "the GPU workspace's Rust files on disk, tracked or not, its build apart: the one \
         workspace mutated in place"
    );
    assert_eq!(
        mutant_search_in(&["crates/visual-gpu", "tooling/wgsl"]).line(),
        "grep -rnF --include=*.rs --exclude-dir=target -e /* ~ changed by cargo-mutants ~ */ -- \
         crates/visual-gpu tooling/wgsl",
        "every workspace mutated in place, were another one"
    );
    // As grep names a line holding it: `<file>:<line>:<text>`.
    let found = format!("crates/visual-gpu/src/band.rs:2:    0 {MUTANT_MARKER}\n");
    assert_eq!(
        mutant_left_gate(&found),
        failed(format!(
            "a mutant left in place by a stopped mutation run (each file named restores from \
             the index, which keeps what you staged, by the hint after it): {}",
            restore(
                "crates/visual-gpu/src/band.rs:2",
                "crates/visual-gpu/src/band.rs"
            )
        )),
        "the file and the line named, with how to restore it"
    );
    assert_eq!(
        mutant_left_gate(&format!(
            "{found}crates/visual-gpu/tests/a.rs:5:{MUTANT_MARKER}: a colon\nodd\n"
        ))
        .map_err(|failure| failure.details),
        Err(vec![
            restore(
                "crates/visual-gpu/src/band.rs:2",
                "crates/visual-gpu/src/band.rs"
            ),
            restore(
                "crates/visual-gpu/tests/a.rs:5",
                "crates/visual-gpu/tests/a.rs"
            ),
            "odd holds cargo-mutants' marker".to_owned(),
        ]),
        "every line named, a line grep would never write named whole, with no hint"
    );
    assert_eq!(
        mutant_left_gate(&format!("crates/visual-gpu/it's.rs:1:{MUTANT_MARKER}\n"))
            .map_err(|failure| failure.summary),
        Err(format!(
            "a mutant left in place by a stopped mutation run (each file named restores from \
             the index, which keeps what you staged, by the hint after it): {}",
            restore(
                "crates/visual-gpu/it's.rs:1",
                r"crates/visual-gpu/it'\''s.rs"
            )
        )),
        "a quote in the path escaped for the shell"
    );
    assert_eq!(mutant_left_gate(""), Ok(()), "none found");
    assert_eq!(mutant_left_gate("\n  \n"), Ok(()), "blank lines name none");
}

#[test]
fn refuses_keys_before_the_gpu_manifests_first_table() {
    let refused = Err(Failure::from(
        "the GPU workspace shares the root's package fields and lints: \
         crates/visual-gpu/Cargo.toml holds more than comments and blank lines before its \
         first table, [workspace]"
            .to_owned(),
    ));
    for (opening, what) in [
        (
            "patch.crates-io.wgpu = { path = \"../w\" }\n",
            "a top-level dotted key patching a dependency",
        ),
        (
            "\n# Why.\nprofile.test.overflow-checks = false\n\n",
            "a top-level dotted key setting a profile, below a comment",
        ),
    ] {
        assert_eq!(
            crate::apart_manifest_gate(
                ROOT_MANIFEST,
                GPU_WORKSPACE,
                &format!("{opening}{GPU_MANIFEST_TEXT}")
            ),
            refused,
            "{what}"
        );
    }
    assert_eq!(
        crate::apart_manifest_gate(
            ROOT_MANIFEST,
            GPU_WORKSPACE,
            &format!("  # Indented.\n\n{GPU_MANIFEST_TEXT}")
        ),
        Ok(()),
        "comments and blank lines only"
    );
}

#[test]
fn refuses_every_name_of_the_gpu_families() {
    // #34 step 9, after its deep review: every variable of the GPU drivers' families, named here
    // and never read from the tables, so that a row misspelled or dropped fails; and a member
    // no release has yet, so that the refusal is held to the family, not to a list.
    for name in [
        "VK_LOADER_DRIVERS_SELECT",
        "VK_LOADER_DEVICE_SELECT",
        "VK_LOADER_DISABLE_SELECT",
        "VK_LOADER_DEVICE_ID_FILTER",
        "VK_INSTANCE_LAYERS",
        "VK_LAYER_PATH",
        "VK_ADD_LAYER_PATH",
        "VK_ADD_DRIVER_FILES",
        "VK_LAYER_PATHS",
        "VK_FUTURE_SWITCH",
        "MESA_VK_DEVICE_SELECT",
        "MESA_VK_VERSION_OVERRIDE",
        "MESA_FUTURE_SWITCH",
        "LP_NUM_THREADS",
        "LP_NATIVE_VECTOR_WIDTH",
        "LP_FUTURE_SWITCH",
        "GALLIVM_PERF",
        "GALLIVM_FUTURE_SWITCH",
        "GALLIUM_OVERRIDE_CPU_CAPS",
        "GALLIUM_FUTURE_SWITCH",
        "LVP_POISON_MEMORY",
        "LVP_FUTURE_SWITCH",
        "NIR_SKIP",
        "NIR_FUTURE_SWITCH",
        "DRI_PRIME",
        "DRI_FUTURE_SWITCH",
        "DRIRC_CONFIGDIR",
        "DRIRC_FUTURE_SWITCH",
        "MTL_SHADER_VALIDATION",
        "MTL_DEBUG_LAYER",
        "MTL_FUTURE_SWITCH",
        "METAL_DEVICE_WRAPPER_TYPE",
        "METAL_FUTURE_SWITCH",
        "NODEVICE_SELECT",
        "RADV_PERFTEST",
        "RADV_DEBUG",
        "RADV_FUTURE_SWITCH",
        "ACO_DEBUG",
        "ACO_FUTURE_SWITCH",
        "ANV_QUEUE_OVERRIDE",
        "ANV_FUTURE_SWITCH",
        "INTEL_DEBUG",
        "INTEL_FUTURE_SWITCH",
        "TU_DEBUG",
        "TU_FUTURE_SWITCH",
        "VN_DEBUG",
        "VN_FUTURE_SWITCH",
        "NVK_DEBUG",
        "NVK_FUTURE_SWITCH",
        "PVR_DEBUG",
        "PVR_FUTURE_SWITCH",
        "V3DV_DEBUG",
        "V3DV_FUTURE_SWITCH",
        "PANVK_DEBUG",
        "PANVK_FUTURE_SWITCH",
        "ZINK_DEBUG",
        "ZINK_FUTURE_SWITCH",
        "AMD_VULKAN_ICD",
        "AMD_DEBUG",
        "AMD_FUTURE_SWITCH",
        "__NV_PRIME_RENDER_OFFLOAD",
        "__NV_FUTURE_SWITCH",
        "__VK_LAYER_NV_optimus",
        "__VK_FUTURE_SWITCH",
        "__GL_SYNC_TO_VBLANK",
        "__GL_FUTURE_SWITCH",
        "__GLX_VENDOR_LIBRARY_NAME",
        "__GLX_FUTURE_SWITCH",
        "LD_PRELOAD",
        "LD_AUDIT",
        "LD_BIND_NOW",
        "LD_FUTURE_SWITCH",
        "DYLD_INSERT_LIBRARIES",
        "DYLD_LIBRARY_PATH",
        "DYLD_FRAMEWORK_PATH",
        "DYLD_FALLBACK_FRAMEWORK_PATH",
        "DYLD_IMAGE_SUFFIX",
        "DYLD_VERSIONED_LIBRARY_PATH",
        "DYLD_VERSIONED_FRAMEWORK_PATH",
        "DYLD_FUTURE_SWITCH",
        "GLIBC_TUNABLES",
    ] {
        assert!(crate::refused_variable(name), "{name}");
    }
}

#[test]
fn accepts_the_reviewed_gpu_exceptions_and_what_cargo_sets() {
    // The two names of the machine's one driver and the loader's log, reviewed; their near
    // names stay refused, so that an exception is one name, never a prefix.
    for name in ["VK_DRIVER_FILES", "VK_ICD_FILENAMES", "VK_LOADER_DEBUG"] {
        assert!(!crate::refused_variable(name), "{name}");
    }
    for name in [
        "VK_DRIVER_FILESX",
        "VK_ICD_FILENAMESX",
        "VK_LOADER_DEBUGX",
        "VK_LOADER_DEBU",
    ] {
        assert!(crate::refused_variable(name), "{name}");
    }
    // The library path cargo sets for every program it runs (measured in a program cargo
    // runs), accepted by name, its value checked (`foreign_library_dirs`): refusing it would
    // refuse every machine. Its near names stay refused.
    for name in ["LD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH"] {
        assert!(!crate::refused_variable(name), "{name}");
    }
    for name in [
        "LD_LIBRARY_PATHX",
        "LD_LIBRARY_PAT",
        "DYLD_FALLBACK_LIBRARY_PATHX",
    ] {
        assert!(crate::refused_variable(name), "{name}");
    }
    // Names that only look alike.
    for name in [
        "XVK_INSTANCE_LAYERS",
        "VKX",
        "VK",
        "lp_num_threads",
        "LP",
        "ALP_X",
        "GALLIVM",
        "METALS",
        "XLD_PRELOAD",
        "LD",
        "DYLD",
        "ld_preload",
        "GLIBC_TUNABLESX",
        "radv_perftest",
        "RADV",
        "AMD",
        "_NV_X",
        "__GLXX",
    ] {
        assert!(!crate::refused_variable(name), "{name}");
    }
}

#[test]
fn every_refusal_description_is_named_and_distinct() {
    // Each row of every table of refusals and exceptions says what its own variable changes:
    // no empty text, and no text two rows share (a reader could not tell them apart).
    let tables: [(&str, Vec<&str>); 9] = [
        (
            "tool variables",
            crate::REFUSED_TOOL_VARIABLES
                .iter()
                .map(|(_, _, what)| *what)
                .collect(),
        ),
        (
            "tool prefixes",
            crate::REFUSED_TOOL_PREFIXES
                .iter()
                .map(|(_, _, what)| *what)
                .collect(),
        ),
        (
            "gpu prefixes",
            crate::REFUSED_GPU_PREFIXES
                .iter()
                .map(|(_, what)| *what)
                .collect(),
        ),
        (
            "gpu variables",
            crate::REFUSED_GPU_VARIABLES
                .iter()
                .map(|(_, what)| *what)
                .collect(),
        ),
        (
            "gpu exceptions",
            super::GPU_VARIABLE_EXCEPTIONS
                .iter()
                .map(|(_, why)| *why)
                .collect(),
        ),
        (
            "loader prefixes",
            crate::REFUSED_LOADER_PREFIXES
                .iter()
                .map(|(_, what)| *what)
                .collect(),
        ),
        (
            "loader variables",
            crate::REFUSED_LOADER_VARIABLES
                .iter()
                .map(|(_, what)| *what)
                .collect(),
        ),
        (
            "runtime variables",
            crate::REFUSED_RUNTIME_VARIABLES
                .iter()
                .map(|(_, _, what)| *what)
                .collect(),
        ),
        (
            "runtime prefixes",
            crate::REFUSED_RUNTIME_PREFIXES
                .iter()
                .map(|(_, _, what)| *what)
                .collect(),
        ),
    ];
    for (table, texts) in tables {
        let mut seen = alloc::collections::BTreeSet::new();
        for text in texts {
            assert!(!text.trim().is_empty(), "{table}: an empty text");
            assert!(seen.insert(text), "{table}: {text:?} twice");
        }
    }
}

#[test]
fn says_what_each_gpu_and_loader_variable_changes() {
    let answers: Vec<Result<String, CommandFailure>> = crate::TOOLS
        .iter()
        .map(|tool| Ok(tool_answer(tool.program, tool.args.first().copied())))
        .collect();
    let environment = crate::Environment {
        os: "linux",
        variables: vec![
            "VK_ADD_DRIVER_FILES".to_owned(),
            "MESA_VK_VERSION_OVERRIDE".to_owned(),
            "LP_NATIVE_VECTOR_WIDTH".to_owned(),
            "NODEVICE_SELECT".to_owned(),
            "LD_PRELOAD".to_owned(),
            "VK_DRIVER_FILES".to_owned(),
        ],
        cargo_configs: Vec::new(),
        node_configs: Vec::new(),
        vulkan_searched: None,
        vulkan_overrides: Vec::new(),
        foreign_library_dirs: Vec::new(),
    };
    assert_eq!(
        required(&answers, "22.23.4", TOOLCHAIN, MANIFEST, &environment),
        found(
            "the checks cannot run here",
            &[
                "VK_ADD_DRIVER_FILES is set, which changes the GPU driver the tests of the \
                 workspaces apart run on or how it runs (the Vulkan loader's drivers, devices and \
                 layers): unset it"
                    .to_owned(),
                "MESA_VK_VERSION_OVERRIDE is set, which changes the GPU driver the tests of the \
                 workspaces apart run on or how it runs (Mesa's drivers and their settings): \
                 unset it"
                    .to_owned(),
                "LP_NATIVE_VECTOR_WIDTH is set, which changes the GPU driver the tests of the \
                 workspaces apart run on or how it runs (the settings of llvmpipe, Mesa's \
                 software renderer): unset it"
                    .to_owned(),
                "NODEVICE_SELECT is set, which changes the GPU driver the tests of the workspaces \
                 apart run on or how it runs (whether Mesa's device selection layer runs): unset \
                 it"
                .to_owned(),
                "LD_PRELOAD is set, which changes the code every program of the checks loads (the \
                 preloads, library paths and settings of the GNU dynamic linker): unset it"
                    .to_owned(),
            ]
        ),
        "each refused, with what it changes; the driver's manifest variable read, not refused"
    );
    // Every row renders its own reason, in the sentence of its kind.
    for (prefix, what) in crate::REFUSED_GPU_PREFIXES {
        let name = format!("{prefix}ANY");
        assert_eq!(
            super::refusal(&name),
            format!(
                "{name} is set, which changes the GPU driver the tests of the workspaces apart run \
                 on or how it runs ({what}): unset it"
            )
        );
    }
    for (name, what) in crate::REFUSED_GPU_VARIABLES {
        assert!(
            super::refusal(name).ends_with(&format!("or how it runs ({what}): unset it")),
            "{name}"
        );
    }
    for (prefix, what) in crate::REFUSED_LOADER_PREFIXES {
        let name = format!("{prefix}ANY");
        assert_eq!(
            super::refusal(&name),
            format!(
                "{name} is set, which changes the code every program of the checks loads ({what}): unset it"
            )
        );
    }
    for (name, what) in crate::REFUSED_LOADER_VARIABLES {
        assert_eq!(
            super::refusal(name),
            format!(
                "{name} is set, which changes the code every program of the checks loads ({what}): unset it"
            )
        );
    }
}

#[test]
fn tells_the_variables_of_a_runtime_from_their_neighbors() {
    // The names `refuses_what_changes_how_a_runtime_runs_the_checks` refuses, in each case
    // they are read in, and the neighbors of each, which no runtime reads.
    for name in [
        "NODE_OPTIONS",
        "NODE_ENV",
        "NODE_PATH",
        "NODE_PRESERVE_SYMLINKS",
        "PREFIX",
        "DESTDIR",
        "npm_config_registry",
        "NPM_CONFIG_NODE_LINKER",
        "pnpm_config_store_dir",
        "PNPM_CONFIG_x",
        "WGPU_BACKEND",
        "WGPU_ADAPTER_NAME",
        "wgpu_power_pref",
    ] {
        assert!(crate::refused_variable(name), "{name}");
    }
    for name in [
        "XNODE_OPTIONS",
        "node_options",
        "prefix",
        "PREFIXES",
        "XDESTDIR",
        "npm_config",
        "xnpm_config_a",
        "PNPM_HOME",
        "WGPU",
        "XWGPU_BACKEND",
    ] {
        assert!(!crate::refused_variable(name), "{name}");
    }
}

#[test]
fn refuses_what_changes_how_a_runtime_runs_the_checks() {
    // Node.js's options reach every TypeScript check and the processes its tests spawn: a
    // preload or an inspector would change a run from outside the repository. Findings
    // F1-1, F11-3 and F17-3 of the fourth deep review of visual block 2 (#34), as the
    // maintainer decided: so do Node.js's mode and module paths, and every setting npm and
    // pnpm read from a variable, in any case.
    let answers: Vec<Result<String, CommandFailure>> = crate::TOOLS
        .iter()
        .map(|tool| Ok(tool_answer(tool.program, tool.args.first().copied())))
        .collect();
    let environment = crate::Environment {
        os: "linux",
        variables: vec![
            "NODE_OPTIONS".to_owned(),
            "NODE_ENV".to_owned(),
            "NODE_EXTRA_CA_CERTS".to_owned(),
            "PREFIX".to_owned(),
            "npm_config_registry".to_owned(),
            "WGPU_BACKEND".to_owned(),
            "RUSTFLAGS".to_owned(),
        ],
        cargo_configs: Vec::new(),
        node_configs: vec!["/home/x/.npmrc".to_owned()],
        vulkan_searched: None,
        vulkan_overrides: Vec::new(),
        foreign_library_dirs: Vec::new(),
    };
    assert_eq!(
        required(&answers, "22.23.4", TOOLCHAIN, MANIFEST, &environment),
        found(
            "the checks cannot run here",
            &[
                "NODE_OPTIONS is set, which changes how Node.js runs the TypeScript checks and \
                 the processes their tests start (a preloaded module, an inspector, another \
                 flag): unset it"
                    .to_owned(),
                "NODE_ENV is set, which changes how Node.js runs the TypeScript checks and the \
                 processes their tests start (the mode tools and packages pick, production or \
                 development): unset it"
                    .to_owned(),
                "NODE_EXTRA_CA_CERTS is set, which changes how Node.js runs the TypeScript checks \
                 and the processes their tests start (one of its settings, refused unless \
                 reviewed in NODE_VARIABLE_EXCEPTIONS): unset it"
                    .to_owned(),
                "PREFIX is set, which changes how npm runs the TypeScript checks and the \
                 processes their tests start (the prefix below which its global configuration \
                 file is): unset it"
                    .to_owned(),
                "npm_config_registry is set, which changes how npm runs the TypeScript checks \
                 and the processes their tests start (a setting of every npm and pnpm command, \
                 read in any case): unset it"
                    .to_owned(),
                "WGPU_BACKEND is set, which changes the GPU the tests of the workspaces apart \
                 open through wgpu (the graphics APIs, the adapter and the backend options a GPU \
                 test opens): unset it"
                    .to_owned(),
                "RUSTFLAGS is set, which changes what cargo builds or how it lints: unset it"
                    .to_owned(),
                "/home/x/.npmrc may configure every npm or pnpm command here (each file npm or \
                 pnpm could read is refused): move it away (the configuration of the repository \
                 is pnpm-workspace.yaml)"
                    .to_owned(),
            ]
        )
    );
    let mut fake = passing();
    fake.environment.variables = vec!["NODE_OPTIONS".to_owned()];
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut fake, &mut Vec::new()),
        failed(
            "Tools and platform: the checks cannot run here: NODE_OPTIONS is set, which changes \
             how Node.js runs the TypeScript checks and the processes their tests start (a \
             preloaded module, an inspector, another flag): unset it"
        ),
        "the check reads the environment of its runner"
    );
}

#[test]
fn refuses_the_standard_librarys_stack_variable() {
    // Rust's standard library sizes every thread spawned without a size from it, libtest's test
    // threads included: set, it hides an overflow CI sees or makes one CI does not (finding C4b-34
    // of the fourth deep review of the WGSL proof suite). Its neighbors, the width variable and a
    // name cut short, stay accepted.
    assert_eq!(
        ["RUST_MIN_STACK", "RUST_TEST_THREADS", "RUST_MIN"].map(crate::refused_variable),
        [true, false, false]
    );
    let mut fake = passing();
    fake.environment.variables = vec!["RUST_MIN_STACK".to_owned()];
    assert_eq!(
        run_steps(&check_steps(CHANGES_MODE), &mut fake, &mut Vec::new()),
        failed(
            "Tools and platform: the checks cannot run here: RUST_MIN_STACK is set, which \
             changes how Rust's standard library runs the Rust tests and the programs they \
             start (the stack of every thread spawned without a size, libtest's test threads \
             included): unset it"
        ),
        "the check reads the environment of its runner"
    );
}

#[test]
fn reads_the_families_of_the_checks_other_tools_by_name() {
    // Each family's members refused, and the names beside them (a prefix cut short, another
    // case, another tool's, a width variable) accepted.
    for name in [
        "CARGO_MUTANTS_JOBS",
        "CARGO_MUTANTS_MINIMUM_TEST_TIMEOUT",
        "CARGO_MUTANTS_OUTPUT",
        "MIRIFLAGS",
        "MIRI_SYSROOT",
        "CARGO_LLVM_COV_TARGET_DIR",
        "LLVM_COV",
        "LLVM_COV_FLAGS",
        "LLVM_PROFDATA",
        "LLVM_PROFDATA_FLAGS",
        "LLVM_PROFILE_FILE",
        "LLVM_PROFILE_FILE_NAME",
        "CARGO_LLVM_PROFDATA_FLAGS",
        "PWDEBUG",
        "PWDEBUGIMPL",
        "PWDEBUGGER_X",
        "PW_TEST_REUSE_CONTEXT",
        "PW_TEST_CONNECT_WS_ENDPOINT",
        "PWTEST_HEADED_FOR_TEST",
        "PLAYWRIGHT_BROWSERS_PATH",
        "VITEST_MODULE_DIRECTORIES",
        "VITEST_VM_POOL",
        "SELENIUM_REMOTE_URL",
        "SELENIUM_REMOTE_CAPABILITIES",
        "SELENIUM_REMOTE_HEADERS",
        "WK_DISABLE_FRAME_SESSIONS",
        "UPDATE_SNAPSHOT",
    ] {
        assert!(crate::refused_variable(name), "{name}");
    }
    for name in [
        "CARGO_MUTANTS",
        "MIRI",
        "XMIRIFLAGS",
        "miriflags",
        "XLLVM_COV",
        "PLAYWRIGHT",
        "pwdebug",
        "PWD",
        "PW",
        "PWTEST",
        "pw_test_reuse_context",
        "LLVM_PROFILE",
        "CARGO_LLVM",
        "VITEST",
        "XVITEST_MODE",
        "VITEST_MAX_WORKERS",
        "SELENIUM_REMOTE",
        "SELENIUM_URL",
        "WK_DISABLE_FRAME_SESSION",
        "UPDATE_SNAPSHOTS",
        "XUPDATE_SNAPSHOT",
    ] {
        assert!(!crate::refused_variable(name), "{name}");
    }
}

#[test]
fn refuses_the_settings_of_the_checks_other_tools() {
    // Finding B36 of the fifth catch-up review (xtask and CI) and C58 of the sixth (apps and
    // tooling), and their light review: the preflight let through what changes how
    // cargo-mutants, Miri, cargo-llvm-cov, Playwright and Vitest run their part of the
    // checks, each tool's family read from its installed release.
    let answers: Vec<Result<String, CommandFailure>> = crate::TOOLS
        .iter()
        .map(|tool| Ok(tool_answer(tool.program, tool.args.first().copied())))
        .collect();
    let environment = crate::Environment {
        variables: vec![
            "CARGO_MUTANTS_JOBS".to_owned(),
            "MIRIFLAGS".to_owned(),
            "MIRI_SYSROOT".to_owned(),
            "CARGO_LLVM_COV_TARGET_DIR".to_owned(),
            "LLVM_COV".to_owned(),
            "LLVM_PROFDATA_FLAGS".to_owned(),
            "PWDEBUG".to_owned(),
            "PLAYWRIGHT_BROWSERS_PATH".to_owned(),
            "LLVM_PROFILE_FILE_NAME".to_owned(),
            "CARGO_LLVM_PROFDATA_FLAGS".to_owned(),
            "PW_TEST_REUSE_CONTEXT".to_owned(),
            "PWTEST_HEADED_FOR_TEST".to_owned(),
            "VITEST_MODULE_DIRECTORIES".to_owned(),
            "SELENIUM_REMOTE_URL".to_owned(),
            "WK_DISABLE_FRAME_SESSIONS".to_owned(),
            "UPDATE_SNAPSHOT".to_owned(),
        ],
        ..CLEAN
    };
    assert_eq!(
        preflight_gate(
            &mut in_order(&answers),
            "22.23.4",
            TOOLCHAIN,
            MANIFEST,
            &environment,
            &crate::Preflight::every(),
            crate::MutationRun::Absent
        ),
        found(
            "the checks cannot run here",
            &[
                "CARGO_MUTANTS_JOBS is set, which changes how cargo-mutants runs its part of the \
                 checks (its options read from variables: its jobs, its timeouts, where it \
                 writes its results): unset it"
                    .to_owned(),
                "MIRIFLAGS is set, which changes how Miri runs its part of the checks (the flags \
                 of every program it runs, which can turn its checks off): unset it"
                    .to_owned(),
                "MIRI_SYSROOT is set, which changes how Miri runs its part of the checks (its \
                 sysroot, the library source it builds and its other settings): unset it"
                    .to_owned(),
                "CARGO_LLVM_COV_TARGET_DIR is set, which changes how cargo-llvm-cov runs its \
                 part of the checks (its own settings, its target directory and its flags among \
                 them): unset it"
                    .to_owned(),
                "LLVM_COV is set, which changes how cargo-llvm-cov runs its part of the checks \
                 (the llvm-cov program that reports the coverage, and its flags): unset it"
                    .to_owned(),
                "LLVM_PROFDATA_FLAGS is set, which changes how cargo-llvm-cov runs its part of \
                 the checks (the llvm-profdata program that merges the profiles, and its \
                 flags): unset it"
                    .to_owned(),
                "PWDEBUG is set, which changes how Playwright runs its part of the checks (its \
                 inspector, which runs the browsers headed and pauses each test): unset it"
                    .to_owned(),
                "PLAYWRIGHT_BROWSERS_PATH is set, which changes how Playwright runs its part of \
                 the checks (its settings: the browsers it runs and where it finds them, its \
                 reports): unset it"
                    .to_owned(),
                "LLVM_PROFILE_FILE_NAME is set, which changes how cargo-llvm-cov runs its part \
                 of the checks (where the instrumented programs write their profiles, which a \
                 pattern of its own can make them overwrite): unset it"
                    .to_owned(),
                "CARGO_LLVM_PROFDATA_FLAGS is set, which changes how cargo-llvm-cov runs its \
                 part of the checks (its own settings, its target directory and its flags among \
                 them): unset it"
                    .to_owned(),
                "PW_TEST_REUSE_CONTEXT is set, which changes how Playwright runs its part of the \
                 checks (its runner's settings: tests sharing a browser context, a remote \
                 browser, a transform of the sources): unset it"
                    .to_owned(),
                "PWTEST_HEADED_FOR_TEST is set, which changes how Playwright runs its part of \
                 the checks (its own tests' settings, read by the runner too: headed browsers \
                 among them): unset it"
                    .to_owned(),
                "VITEST_MODULE_DIRECTORIES is set, which changes how Vitest runs its part of the \
                 checks (its settings: how modules resolve, its pool, its mode; its workers, a \
                 width variable, apart): unset it"
                    .to_owned(),
                "SELENIUM_REMOTE_URL is set, which changes how Playwright runs its part of the \
                 checks (a remote Selenium hub its Chromium launches go to, with that hub's \
                 capabilities and headers): unset it"
                    .to_owned(),
                "WK_DISABLE_FRAME_SESSIONS is set, which changes how Playwright runs its part of \
                 the checks (how it drives the frames of macOS 14's WebKit): unset it"
                    .to_owned(),
                "UPDATE_SNAPSHOT is set, which changes how Vitest runs its part of the checks \
                 (whether it rewrites the snapshots a test compares with, which makes a failing \
                 comparison pass): unset it"
                    .to_owned(),
            ]
        )
    );
}

#[test]
fn escapes_a_refused_name_it_quotes() {
    // A name from the environment may hold any byte but `=` and NUL: a line break or a
    // terminal's escape is shown escaped, so that it can neither forge a line nor drive the
    // terminal.
    assert_eq!(
        super::refusal("PW_A\nB\u{1b}[2J"),
        "PW_A\\u{a}B\\u{1b}[2J is set, which changes how Playwright runs its part of the \
         checks (its runner's settings: tests sharing a browser context, a remote browser, a \
         transform of the sources): unset it"
    );
}

#[test]
fn refuses_a_shared_target_to_a_command_that_starts_cargo_mutants_alone() {
    // An inherited `CARGO_TARGET_DIR` made the jobs of `cargo xtask mutants` build into one
    // target, and a corpus run reported a caught mutant missed.
    let answers: Vec<Result<String, CommandFailure>> = crate::TOOLS
        .iter()
        .map(|tool| Ok(tool_answer(tool.program, tool.args.first().copied())))
        .collect();
    let gate = |variables: &[&str], mutation| {
        preflight_gate(
            &mut in_order(&answers),
            "22.23.4",
            TOOLCHAIN,
            MANIFEST,
            &crate::Environment {
                variables: variables.iter().map(|name| (*name).to_owned()).collect(),
                ..CLEAN
            },
            &crate::Preflight::every(),
            mutation,
        )
    };
    assert_eq!(
        gate(&["CARGO_TARGET_DIR"], crate::MutationRun::Starts),
        found(
            "the checks cannot run here",
            &["CARGO_TARGET_DIR is set, which makes the jobs of cargo-mutants, each in its own copy \
             of the tree, build into one shared target, so that a job can test another job's \
             build and report a mutant missed or caught wrongly: unset it"
                .to_owned()]
        ),
        "a mutation run"
    );
    assert_eq!(
        gate(&["CARGO_TARGET_DIR"], crate::MutationRun::Absent),
        Ok(()),
        "any other command: it only moves the build"
    );
    assert_eq!(
        gate(&["CARGO_TARGETDIR"], crate::MutationRun::Starts),
        Ok(()),
        "another name"
    );
}

#[test]
fn accepts_the_width_variables_but_those_of_a_refused_variable_prefix() {
    // Decided 2026-12-10 (B4 of the fifth catch-up review, xtask and CI, and its fix plan's
    // X1 in the sixth, apps and tooling): a run may set its own test threads, which change
    // how many tests run at once, never what they check; those of a family the preflight
    // refuses (Cargo's build settings, nextest's) stay refused with it, and Vitest's workers
    // are accepted out of its refused family.
    let verdicts = [
        ("CARGO_BUILD_JOBS", true),
        ("RUST_TEST_THREADS", false),
        ("NEXTEST_TEST_THREADS", true),
        ("VITEST_MAX_WORKERS", false),
    ];
    assert_eq!(
        verdicts.map(|(name, _)| name),
        crate::WIDTH_VARIABLES,
        "every width variable, in order"
    );
    for (name, refused) in verdicts {
        assert_eq!(crate::refused_variable(name), refused, "{name}");
    }
}

#[test]
fn refuses_every_node_variable_but_the_reviewed_exceptions() {
    // Finding K17-9 of the sixth deep review of visual block 2 (#34), as the maintainer
    // decided: every name starting with `NODE_`, in that case, but a reviewed list's.
    let exceptions = [("NODE_EXTRA_CA_CERTS", "a proxy"), ("NODE_ENV", "a mode")];
    let refused = |name| super::refused_runtime(name, &exceptions).is_some();
    for name in ["NODE_", "NODE_PATH", "NODE_VERSION", "NODE_EXTRA_CA_CERT"] {
        assert!(refused(name) && crate::refused_variable(name), "{name}");
    }
    for (name, _) in exceptions {
        assert!(!refused(name) && crate::refused_variable(name), "{name}");
    }
    for name in ["NODE", "NODEX_A", "Node_ENV", "node_path"] {
        assert!(!refused(name) && !crate::refused_variable(name), "{name}");
    }
    let other = [("PREFIX", "not Node.js's")];
    assert!(super::refused_runtime("PREFIX", &other).is_some());
}

/// The hash of [`MANIFEST`]'s packageManager, which every form of it below keeps.
const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// A root manifest whose packageManager is `field`.
fn manifest(field: &str) -> String {
    format!(r#"{{"name": "x", "packageManager": "{field}"}}"#)
}

#[test]
fn reads_the_pnpm_release_only_in_the_form_corepack_writes() {
    assert_eq!(HASH.len(), 128, "a SHA-512 hash in hexadecimal");
    assert_eq!(
        crate::PACKAGE_MANAGER_HASH_DIGITS,
        128,
        "512 bits, four per digit"
    );
    assert_eq!(
        crate::package_manager_release(&manifest(&format!("pnpm@10.18.3+sha512.{HASH}"))),
        crate::release::Version::parse("10.18.3"),
        "the release"
    );
    assert_eq!(
        crate::package_manager_release(MANIFEST).map(|release| release.to_string()),
        Some("1.2.3".to_owned()),
        "the fixture's"
    );
    let upper = HASH.to_uppercase();
    let short = HASH.get(1..).unwrap_or_default();
    for (case, text) in [
        ("no hash", manifest("pnpm@10.18.3")),
        (
            "another hash",
            manifest(&format!("pnpm@10.18.3+sha256.{HASH}")),
        ),
        (
            "a hash one digit short",
            manifest(&format!("pnpm@10.18.3+sha512.{short}")),
        ),
        (
            "a hash one digit long",
            manifest(&format!("pnpm@10.18.3+sha512.{HASH}0")),
        ),
        (
            "an uppercase hash",
            manifest(&format!("pnpm@10.18.3+sha512.{upper}")),
        ),
        (
            "a digit out of hexadecimal",
            manifest(&format!("pnpm@10.18.3+sha512.g{short}")),
        ),
        (
            "another package manager",
            manifest(&format!("yarn@4.5.0+sha512.{HASH}")),
        ),
        ("a range", manifest(&format!("pnpm@^10.18.3+sha512.{HASH}"))),
        (
            "a partial release",
            manifest(&format!("pnpm@10.18+sha512.{HASH}")),
        ),
        ("no field", r#"{"name": "x"}"#.to_owned()),
        (
            "a field of another type",
            r#"{"packageManager": 10}"#.to_owned(),
        ),
        ("no JSON", "{\"packageManager\": ".to_owned()),
    ] {
        assert_eq!(crate::package_manager_release(&text), None, "{case}");
    }
}

#[test]
fn runs_pnpm_only_at_the_release_package_manager_names() {
    let answering = |pnpm: &str| -> Vec<Result<String, CommandFailure>> {
        crate::TOOLS
            .iter()
            .map(|tool| {
                Ok(if tool.program == "pnpm" {
                    pnpm.to_owned()
                } else {
                    tool_answer(tool.program, tool.args.first().copied())
                })
            })
            .collect()
    };
    assert_eq!(
        required(
            &answering("1.2.3\n"),
            "22.23.4",
            TOOLCHAIN,
            MANIFEST,
            &CLEAN
        ),
        Ok(()),
        "the release of packageManager"
    );
    // Finding B39 of the fifth catch-up review of xtask and CI: the remedy was `corepack
    // enable`, bare after a colon, which does not cure another pnpm first on PATH, the cause
    // of a mismatch while corepack is on. The prose names both causes; its hint is left to
    // the step that gives the install remedies one shape (#24 step 275). Corepack writes its pnpm
    // beside the corepack PATH finds, which the remedy names as that step does.
    let remedy = "another pnpm comes first on PATH, or corepack is off: remove that pnpm, or \
                  put first on PATH the directory of the corepack PATH finds, then enable \
                  corepack if it is off, which writes there the pnpm that runs the release \
                  packageManager names";
    for pnpm in ["1.2.4", "1.2.2", "10.18.3", "1.2", "v1.2.3", "garbage"] {
        assert_eq!(
            required(&answering(pnpm), "22.23.4", TOOLCHAIN, MANIFEST, &CLEAN),
            found(
                "the checks cannot run here",
                &[format!(
                    "pnpm {pnpm} is installed, the checks need 1.2.3 of packageManager in \
                     package.json: {remedy}"
                )]
            ),
            "{pnpm}"
        );
    }
    for text in [manifest("pnpm@1.2.3"), "{}".to_owned()] {
        assert_eq!(
            required(&answering("1.2.3"), "22.23.4", TOOLCHAIN, &text, &CLEAN),
            found(
                "the checks cannot run here",
                &[
                    "package.json must name the pnpm release the checks run as its \
                   packageManager: \"pnpm@X.Y.Z+sha512.<hash>\", as corepack writes it"
                        .to_owned()
                ]
            ),
            "{text}"
        );
    }
}

#[test]
fn accepts_exactly_the_reviewed_exceptions() {
    // Each list of exceptions, typed here: one added without a review here fails, so that no
    // variable of a refused family passes unnoticed.
    assert_eq!(
        super::GPU_VARIABLE_EXCEPTIONS.map(|(name, _)| name),
        ["VK_DRIVER_FILES", "VK_ICD_FILENAMES", "VK_LOADER_DEBUG"]
    );
    assert_eq!(
        super::LIBRARY_PATH_VARIABLES,
        ["LD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH"]
    );
    assert_eq!(
        super::NODE_VARIABLE_EXCEPTIONS.map(|(name, _)| name),
        [""; 0]
    );
}

/// The library roots of the fixtures: a repository's target and a toolchain, and dyld's
/// defaults for a home.
fn roots() -> crate::LibraryRoots {
    crate::LibraryRoots {
        under: vec!["/repo/target".into(), "/toolchain".into()],
        cargo_fallbacks: vec![
            "/home/someone/lib".into(),
            "/usr/local/lib".into(),
            "/usr/lib".into(),
        ],
    }
}

/// A file system of fixtures, as `canonicalize` resolves it: `..` and the links below.
fn resolved(path: &Path) -> Option<std::path::PathBuf> {
    let text = path.to_str()?;
    let resolved = match text {
        // `..` out of the target, and a link in it to elsewhere.
        "/repo/target/../../opt/sdk/lib" | "/repo/target/debug/sdk" => "/opt/sdk/lib",
        // A link from elsewhere into the toolchain.
        "/opt/linked-toolchain/lib" => "/toolchain/lib",
        "/missing" => return None,
        // An empty entry and a relative one, which would resolve into the target from the
        // root: refused for not being absolute, whatever they resolve to.
        "" | "target/debug" => "/repo/target/debug",
        other => other,
    };
    Some(resolved.into())
}

#[test]
fn checks_each_library_path_entry_where_it_resolves() {
    let foreign = |name: &str, value: &str| {
        let variable = |asked: &str| (asked == name).then(|| OsString::from(value));
        super::foreign_library_dirs(&variable, &roots(), &resolved)
    };
    let entries = |name: &str, listed: &[&str]| -> Vec<(String, String)> {
        listed
            .iter()
            .map(|entry| (name.to_owned(), (*entry).to_owned()))
            .collect()
    };
    for name in ["LD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH"] {
        // cargo's own: the target's directories and the toolchain's, resolved inside them.
        assert_eq!(
            foreign(
                name,
                "/repo/target/debug:/repo/target/debug/deps:/toolchain/lib/rustlib/x/lib:/toolchain/lib:/opt/linked-toolchain/lib"
            ),
            Vec::new(),
            "{name}"
        );
        // Inherited entries: elsewhere, `..` out of the target, a link out of it, a name that
        // only starts like the target, one that does not resolve, an empty one and a relative
        // one, both of which the fixtures resolve into the target.
        assert_eq!(
            foreign(
                name,
                "/repo/target/debug:/opt/sdk/lib:/repo/target/../../opt/sdk/lib:/repo/target/debug/sdk:/repo/target-other/lib:/missing::target/debug:/toolchain"
            ),
            entries(
                name,
                &[
                    "/opt/sdk/lib",
                    "/repo/target/../../opt/sdk/lib",
                    "/repo/target/debug/sdk",
                    "/repo/target-other/lib",
                    "/missing",
                    "",
                    "target/debug",
                ]
            ),
            "{name}"
        );
    }
    // cargo's fallback entries, as written, in dyld's fallback variable only, resolved or not;
    // in the GNU linker's, where cargo appends none, refused.
    let defaults = "/home/someone/lib:/usr/local/lib:/usr/lib";
    assert_eq!(foreign("DYLD_FALLBACK_LIBRARY_PATH", defaults), Vec::new());
    assert_eq!(
        foreign("LD_LIBRARY_PATH", defaults),
        entries(
            "LD_LIBRARY_PATH",
            &["/home/someone/lib", "/usr/local/lib", "/usr/lib"]
        )
    );
    assert_eq!(
        foreign("DYLD_FALLBACK_LIBRARY_PATH", "/usr/local/lib/../../opt"),
        entries("DYLD_FALLBACK_LIBRARY_PATH", &["/usr/local/lib/../../opt"])
    );
    // A relative fallback entry, which a relative `HOME` would give, is not one: each program
    // would resolve it in its own working directory.
    let relative = crate::LibraryRoots {
        cargo_fallbacks: vec!["lib".into(), "./lib".into(), "/usr/lib".into()],
        ..roots()
    };
    let variable = |name: &str| {
        (name == "DYLD_FALLBACK_LIBRARY_PATH").then(|| OsString::from("lib:./lib:/usr/lib"))
    };
    assert_eq!(
        super::foreign_library_dirs(&variable, &relative, &resolved),
        entries("DYLD_FALLBACK_LIBRARY_PATH", &["lib", "./lib"])
    );
    // Unset, nothing; both set, each read in its order.
    assert_eq!(foreign("OTHER", "/opt"), Vec::new());
    let both = |asked: &str| Some(OsString::from(format!("/opt/{asked}")));
    assert_eq!(
        super::foreign_library_dirs(&both, &roots(), &resolved),
        vec![
            (
                "LD_LIBRARY_PATH".to_owned(),
                "/opt/LD_LIBRARY_PATH".to_owned()
            ),
            (
                "DYLD_FALLBACK_LIBRARY_PATH".to_owned(),
                "/opt/DYLD_FALLBACK_LIBRARY_PATH".to_owned()
            ),
        ]
    );
}

#[test]
fn resolves_library_path_entries_on_the_file_system() {
    // A fixture on a real file system: `..` out of the target and a link out of it, both
    // refused once resolved, the target's own directory accepted.
    use std::os::unix::fs::symlink;
    let dir = scratch("library-paths");
    for directory in ["repo/target/debug", "opt/sdk/lib"] {
        std::fs::create_dir_all(dir.join(directory)).expect("a directory");
    }
    symlink(dir.join("opt/sdk/lib"), dir.join("repo/target/debug/sdk")).expect("a link");
    let target = std::fs::canonicalize(dir.join("repo/target")).expect("resolved");
    let roots = crate::LibraryRoots {
        under: vec![target],
        cargo_fallbacks: Vec::new(),
    };
    let listed = [
        dir.join("repo/target/debug"),
        dir.join("repo/target/../../opt/sdk/lib"),
        dir.join("repo/target/debug/sdk"),
    ];
    let value = std::env::join_paths(&listed).expect("joined");
    let variable = |name: &str| (name == "LD_LIBRARY_PATH").then(|| value.clone());
    assert_eq!(
        super::foreign_library_dirs(&variable, &roots, &|path| {
            std::fs::canonicalize(path).ok()
        }),
        listed[1..]
            .iter()
            .map(|entry| ("LD_LIBRARY_PATH".to_owned(), entry.display().to_string()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn accepts_a_named_vulkan_driver_only_as_the_machines_one() {
    let manifest = |path: &Path| {
        path.extension()
            .is_some_and(|extension| extension == "json")
    };
    let none = |_: &Path| false;
    let system = |dir: &Path| dir == Path::new("/usr/share/vulkan/icd.d");
    let set = |pairs: &'static [(&'static str, &'static str)]| {
        move |name: &str| {
            pairs
                .iter()
                .find(|(asked, _)| *asked == name)
                .map(|(_, value)| OsString::from(value))
        }
    };
    // Unset or empty, nothing to check; one manifest where the loader's directories hold none,
    // the case it is for.
    assert_eq!(
        super::vulkan_override(&set(&[]), &system, &manifest),
        Vec::<String>::new()
    );
    assert_eq!(
        super::vulkan_override(&set(&[("VK_DRIVER_FILES", "")]), &system, &manifest),
        Vec::<String>::new()
    );
    for name in ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"] {
        let one: &'static [(&'static str, &'static str)] = if name == "VK_DRIVER_FILES" {
            &[("VK_DRIVER_FILES", "/opt/lvp.json")]
        } else {
            &[("VK_ICD_FILENAMES", "/opt/lvp.json")]
        };
        assert_eq!(
            super::vulkan_override(&set(one), &none, &manifest),
            Vec::<String>::new()
        );
        assert_eq!(
            super::vulkan_override(&set(one), &system, &manifest),
            vec![format!(
                "{name} is set while /usr/share/vulkan/icd.d holds a driver, which it would \
                 replace by another: unset it (it is for a loader whose directories hold none)"
            )],
            "{name}"
        );
    }
    // Two manifests, an empty entry, a directory: never one driver.
    for value in ["/opt/a.json:/opt/b.json", "/opt/a.json:", "/opt/icd.d"] {
        let pairs: &'static [(&'static str, &'static str)] = match value {
            "/opt/a.json:/opt/b.json" => &[("VK_DRIVER_FILES", "/opt/a.json:/opt/b.json")],
            "/opt/a.json:" => &[("VK_DRIVER_FILES", "/opt/a.json:")],
            _ => &[("VK_DRIVER_FILES", "/opt/icd.d")],
        };
        assert_eq!(
            super::vulkan_override(&set(pairs), &none, &manifest),
            vec![format!(
                "VK_DRIVER_FILES names {value}, not one driver manifest (a .json file): it may \
                 declare several devices, which the tests may then open; name the machine's one \
                 driver's manifest, or unset it"
            )],
            "{value}"
        );
    }
    // Both set, each checked, in the loader's order.
    assert_eq!(
        super::vulkan_override(
            &set(&[
                ("VK_DRIVER_FILES", "/opt/a.json"),
                ("VK_ICD_FILENAMES", "/opt/a.json:/opt/b.json")
            ]),
            &system,
            &manifest
        )
        .len(),
        2
    );
}

#[test]
fn knows_a_vulkan_manifest_by_its_file() {
    let dir = scratch("vulkan-manifest");
    std::fs::create_dir_all(dir.join("icd.json")).expect("a directory named like one");
    std::fs::write(dir.join("lvp.json"), "{}").expect("a manifest");
    std::fs::write(dir.join("lvp.txt"), "{}").expect("another file");
    assert!(super::is_a_manifest(&dir.join("lvp.json")));
    assert!(!super::is_a_manifest(&dir.join("lvp.txt")));
    assert!(!super::is_a_manifest(&dir.join("icd.json")));
    assert!(!super::is_a_manifest(&dir.join("missing.json")));
}

#[test]
fn names_each_refused_driver_variable_and_library_path_entry() {
    let answers: Vec<Result<String, CommandFailure>> = crate::TOOLS
        .iter()
        .map(|tool| Ok(tool_answer(tool.program, tool.args.first().copied())))
        .collect();
    let environment = crate::Environment {
        vulkan_overrides: vec!["VK_DRIVER_FILES is set while ...".to_owned()],
        foreign_library_dirs: vec![
            ("LD_LIBRARY_PATH".to_owned(), "/opt/sdk/lib".to_owned()),
            (
                "DYLD_FALLBACK_LIBRARY_PATH".to_owned(),
                "/opt/sdk/lib".to_owned(),
            ),
        ],
        ..CLEAN
    };
    assert_eq!(
        required(&answers, "22.23.4", TOOLCHAIN, MANIFEST, &environment),
        found(
            "the checks cannot run here",
            &[
                "VK_DRIVER_FILES is set while ...".to_owned(),
                "LD_LIBRARY_PATH names /opt/sdk/lib, which is not an absolute path leading \
                 into the target directory or the toolchain once resolved (symlinks and `..` \
                 included): every program of the checks would load its libraries, the Vulkan \
                 loader included, from there first; remove it from LD_LIBRARY_PATH"
                    .to_owned(),
                "DYLD_FALLBACK_LIBRARY_PATH names /opt/sdk/lib, which is not an absolute path \
                 leading into the target directory or the toolchain once resolved (symlinks \
                 and `..` included): every program of the checks would load from there any \
                 library, the Vulkan loader included, not found where it was installed; remove \
                 it from DYLD_FALLBACK_LIBRARY_PATH"
                    .to_owned(),
            ]
        )
    );
}

#[test]
fn patches_in_only_the_vendored_crates_of_the_gpu_workspace() {
    let [vendored, _] = crate::vendored::VENDORED_CRATES;
    let elsewhere = crate::vendored::Vendored {
        dir: "crates/visual-gpu-other/vendor/x",
        name: "x",
        ..vendored
    };
    let bare = GPU_MANIFEST_TEXT.replace("wgpu-hal = { path = \"vendor/wgpu-hal\" }\n", "");
    assert_eq!(
        crate::preflight::apart_manifest_gate_of(
            ROOT_MANIFEST,
            crate::Checked::from(crate::ApartWorkspace::Gpu),
            &bare,
            &[]
        ),
        Ok(()),
        "no vendored crate, no patch line"
    );
    assert_eq!(
        crate::preflight::apart_manifest_gate_of(
            ROOT_MANIFEST,
            crate::Checked::from(crate::ApartWorkspace::Gpu),
            &bare,
            &[elsewhere]
        ),
        Ok(()),
        "a vendored crate of another workspace, not patched here"
    );
    let second = crate::vendored::Vendored {
        dir: "crates/visual-gpu/vendor/naga",
        name: "naga",
        ..vendored
    };
    assert_eq!(
        crate::preflight::apart_manifest_gate_of(
            ROOT_MANIFEST,
            crate::Checked::from(crate::ApartWorkspace::Gpu),
            &GPU_MANIFEST_TEXT.replace(
                "\"vendor/wgpu-hal\" }\n",
                "\"vendor/wgpu-hal\" }\nnaga = { path = \"vendor/naga\" }\n"
            ),
            &[vendored, elsewhere, second],
        ),
        Ok(()),
        "one line for each of its own, in the list's order"
    );
}

#[test]
fn requires_the_gpu_manifest_to_patch_in_exactly_the_vendored_crates() {
    let (root, gpu) = (ROOT_MANIFEST, GPU_MANIFEST_TEXT);
    let sections = "crates/visual-gpu/Cargo.toml holds other sections than [workspace], \
                    [workspace.package], [workspace.lints.rust], [workspace.lints.rustdoc], \
                    [workspace.lints.clippy], [profile.dev], [package], [dependencies], \
                    [dev-dependencies], [lints], [patch.crates-io], in that order";
    let workspace = "crates/visual-gpu/Cargo.toml: its [workspace] table is not exactly \
                     `resolver = \"3\"`, `members = [\".\"]` and `exclude = [\"vendor\"]`";
    let own_lints =
        "crates/visual-gpu/Cargo.toml: its [lints] table is not exactly `workspace = true`";
    let patch = "crates/visual-gpu/Cargo.toml: its [patch.crates-io] table is not exactly one \
                 line for each vendored copy: wgpu-hal = { path = \"vendor/wgpu-hal\" }";
    for (edited, problems, what) in [
        (
            format!("{gpu}wgpu = {{ path = \"../w\" }}\n"),
            vec![patch],
            "a patch of no vendored crate",
        ),
        (
            gpu.replace("vendor/wgpu-hal\"", "vendor/other\""),
            vec![patch],
            "the vendored crate patched from elsewhere",
        ),
        (
            gpu.replace("wgpu-hal = { path = \"vendor/wgpu-hal\" }\n", ""),
            vec![patch],
            "the vendored crate not patched in",
        ),
        (
            gpu.replace(
                "[patch.crates-io]\n# Why.\nwgpu-hal = { path = \"vendor/wgpu-hal\" }\n",
                "",
            ),
            // The patch's lines are then read from no table.
            vec![sections, own_lints, patch],
            "no patch table",
        ),
        (
            gpu.replace("exclude = [\"vendor\"]\n", ""),
            vec![workspace],
            "the vendored crates made members",
        ),
        (
            gpu.replace("# Why.\n", "\n  # Why.\n\n"),
            Vec::new(),
            "comments and blank lines in the patch",
        ),
    ] {
        assert_eq!(
            crate::apart_manifest_gate(root, GPU_WORKSPACE, &edited),
            crate::steps::verdict(
                "the GPU workspace shares the root's package fields and lints",
                problems
                    .iter()
                    .map(|&problem: &&str| problem.to_owned())
                    .collect(),
            ),
            "{what}"
        );
    }
}

/// A WGSL tools workspace's manifest the gate accepts against [`ROOT_MANIFEST`]: the root's
/// tables, its crates below it.
const WGSL_MANIFEST_TEXT: &str = "# Why.\n[workspace]\nresolver = \"3\"\nmembers = [\"wgsl-test\"]\nexclude = [\"vendor\"]\n\n[workspace.package]\nversion = \"1.0.0\"\n\n[workspace.lints.rust]\nwarnings = \"deny\"\n\n[workspace.lints.rustdoc]\nbare_urls = \"deny\"\n\n[workspace.lints.clippy]\nall = \"deny\"\n\n[profile.dev]\ndebug = \"line-tables-only\"\n\n[patch.crates-io]\n# Why.\nwgpu-hal = { path = \"vendor/wgpu-hal\" }\n";

/// A fuzzing workspace's manifest the gate accepts against [`ROOT_MANIFEST`]: the root's
/// tables, then its one crate and its two fuzz targets.
const FUZZ_MANIFEST_TEXT: &str = "# Why.\n[workspace]\nresolver = \"3\"\nmembers = [\".\"]\n\n[workspace.package]\nversion = \"1.0.0\"\n\n[workspace.lints.rust]\nwarnings = \"deny\"\n\n[workspace.lints.rustdoc]\nbare_urls = \"deny\"\n\n[workspace.lints.clippy]\nall = \"deny\"\n\n[profile.dev]\ndebug = \"line-tables-only\"\n\n[package]\nname = \"f\"\n\n[package.metadata]\ncargo-fuzz = true\n\n[dependencies]\n\n[lints]\nworkspace = true\n\n[[bin]]\nname = \"validate\"\n\n[[bin]]\nname = \"kernel\"\n\n[patch.crates-io]\n# Why.\nwgpu-hal = { path = \"../vendor/wgpu-hal\" }\n";

#[test]
fn requires_the_fuzzing_workspace_to_share_the_roots_settings() {
    let refused = |problems: &[&str]| {
        crate::steps::verdict(
            "the WGSL fuzzing workspace shares the root's package fields and lints",
            problems.iter().map(|&problem| problem.to_owned()).collect(),
        )
    };
    assert_eq!(
        crate::apart_manifest_gate(ROOT_MANIFEST, crate::Checked::Fuzz, FUZZ_MANIFEST_TEXT),
        Ok(()),
        "the root's tables, then its crate"
    );
    for (edited, problems) in [
        (
            // The WGSL tools' copy at the path of the WGSL tools' own manifest, which is not
            // the fuzzing workspace's.
            FUZZ_MANIFEST_TEXT.replace("\"../vendor/wgpu-hal\"", "\"vendor/wgpu-hal\""),
            &[
                "tooling/wgsl/fuzz/Cargo.toml: its [patch.crates-io] table is not exactly one line for each vendored copy: wgpu-hal = { path = \"../vendor/wgpu-hal\" }",
            ][..],
        ),
        (
            // No patch at all: the published crate in place of the renderer's copy.
            FUZZ_MANIFEST_TEXT.replace(
                "\n[patch.crates-io]\n# Why.\nwgpu-hal = { path = \"../vendor/wgpu-hal\" }\n",
                "",
            ),
            &[
                "tooling/wgsl/fuzz/Cargo.toml holds other sections than [workspace], [workspace.package], [workspace.lints.rust], [workspace.lints.rustdoc], [workspace.lints.clippy], [profile.dev], [package], [package.metadata], [dependencies], [lints], [[bin]], [[bin]], [patch.crates-io], in that order",
                "tooling/wgsl/fuzz/Cargo.toml: its [patch.crates-io] table is not exactly one line for each vendored copy: wgpu-hal = { path = \"../vendor/wgpu-hal\" }",
            ][..],
        ),
        (
            // The development profile its fuzz targets are built with.
            FUZZ_MANIFEST_TEXT.replace("debug = \"line-tables-only\"", "debug = \"full\""),
            &[
                "tooling/wgsl/fuzz/Cargo.toml does not hold exactly the root's Cargo.toml from [workspace.lints.rust] up to, not including, [profile.release]",
            ][..],
        ),
        (
            FUZZ_MANIFEST_TEXT.replace(
                "[lints]\nworkspace = true\n",
                "[lints]\nworkspace = false\n",
            ),
            &["tooling/wgsl/fuzz/Cargo.toml: its [lints] table is not exactly `workspace = true`"],
        ),
        (
            // The crate's lints run up to its first fuzz target, parted from it by one line.
            FUZZ_MANIFEST_TEXT.replace(
                "[lints]\nworkspace = true\n\n",
                "[lints]\nworkspace = true\n",
            ),
            &["tooling/wgsl/fuzz/Cargo.toml: its [lints] table is not exactly `workspace = true`"],
        ),
        (
            FUZZ_MANIFEST_TEXT.replace("members = [\".\"]", "members = [\".\", \"other\"]"),
            &[
                "tooling/wgsl/fuzz/Cargo.toml: its [workspace] table is not exactly `resolver = \"3\"` and `members = [\".\"]`",
            ],
        ),
        (
            FUZZ_MANIFEST_TEXT.replace(
                "\n[patch.crates-io]",
                "\n[[bin]]\nname = \"third\"\n\n[patch.crates-io]",
            ),
            &[
                "tooling/wgsl/fuzz/Cargo.toml holds other sections than [workspace], [workspace.package], [workspace.lints.rust], [workspace.lints.rustdoc], [workspace.lints.clippy], [profile.dev], [package], [package.metadata], [dependencies], [lints], [[bin]], [[bin]], [patch.crates-io], in that order",
            ],
        ),
    ] {
        assert_eq!(
            crate::apart_manifest_gate(ROOT_MANIFEST, crate::Checked::Fuzz, &edited),
            refused(problems),
            "{edited}"
        );
    }
}

#[test]
fn holds_the_root_manifest_to_nothing_as_the_one_the_others_are_held_to() {
    // The check runs the gate over every workspace it tests, the root's included, whose
    // manifest is the reference: any text passes, even one no workspace apart would.
    let manifest = "[package]\nname = \"x\"\n";
    assert_eq!(
        crate::apart_manifest_gate(
            ROOT_MANIFEST,
            crate::Checked::Tested(crate::CargoWorkspace::Root),
            manifest
        ),
        Ok(()),
        "the root's manifest, as the check names it"
    );
}

#[test]
fn requires_the_wgsl_tools_workspace_to_share_the_roots_settings() {
    let refused = |problems: &[&str]| {
        crate::steps::verdict(
            "the WGSL tools workspace shares the root's package fields and lints",
            problems.iter().map(|&problem| problem.to_owned()).collect(),
        )
    };
    assert_eq!(
        crate::apart_manifest_gate(ROOT_MANIFEST, WGSL_WORKSPACE, WGSL_MANIFEST_TEXT),
        Ok(()),
        "the root's tables, ending it"
    );
    for (edited, problems) in [
        (
            // The blank line that parts the root's table from its patch, missing.
            WGSL_MANIFEST_TEXT.replace("\n\n[patch.crates-io]", "\n[patch.crates-io]"),
            &[
                "tooling/wgsl/Cargo.toml does not hold exactly the root's Cargo.toml from [workspace.lints.rust] up to, not including, [profile.release]",
            ][..],
        ),
        (
            // The patch of another crate, and none of the copy.
            WGSL_MANIFEST_TEXT.replace("wgpu-hal = { path", "naga = { path"),
            &[
                "tooling/wgsl/Cargo.toml: its [patch.crates-io] table is not exactly one line for each vendored copy: wgpu-hal = { path = \"vendor/wgpu-hal\" }",
            ][..],
        ),
        (
            WGSL_MANIFEST_TEXT.replace("exclude = [\"vendor\"]\n", ""),
            &[
                "tooling/wgsl/Cargo.toml: its [workspace] table is not exactly `resolver = \"3\"`, `members = [\"wgsl-test\"]` and `exclude = [\"vendor\"]`",
            ][..],
        ),
        (
            WGSL_MANIFEST_TEXT.replace("all = \"deny\"\n", "all = \"deny\"\nextra = \"allow\"\n"),
            &[
                "tooling/wgsl/Cargo.toml does not hold exactly the root's Cargo.toml from [workspace.lints.rust] up to, not including, [profile.release]",
            ][..],
        ),
        (
            // The development profile the root's tables end with, which its tests build with.
            WGSL_MANIFEST_TEXT.replace("debug = \"line-tables-only\"", "debug = \"full\""),
            &[
                "tooling/wgsl/Cargo.toml does not hold exactly the root's Cargo.toml from [workspace.lints.rust] up to, not including, [profile.release]",
            ][..],
        ),
        (
            WGSL_MANIFEST_TEXT.replace("version = \"1.0.0\"", "version = \"0.9.0\""),
            &[
                "tooling/wgsl/Cargo.toml does not hold exactly the root's Cargo.toml from [workspace.package] up to, not including, [workspace.dependencies]",
            ],
        ),
        (
            WGSL_MANIFEST_TEXT.replace("[\"wgsl-test\"]", "[\"wgsl-test\", \"other\"]"),
            &[
                "tooling/wgsl/Cargo.toml: its [workspace] table is not exactly `resolver = \"3\"`, `members = [\"wgsl-test\"]` and `exclude = [\"vendor\"]`",
            ],
        ),
        (
            WGSL_MANIFEST_TEXT.replace(
                "\n[patch.crates-io]",
                "\n[package]\nname = \"w\"\n\n[patch.crates-io]",
            ),
            &[
                "tooling/wgsl/Cargo.toml holds other sections than [workspace], [workspace.package], [workspace.lints.rust], [workspace.lints.rustdoc], [workspace.lints.clippy], [profile.dev], [patch.crates-io], in that order",
                "tooling/wgsl/Cargo.toml does not hold exactly the root's Cargo.toml from [workspace.lints.rust] up to, not including, [profile.release]",
            ],
        ),
        (
            format!("patch.crates-io.naga = {{ path = \"x\" }}\n{WGSL_MANIFEST_TEXT}"),
            &[
                "tooling/wgsl/Cargo.toml holds more than comments and blank lines before its first table, [workspace]",
            ],
        ),
    ] {
        assert_eq!(
            crate::apart_manifest_gate(ROOT_MANIFEST, WGSL_WORKSPACE, &edited),
            refused(problems),
            "{edited}"
        );
    }
    assert_eq!(
        crate::apart_manifest_gate(ROOT_MANIFEST, WGSL_WORKSPACE, GPU_MANIFEST_TEXT),
        Err(Failure {
            summary: "the WGSL tools workspace shares the root's package fields and lints: 3 \
                      problems, listed above"
                .to_owned(),
            details: vec![
                "tooling/wgsl/Cargo.toml holds other sections than [workspace], \
                 [workspace.package], [workspace.lints.rust], [workspace.lints.rustdoc], \
                 [workspace.lints.clippy], [profile.dev], [patch.crates-io], in that order"
                    .to_owned(),
                "tooling/wgsl/Cargo.toml does not hold exactly the root's Cargo.toml from \
                 [workspace.lints.rust] up to, not including, [profile.release]"
                    .to_owned(),
                "tooling/wgsl/Cargo.toml: its [workspace] table is not exactly `resolver = \"3\"`, \
                 `members = [\"wgsl-test\"]` and `exclude = [\"vendor\"]`"
                    .to_owned(),
            ],
            usage: false,
        }),
        "a manifest of the other workspace's form"
    );
}

/// One entry of a lock file as Cargo writes it: `name`, `version`, from the registry with
/// `checksum` (from no source without one), naming `dependencies`.
fn locked(name: &str, version: &str, checksum: &str, dependencies: &[&str]) -> String {
    let mut text = format!("\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n");
    if !checksum.is_empty() {
        for line in ["source = \"registry\"\nchecksum = \"", checksum, "\"\n"] {
            text.push_str(line);
        }
    }
    if !dependencies.is_empty() {
        text.push_str("dependencies = [\n");
        for dependency in dependencies {
            for line in [" \"", dependency, "\",\n"] {
                text.push_str(line);
            }
        }
        text.push_str("]\n");
    }
    text
}

/// A lock file of `entries` ([`locked`]).
fn lock_of(entries: &[String]) -> String {
    format!(
        "# This file is automatically @generated by Cargo.\nversion = 4\n{}",
        entries.concat()
    )
}

/// The refusal of the gate on the GPU packages saying `problems`.
fn refused_tree(problems: &[&str]) -> Result<(), Failure> {
    crate::steps::verdict(
        "the WGSL tools build the GPU renderer's naga and wgpu, and the packages beneath them",
        problems.iter().map(|&problem| problem.to_owned()).collect(),
    )
}

/// The renderer's lock of the tests of the gate on the GPU packages, and the entries of
/// half, hexf-parse and naga a tools' lock holds to match it: its naga turns on more
/// features, so more dependencies, which are not compared.
fn renderer_lock() -> (String, [String; 3]) {
    let half = locked("half", "2.7.1", "h1", &[]);
    let hexf = locked("hexf-parse", "0.2.1", "x1", &[]);
    let gpu = lock_of(&[
        half.clone(),
        hexf.clone(),
        locked("naga", "30.0.2", "n1", &["half", "hexf-parse", "spirv"]),
        locked("spirv", "0.3.0", "s1", &[]),
        locked("visual-gpu", "0.6.0", "", &["naga", "wgpu"]),
        locked("wgpu", "30.0.2", "w1", &["naga"]),
    ]);
    let naga = locked("naga", "30.0.2", "n1", &["half", "hexf-parse"]);
    (gpu, [half, hexf, naga])
}

#[test]
fn requires_the_wgsl_tools_to_build_the_gpu_renderers_naga_and_wgpu_and_their_tree() {
    let refused = refused_tree;
    let (gpu, [half, hexf, naga]) = renderer_lock();
    let tool = locked("wgsl-test", "0.6.0", "", &["naga"]);
    let wgpu = locked("wgpu", "30.0.2", "w1", &["naga"]);
    let gate = |entries: &[String]| crate::shared_gpu_versions_gate(&gpu, &lock_of(entries));
    assert_eq!(
        gate(&[half.clone(), hexf.clone(), naga.clone(), tool]),
        refused(&["tooling/wgsl/Cargo.lock resolves no wgpu"]),
        "the same naga and the same packages beneath it, but no wgpu; the tool itself, from \
         no source, not reached"
    );
    assert_eq!(
        gate(&[half.clone(), hexf.clone(), naga.clone(), wgpu.clone()]),
        Ok(()),
        "the same naga and wgpu"
    );
    assert_eq!(
        gate(&[
            locked("half", "2.7.0", "h0", &[]),
            hexf.clone(),
            naga.clone(),
            wgpu.clone(),
        ]),
        refused(&[
            "tooling/wgsl/Cargo.lock resolves half 2.7.0 (registry), which crates/visual-gpu/Cargo.lock does not: 2.7.1 (registry); bring it to 2.7.1 (see: cargo update --manifest-path \"$(git rev-parse --show-toplevel)/tooling/wgsl/Cargo.toml\" -p half@2.7.0 --precise 2.7.1)"
        ]),
        "another version of a package beneath naga"
    );
    assert_eq!(
        gate(&[
            half.clone(),
            hexf.clone(),
            locked("naga", "30.0.2", "", &["half", "hexf-parse"]),
            wgpu.clone(),
        ]),
        refused(&[
            "tooling/wgsl/Cargo.lock resolves naga 30.0.2 (), which crates/visual-gpu/Cargo.lock does not: 30.0.2 (registry)"
        ]),
        "a naga of the same version patched in from a path"
    );
    assert_eq!(
        gate(&[
            half.clone(),
            locked("hexf-parse", "0.2.1", "x2", &[]),
            naga.clone(),
            wgpu,
        ]),
        refused(&[
            "tooling/wgsl/Cargo.lock resolves hexf-parse 0.2.1 (registry) with another checksum than crates/visual-gpu/Cargo.lock"
        ]),
        "another checksum"
    );
    assert_eq!(
        gate(&[half, hexf, naga, locked("wgpu", "31.0.0", "w2", &[]),]),
        refused(&[
            "tooling/wgsl/Cargo.lock resolves wgpu 31.0.0 (registry), which crates/visual-gpu/Cargo.lock does not: 30.0.2 (registry)"
        ]),
        "another wgpu"
    );
}

#[test]
fn says_a_tree_the_gate_on_the_gpu_packages_cannot_compare() {
    let refused = refused_tree;
    let (gpu, [half, hexf, naga]) = renderer_lock();
    let gate = |entries: &[String]| crate::shared_gpu_versions_gate(&gpu, &lock_of(entries));
    assert_eq!(
        gate(&[half.clone(), locked("wgsl-test", "0.6.0", "", &[])]),
        refused(&[
            "tooling/wgsl/Cargo.lock resolves no naga",
            "tooling/wgsl/Cargo.lock resolves no wgpu",
        ]),
        "neither naga nor wgpu to compare"
    );
    assert_eq!(
        crate::shared_gpu_versions_gate(&lock_of(&[]), &lock_of(&[half, hexf, naga])),
        refused(&[
            "tooling/wgsl/Cargo.lock resolves no wgpu",
            "tooling/wgsl/Cargo.lock resolves naga 30.0.2 (registry), which crates/visual-gpu/Cargo.lock does not: none",
            "tooling/wgsl/Cargo.lock resolves hexf-parse 0.2.1 (registry), which crates/visual-gpu/Cargo.lock does not: none",
            "tooling/wgsl/Cargo.lock resolves half 2.7.1 (registry), which crates/visual-gpu/Cargo.lock does not: none",
        ]),
        "each package reached, said"
    );
    assert_eq!(
        gate(&[
            locked("naga", "30.0.2", "n1", &["half"]),
            locked("wgpu", "30.0.2", "w1", &["naga"]),
        ]),
        refused(&["tooling/wgsl/Cargo.lock: a dependency, `half`, names no one entry"]),
        "a dependency the tools' lock does not hold"
    );
    let broken = "version = 4\n\n[[package]]\nname = \"naga\"\n";
    assert_eq!(
        crate::shared_gpu_versions_gate(broken, broken),
        Err(Failure {
            summary: "the WGSL tools build the GPU renderer's naga and wgpu, and the packages \
                      beneath them: 2 problems, listed above"
                .to_owned(),
            details: ["crates/visual-gpu/Cargo.lock", "tooling/wgsl/Cargo.lock"]
                .map(|lock| {
                    format!(
                        "{lock} is not as Cargo writes it: it ends where `version = \"…\"` is \
                         expected"
                    )
                })
                .to_vec(),
            usage: false,
        }),
        "an entry without its version, in each lock, said"
    );
    assert_eq!(
        crate::SHARED_GPU_PACKAGES,
        ["naga", "wgpu"],
        "the GPU layer and its shader compiler"
    );
}

/// The refusal of the fuzzing versions gate saying `problems`.
fn refused_fuzzing(problems: &[&str]) -> Result<(), Failure> {
    crate::steps::verdict(
        "the WGSL fuzzing workspace builds the WGSL tools' wgsl-test, and the packages beneath it",
        problems.iter().map(|&problem| problem.to_owned()).collect(),
    )
}

#[test]
fn requires_the_fuzzing_workspace_to_build_the_tools_wgsl_test_and_the_roots_packages() {
    let refused = refused_fuzzing;
    let naga = locked("naga", "30.0.2", "n1", &[]);
    let tool = locked("wgsl-test", "0.6.0", "", &["naga"]);
    let wgsl = lock_of(&[naga.clone(), tool.clone()]);
    let cc = locked("cc", "1.2.0", "c1", &[]);
    let root = lock_of(&[cc.clone(), locked("libc", "0.2.191", "l1", &[])]);
    let engine = locked("libfuzzer-sys", "0.4.13", "f1", &["cc"]);
    let fuzzing = locked(
        "wgsl-test-fuzz",
        "0.6.0",
        "",
        &["libfuzzer-sys", "wgsl-test"],
    );
    let gate = |entries: &[String]| crate::fuzz_versions_gate(&root, &wgsl, &lock_of(entries));
    assert_eq!(
        gate(&[
            naga.clone(),
            tool.clone(),
            engine.clone(),
            cc.clone(),
            fuzzing
        ]),
        Ok(()),
        "the tools' wgsl-test and naga; the root's cc; libFuzzer's crate, which no other lock names"
    );
    assert_eq!(
        gate(&[
            locked("naga", "30.0.1", "n0", &[]),
            tool.clone(),
            engine.clone(),
            cc.clone()
        ]),
        refused(&[
            "tooling/wgsl/fuzz/Cargo.lock resolves naga 30.0.1 (registry), which tooling/wgsl/Cargo.lock does not; bring it to 30.0.2 (see: cargo update --manifest-path \"$(git rev-parse --show-toplevel)/tooling/wgsl/fuzz/Cargo.toml\" -p naga@30.0.1 --precise 30.0.2)"
        ]),
        "another version of a package beneath wgsl-test"
    );
    assert_eq!(
        gate(&[
            locked("naga", "30.0.2", "n2", &[]),
            tool.clone(),
            engine.clone(),
            cc.clone()
        ]),
        refused(&[
            "tooling/wgsl/fuzz/Cargo.lock resolves naga 30.0.2 (registry) with another checksum than tooling/wgsl/Cargo.lock"
        ]),
        "another checksum beneath wgsl-test"
    );
    assert_eq!(
        gate(&[
            naga.clone(),
            tool.clone(),
            engine.clone(),
            locked("cc", "1.2.1", "c2", &[])
        ]),
        refused(&[
            "tooling/wgsl/fuzz/Cargo.lock resolves cc 1.2.1 (registry), which Cargo.lock does not; bring it to 1.2.0 (see: cargo update --manifest-path \"$(git rev-parse --show-toplevel)/tooling/wgsl/fuzz/Cargo.toml\" -p cc@1.2.1 --precise 1.2.0)"
        ]),
        "another version of a package the root resolves too"
    );
    assert_eq!(
        gate(&[
            naga,
            tool.clone(),
            engine.clone(),
            locked("cc", "1.2.0", "c3", &[])
        ]),
        refused(&[
            "tooling/wgsl/fuzz/Cargo.lock resolves cc 1.2.0 (registry) with another checksum than Cargo.lock"
        ]),
        "another checksum than the root's"
    );
    assert_eq!(
        gate(&[engine.clone(), cc]),
        refused(&["tooling/wgsl/fuzz/Cargo.lock resolves no wgsl-test"]),
        "no wgsl-test to compare"
    );
    assert_eq!(
        gate(&[tool, engine]),
        refused(&["tooling/wgsl/fuzz/Cargo.lock: a dependency, `naga`, names no one entry"]),
        "a dependency the fuzzing lock does not hold"
    );
}

#[test]
fn follows_a_package_the_fuzzing_lock_reaches_twice_once() {
    // A diamond beneath wgsl-test: `half` reached through naga and directly, so the walk meets
    // it twice and reads it once; a refusal of it is said once, not once a path.
    let half = locked("half", "2.7.1", "h1", &[]);
    let naga = locked("naga", "30.0.2", "n1", &["half"]);
    let tool = locked("wgsl-test", "0.6.0", "", &["half", "naga"]);
    let wgsl = lock_of(&[half.clone(), naga.clone(), tool.clone()]);
    let root = lock_of(&[locked("cc", "1.2.0", "c1", &[])]);
    let gate = |entries: &[String]| crate::fuzz_versions_gate(&root, &wgsl, &lock_of(entries));
    assert_eq!(
        gate(&[half, naga.clone(), tool.clone()]),
        Ok(()),
        "the diamond, as the tools' lock resolves it"
    );
    assert_eq!(
        gate(&[locked("half", "2.7.1", "h2", &[]), naga, tool]),
        refused_fuzzing(&[
            "tooling/wgsl/fuzz/Cargo.lock resolves half 2.7.1 (registry) with another checksum than tooling/wgsl/Cargo.lock"
        ]),
        "a package of the diamond refused once"
    );
}

#[test]
fn gives_the_exact_update_toward_the_one_version_of_its_line_and_source_only() {
    let held =
        |entries: &[String]| crate::changes::lock_entries(&lock_of(entries)).unwrap_or_default();
    let key = |name: &str, version: &str, source: &str| {
        (name.to_owned(), version.to_owned(), source.to_owned())
    };
    let half = key("half", "2.7.0", "registry");
    assert_eq!(
        super::followed(
            "tooling/wgsl",
            &half,
            &held(&[locked("half", "2.7.1", "h1", &[])])
        ),
        "; bring it to 2.7.1 (see: cargo update --manifest-path \"$(git rev-parse \
         --show-toplevel)/tooling/wgsl/Cargo.toml\" -p half@2.7.0 --precise 2.7.1)",
        "one version of its release line, from its source: the command, older or newer"
    );
    assert_eq!(
        super::followed(
            "tooling/wgsl/fuzz",
            &key("half", "2.7.2", "registry"),
            &held(&[locked("half", "2.7.1", "h1", &[])])
        ),
        "; bring it to 2.7.1 (see: cargo update --manifest-path \"$(git rev-parse \
         --show-toplevel)/tooling/wgsl/fuzz/Cargo.toml\" -p half@2.7.2 --precise 2.7.1)",
        "a newer version brought down, in the workspace named"
    );
    for (entries, at, why) in [
        (
            vec![
                locked("half", "2.7.1", "h1", &[]),
                locked("half", "2.6.0", "h2", &[]),
            ],
            &half,
            "two versions to choose from",
        ),
        (
            vec![locked("half", "3.0.0", "h3", &[])],
            &half,
            "another release line, which --precise refuses",
        ),
        (
            vec![locked("half", "2.7.1", "", &[])],
            &half,
            "another source",
        ),
        (
            vec![locked("hexf-parse", "0.2.1", "x1", &[])],
            &half,
            "none of it",
        ),
        (
            vec![locked("half", "2.7.1", "h1", &[])],
            &key("half", "0.2.0", "registry"),
            "a line of a zero major version",
        ),
    ] {
        assert_eq!(
            super::followed("tooling/wgsl", at, &held(&entries)),
            "",
            "{why}"
        );
    }
}

#[test]
fn says_each_lock_the_fuzzing_versions_gate_cannot_read() {
    let broken = "version = 4\n\n[[package]]\nname = \"naga\"\n";
    assert_eq!(
        crate::fuzz_versions_gate(broken, broken, broken),
        Err(Failure {
            summary: "the WGSL fuzzing workspace builds the WGSL tools' wgsl-test, and the \
                      packages beneath it: 3 problems, listed above"
                .to_owned(),
            details: [
                "Cargo.lock",
                "tooling/wgsl/Cargo.lock",
                "tooling/wgsl/fuzz/Cargo.lock"
            ]
            .map(|lock| {
                format!(
                    "{lock} is not as Cargo writes it: it ends where `version = \"…\"` is \
                         expected"
                )
            })
            .to_vec(),
            usage: false,
        }),
        "an entry without its version, in each lock, said"
    );
}

#[test]
fn refuses_a_configuration_of_the_tools_below_the_root() {
    let paths =
        |listed: &[&str]| -> Vec<String> { listed.iter().map(|&path| path.to_owned()).collect() };
    assert_eq!(
        crate::nested_tool_configs_gate(&paths(&[
            ".cargo/config.toml",
            "clippy.toml",
            "rust-toolchain.toml",
            "rustfmt.toml",
        ])),
        Ok(()),
        "the root's"
    );
    assert_eq!(
        crate::nested_tool_configs_gate(&paths(&[
            "clippy.toml",
            "tooling/wgsl/clippy.toml",
            "crates/visual-gpu/.cargo/config.toml",
        ])),
        crate::steps::verdict(
            "the tools read their configuration from the root only",
            vec![
                "tooling/wgsl/clippy.toml would replace the root's configuration below it: move its settings into the root's file, then remove it"
                    .to_owned(),
                "crates/visual-gpu/.cargo/config.toml would replace the root's configuration \
                 below it: move its settings into the root's file, then remove it"
                    .to_owned(),
            ],
        ),
        "a workspace apart's own, each said"
    );
    assert_eq!(
        crate::TOOL_CONFIGS,
        [
            "*clippy.toml",
            "*rustfmt.toml",
            "*rust-toolchain",
            "*rust-toolchain.toml",
            "*.cargo/config.toml",
            "*.cargo/config",
        ],
        "Clippy's, rustfmt's, rustup's and Cargo's, each name they read"
    );
}

#[test]
fn lists_every_tool_configuration_at_any_depth_hidden_or_not_with_real_git() {
    // A repository of its own: the tests also run from copies without git history.
    let root = scratch("tool-configs");
    let configs = [
        ".clippy.toml",
        "a/b/.clippy.toml",
        "a/clippy.toml",
        "clippy.toml",
        "a/.rustfmt.toml",
        "a/rustfmt.toml",
        "a/rust-toolchain",
        "a/b/rust-toolchain.toml",
        "a/.cargo/config",
        "a/.cargo/config.toml",
    ];
    for file in configs
        .iter()
        .chain(&["a/clippy.json", "a/cargo/config.toml"])
    {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().expect("a file in the repository"))
            .expect("its directory");
        std::fs::write(path, "").expect("a configuration file");
    }
    let _init = crate::tests::hermetic_git(&root, &["init", "--quiet"]);
    let _add = crate::tests::hermetic_git(&root, &["add", "."]);
    let mut listed = system(root.path())
        .tracked(&crate::TOOL_CONFIGS)
        .expect("git lists the files");
    listed.sort();
    let mut expected = configs.map(str::to_owned).to_vec();
    expected.sort();
    assert_eq!(
        listed, expected,
        "Clippy's hidden name at the root and below it, each tool's at any depth; no other \
         name, nor a Cargo configuration outside a `.cargo` directory"
    );
}

#[test]
fn names_each_manifest_of_a_workspace_apart_it_cannot_read() {
    for manifest in ["crates/visual-gpu/Cargo.toml", "tooling/wgsl/Cargo.toml"] {
        let mut fake = passing();
        drop(fake.files.remove(manifest));
        assert_eq!(
            crate::actions::run_action(
                &crate::Action::CargoConfigGate,
                &mut fake,
                &mut Vec::new(),
                &mut None,
            ),
            Err(Failure {
                summary: format!("cannot read {manifest}: missing"),
                details: vec![],
                usage: false,
            }),
            "{manifest} unread, named"
        );
    }
}

#[test]
fn requires_the_tools_it_names_with_what_each_needs_and_reads_no_other_answer() {
    use crate::ToolId::{Cargo, Fuzz, Git, Grep, Miri, Nightly, Node, Pnpm, Rustc};
    let of = |used: &[crate::ToolId]| {
        crate::Preflight::of(used, crate::GpuDriver::Unneeded, crate::Windows::Accepted)
    };
    assert_eq!(of(&[Pnpm]).tools(), [Node, Pnpm], "pnpm runs on Node.js");
    assert_eq!(
        of(&[Miri, Git, Miri]).tools(),
        [Git, Cargo, Nightly, Miri, Rustc],
        "Miri on the nightly toolchain, Cargo and its compiler, each once, in the order of the \
         tools"
    );
    assert_eq!(
        of(&[Fuzz]).tools(),
        [Cargo, Nightly, Fuzz, Rustc],
        "cargo-fuzz builds with the nightly toolchain"
    );
    assert_eq!(of(&[]).tools(), [], "nothing used, nothing required");
    assert_eq!(
        crate::Preflight::every().tools(),
        crate::TOOLS.map(|tool| tool.id),
        "every command's: every tool"
    );
    // Every tool but git, grep, Cargo and the compiler missing: a part that runs only them,
    // on Windows, passes.
    // The answers of the tools each preflight requires, in their order: git, grep, Cargo and
    // the compiler installed, Node.js and pnpm missing.
    let installed = |program: &str, args: &[&str]| Ok(tool_answer(program, args.first().copied()));
    let missing = |line: &str| {
        Err(CommandFailure {
            line: line.to_owned(),
            failed: Failed::NotStarted("not found".to_owned()),
        })
    };
    let windows = crate::Environment {
        os: "windows",
        ..CLEAN
    };
    assert_eq!(
        preflight_gate(
            &mut in_order(&[
                installed("git", &["--version"]),
                installed("grep", &["--version"]),
                installed("cargo", &["--version"]),
                installed("rustc", &["--version"]),
            ]),
            "22.23.4",
            TOOLCHAIN,
            MANIFEST,
            &windows,
            &of(&[Git, Grep, Cargo]),
            crate::MutationRun::Absent
        ),
        Ok(()),
        "only the tools it requires asked, on Windows where it accepts it"
    );
    assert_eq!(
        preflight_gate(
            &mut in_order(&[
                installed("git", &["--version"]),
                installed("grep", &["--version"]),
                missing("node --version"),
                missing("pnpm --version"),
            ]),
            "22.23.4",
            TOOLCHAIN,
            MANIFEST,
            &windows,
            &of(&[Git, Grep, Pnpm]),
            crate::MutationRun::Absent
        ),
        found(
            "the checks cannot run here",
            &[
                "cannot run `node --version`: not found; to install: install the Node.js \
                 release of .node-version (fnm, nvm and volta read it)"
                    .to_owned(),
                "cannot run `pnpm --version`: not found; to install: corepack enable (which \
                 gives the pnpm release packageManager names in package.json)"
                    .to_owned(),
            ]
        ),
        "a tool it requires, and what that tool needs, each refused when missing"
    );
}
