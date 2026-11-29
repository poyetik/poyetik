//! Tests of the tied versions gate: each pin more than one file states is its source's.

use super::{install_command, node_types_line, tied_versions_gate, toolchain_targets_line};
use crate::tests::found;

/// The toolchain line of the pins as written out, apart from the code that derives it.
const TARGETS: &str = "targets = [\"aarch64-apple-darwin\", \"x86_64-unknown-linux-gnu\", \"wasm32-unknown-unknown\", \"thumbv7em-none-eabihf\"]";

/// The catalog line of the Node.js types, written out.
const TYPES: &str = "  \"@types/node\": \"~22.18.0\"";

/// The install command of the Cargo tools, written out.
const COMMAND: &str = "cargo install --locked cargo-llvm-cov@0.9.1 cargo-mutants@27.1.0 cargo-deny@0.20.2 cargo-nextest@0.9.152";

/// A toolchain file installing the portability targets.
fn toolchain() -> String {
    format!("[toolchain]\nchannel = \"1.99.1\"\n{TARGETS}\n")
}

/// A pnpm workspace pinning the types in its catalog, after other keys.
fn workspace() -> String {
    format!(
        "packages:\n  - \"apps/*\"\n# The tools.\ncatalog:\n  \"vitest\": \"^5.1.0\"\n{TYPES}\n"
    )
}

/// A README giving the install command.
fn readme() -> String {
    format!("# Poyetik\n\n- `{COMMAND}` (the exact versions the checks require).\n")
}

/// A manifest naming the types through the catalog, and one naming none.
fn packages() -> Vec<(String, String)> {
    vec![
        (
            "a/package.json".to_owned(),
            r#"{"devDependencies": {"@types/node": "catalog:", "vitest": "^5.1.0"}}"#.to_owned(),
        ),
        ("b/package.json".to_owned(), r#"{"name": "b"}"#.to_owned()),
    ]
}

/// The toolchain's problem, as the gate words it.
fn toolchain_problem() -> String {
    format!("rust-toolchain.toml must install exactly PORTABILITY_TARGETS, on one line: {TARGETS}")
}

/// The catalog's problem, as the gate words it.
fn types_problem() -> String {
    format!(
        "pnpm-workspace.yaml must pin @types/node once, in its catalog, to the types of \
         NODE_FLOOR: {}",
        TYPES.trim_start()
    )
}

/// The README's problem, as the gate words it.
fn readme_problem() -> String {
    format!(
        "README.md must give the Cargo tools at the versions of PINNED_TOOLS, on each line \
         that installs them: `{COMMAND}`"
    )
}

/// The gate's verdict of one problem.
fn one(problem: String) -> Result<(), crate::steps::Failure> {
    found("the pins and their sources", &[problem])
}

#[test]
fn derives_each_pin_as_written_out() {
    assert_eq!(toolchain_targets_line(), TARGETS, "the portability targets");
    assert_eq!(node_types_line(), TYPES, "the types of the Node.js floor");
    assert_eq!(install_command(), COMMAND, "the pinned Cargo tools");
}

#[test]
fn accepts_each_pin_at_its_source() {
    assert_eq!(
        tied_versions_gate(&toolchain(), &workspace(), &packages(), &readme()),
        Ok(()),
        "every pin is its source's"
    );
}

#[test]
fn refuses_a_toolchain_installing_other_targets_or_in_another_form() {
    let other_order = "targets = [\"x86_64-unknown-linux-gnu\", \"aarch64-apple-darwin\", \"wasm32-unknown-unknown\", \"thumbv7em-none-eabihf\"]";
    let fewer = "targets = [\"aarch64-apple-darwin\", \"x86_64-unknown-linux-gnu\", \"wasm32-unknown-unknown\"]";
    let commented = format!("{TARGETS} # the four");
    let indented = format!("  {TARGETS}");
    for (case, toolchain) in [
        ("none", "[toolchain]\nchannel = \"1.99.1\"\n".to_owned()),
        ("another order", toolchain().replace(TARGETS, other_order)),
        ("one fewer", toolchain().replace(TARGETS, fewer)),
        (
            "a comment after it",
            toolchain().replace(TARGETS, &commented),
        ),
        ("indented", toolchain().replace(TARGETS, &indented)),
        ("twice", format!("{}{TARGETS}\n", toolchain())),
        (
            "a second key opening alike",
            format!("{}targets.extra = []\n", toolchain()),
        ),
    ] {
        assert_eq!(
            tied_versions_gate(&toolchain, &workspace(), &packages(), &readme()),
            one(toolchain_problem()),
            "{case}"
        );
    }
}

#[test]
fn refuses_types_away_from_the_floor_or_out_of_the_catalog() {
    let newer = "  \"@types/node\": \"~24.3.0\"";
    let caret = "  \"@types/node\": \"^22.18.0\"";
    let unquoted = "  @types/node: \"~22.18.0\"";
    for (case, workspace) in [
        ("none", workspace().replace(&format!("{TYPES}\n"), "")),
        ("newer", workspace().replace(TYPES, newer)),
        ("a caret range", workspace().replace(TYPES, caret)),
        ("an unquoted key", workspace().replace(TYPES, unquoted)),
        ("twice", format!("{}{TYPES}\n", workspace())),
        (
            "an override besides",
            format!(
                "{}overrides:\n  \"@types/node\": \"~22.18.0\"\n",
                workspace()
            ),
        ),
        (
            "under another key",
            workspace().replace("catalog:\n", "overrides:\n"),
        ),
    ] {
        assert_eq!(
            tied_versions_gate(&toolchain(), &workspace, &packages(), &readme()),
            one(types_problem()),
            "{case}"
        );
    }
}

#[test]
fn finds_the_catalog_whatever_stands_between_its_key_and_the_types() {
    // Comments and blank lines in the block do not end it, and a comment naming the types
    // is no pin of them.
    let spaced = workspace().replace(
        "catalog:\n",
        "catalog:\n# @types/node follows the floor.\n\n  \"react\": \"^19.0.0\"\n",
    );
    assert_eq!(
        tied_versions_gate(&toolchain(), &spaced, &packages(), &readme()),
        Ok(()),
        "a commented catalog"
    );
}

#[test]
fn refuses_a_package_naming_the_types_outside_the_catalog_in_each_field() {
    for field in [
        "dependencies",
        "devDependencies",
        "optionalDependencies",
        "peerDependencies",
    ] {
        for range in [r#""~24.3.0""#, r#""catalog:other""#, "1"] {
            let mut manifests = packages();
            manifests.push((
                "c/package.json".to_owned(),
                format!(r#"{{"{field}": {{"@types/node": {range}}}}}"#),
            ));
            assert_eq!(
                tied_versions_gate(&toolchain(), &workspace(), &manifests, &readme()),
                one(format!(
                    "c/package.json: {field} names @types/node at another range than the \
                     catalog's: \"@types/node\": \"catalog:\""
                )),
                "{field} at {range}"
            );
        }
        let mut through = packages();
        through.push((
            "c/package.json".to_owned(),
            format!(r#"{{"{field}": {{"@types/node": "catalog:"}}}}"#),
        ));
        assert_eq!(
            tied_versions_gate(&toolchain(), &workspace(), &through, &readme()),
            Ok(()),
            "{field} through the catalog"
        );
    }
}

#[test]
fn reads_no_types_in_a_manifest_that_is_no_json() {
    // The release gate refuses such a manifest; this gate finds no range in it.
    let mut manifests = packages();
    manifests.push(("c/package.json".to_owned(), "{\"@types/node\": ".to_owned()));
    assert_eq!(
        tied_versions_gate(&toolchain(), &workspace(), &manifests, &readme()),
        Ok(()),
        "nothing to read"
    );
}

#[test]
fn refuses_a_readme_installing_other_versions_or_none() {
    let older = COMMAND.replace("cargo-mutants@27.1.0", "cargo-mutants@27.0.0");
    let fewer = COMMAND.replace(" cargo-nextest@0.9.152", "");
    for (case, readme) in [
        ("none", "# Poyetik\n".to_owned()),
        ("an older pin", readme().replace(COMMAND, &older)),
        ("one tool fewer", readme().replace(COMMAND, &fewer)),
        (
            "no code quotes",
            readme().replace(&format!("`{COMMAND}`"), COMMAND),
        ),
        (
            "a second line of other versions",
            format!("{}- `{older}`\n", readme()),
        ),
    ] {
        assert_eq!(
            tied_versions_gate(&toolchain(), &workspace(), &packages(), &readme),
            one(readme_problem()),
            "{case}"
        );
    }
    assert_eq!(
        tied_versions_gate(
            &toolchain(),
            &workspace(),
            &packages(),
            &format!("{}Or again: `{COMMAND}`.\n", readme())
        ),
        Ok(()),
        "every line installing them gives the pins"
    );
}

#[test]
fn reports_every_pin_away_from_its_source_at_once() {
    let mut manifests = packages();
    manifests.push((
        "c/package.json".to_owned(),
        r#"{"devDependencies": {"@types/node": "~24.3.0"}}"#.to_owned(),
    ));
    assert_eq!(
        tied_versions_gate("[toolchain]\n", "catalog:\n", &manifests, "# Poyetik\n"),
        found(
            "the pins and their sources",
            &[
                toolchain_problem(),
                types_problem(),
                "c/package.json: devDependencies names @types/node at another range than the \
                 catalog's: \"@types/node\": \"catalog:\""
                    .to_owned(),
                readme_problem(),
            ]
        ),
        "four problems"
    );
}
