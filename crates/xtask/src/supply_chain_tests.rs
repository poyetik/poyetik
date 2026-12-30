//! Tests of the supply-chain configuration xtask owns, and its gate.

use crate::Failure;
use crate::tests::{PACKAGE, PNPM, failed, found};

/// The texts of the supply-chain files, in the order of `SUPPLY_CHAIN_FILES`.
/// The policies of the workspaces apart are `gpu_deny_config()`, `wgsl_deny_config()` and
/// `fuzz_deny_config()` there.
fn supply_texts(deny: &str, dependabot: &str, pnpm: &str, package: &str) -> [String; 7] {
    [
        deny.to_owned(),
        dependabot.to_owned(),
        pnpm.to_owned(),
        package.to_owned(),
        crate::gpu_deny_config(),
        crate::wgsl_deny_config(),
        crate::fuzz_deny_config(),
    ]
}

#[test]
fn requires_the_supply_chain_configuration_xtask_defines() {
    let accepted = supply_texts(crate::DENY_CONFIG, crate::DEPENDABOT_CONFIG, PNPM, PACKAGE);
    assert_eq!(
        crate::supply_chain_gate(&accepted, &[]),
        Ok(()),
        "xtask's files, the pnpm keys with comments and values"
    );
    let line_after = |text: &str, line: &str| {
        text.lines()
            .position(|found| found == line)
            .expect("the line")
            .saturating_add(2)
    };
    let policy = "the file is xtask's, so a change of its policy (an exception included) is \
                  a change of xtask";
    let yanked = "yanked = \"deny\"";
    let ignored = crate::DENY_CONFIG.replacen(
        yanked,
        &format!("{yanked}\nignore = [\"RUSTSEC-2099-0001\"]"),
        1,
    );
    let cooldown = "      default-days: 7";
    let shortened = crate::DEPENDABOT_CONFIG.replacen(
        cooldown,
        &format!("{cooldown}\n      semver-patch-days: 0"),
        1,
    );
    assert_eq!(
        crate::supply_chain_gate(&supply_texts(&ignored, &shortened, PNPM, PACKAGE), &[]),
        found(
            "the supply-chain configuration",
            &[
                format!(
                    "deny.toml:{}: `ignore = [\"RUSTSEC-2099-0001\"]`, where xtask's \
                     `DENY_CONFIG` has `unused-ignored-advisory = \"deny\"`: {policy}",
                    line_after(crate::DENY_CONFIG, yanked)
                ),
                format!(
                    ".github/dependabot.yml:{}: `      semver-patch-days: 0`, where xtask's \
                     `DEPENDABOT_CONFIG` has `    commit-message:`: {policy}",
                    line_after(crate::DEPENDABOT_CONFIG, cooldown)
                ),
            ]
        ),
        "an advisory ignored, a cooldown shortened"
    );
    let actions = "  - package-ecosystem: github-actions";
    let without = crate::DEPENDABOT_CONFIG
        .split_once(actions)
        .map(|(kept, _)| kept)
        .expect("the ecosystem");
    let lines = |text: &str| text.split('\n').count();
    assert_eq!(
        crate::supply_chain_gate(
            &supply_texts(
                &format!("{}\n", crate::DENY_CONFIG),
                without.trim_end_matches('\n'),
                PNPM,
                PACKAGE
            ),
            &[]
        ),
        found(
            "the supply-chain configuration",
            &[
                format!(
                    "deny.toml:{}: an empty line, where xtask's `DENY_CONFIG` has the end: \
                     {policy}",
                    lines(crate::DENY_CONFIG).saturating_add(1)
                ),
                format!(
                    ".github/dependabot.yml:{}: the end, where xtask's `DEPENDABOT_CONFIG` has \
                     `{actions}`: {policy}",
                    lines(without)
                ),
            ]
        ),
        "a line more, an ecosystem removed"
    );
}

#[test]
fn reads_the_pnpm_workspace_by_its_top_level_keys() {
    let pnpm = |text: &str| {
        crate::supply_chain_gate(
            &supply_texts(crate::DENY_CONFIG, crate::DEPENDABOT_CONFIG, text, PACKAGE),
            &[],
        )
    };
    let not_accepted = |line: usize, text: &str| {
        format!(
            "pnpm-workspace.yaml:{line}: `{text}`, not a top-level key xtask accepts (packages, \
             minimumReleaseAge, overrides, catalog, nodeLinker, auditConfig, \
             minimumReleaseAgeExclude): a setting of pnpm is a change of xtask"
        )
    };
    assert_eq!(
        pnpm(&format!(
            "{PNPM}onlyBuiltDependencies:\n  - \"x\"\n\"auditConfig\": {{}}\n"
        )),
        found(
            "the supply-chain configuration",
            &[
                not_accepted(12, "onlyBuiltDependencies:"),
                not_accepted(14, "\"auditConfig\": {}"),
            ]
        ),
        "a key xtask has not reviewed, quoted or not"
    );
    assert_eq!(
        pnpm(&format!(
            "{PNPM}minimumReleaseAgeExclude: [x]\nminimumReleaseAgeExclude:\n"
        )),
        found(
            "the supply-chain configuration",
            &[
                "pnpm-workspace.yaml:12: `minimumReleaseAgeExclude: [x]`, where xtask accepts \
                 `minimumReleaseAgeExclude:` alone, its packages on the lines under it"
                    .to_owned(),
                "pnpm-workspace.yaml:13: `minimumReleaseAgeExclude` a second time".to_owned(),
            ]
        ),
        "the exclusions in a flow sequence, and twice"
    );
    assert_eq!(
        pnpm(&format!("{PNPM}minimumReleaseAgeExclude:\n  - x\n")),
        Ok(()),
        "the exclusions' key, whose lines the release-age gate reads"
    );
    assert_eq!(
        pnpm(&format!("{PNPM}- \"tooling/*\"\n")),
        failed(format!(
            "the supply-chain configuration: {}",
            not_accepted(12, "- \"tooling/*\"")
        )),
        "a line of no key at column 0"
    );
    assert_eq!(
        pnpm(&PNPM.replace(
            "minimumReleaseAge: 10080\n",
            "minimumReleaseAge: 0\ncatalog: {}\n"
        )),
        found(
            "the supply-chain configuration",
            &[
                "pnpm-workspace.yaml:5: `minimumReleaseAge: 0`, where xtask requires \
                 `minimumReleaseAge: 10080`"
                    .to_owned(),
                "pnpm-workspace.yaml:11: `catalog` a second time".to_owned(),
            ]
        ),
        "a shorter age, a key twice"
    );
    assert_eq!(
        pnpm(
            &PNPM
                .replace("minimumReleaseAge: 10080\n", "")
                .replace("catalog:\n", "catalog:\n  minimumReleaseAge: 10080\n")
        ),
        failed(
            "the supply-chain configuration: pnpm-workspace.yaml lacks the top-level key \
             `minimumReleaseAge`"
        ),
        "the age moved under another key"
    );
    // Findings F1-1, F11-3 and F17-3 of the fourth deep review of visual block 2 (#34): the
    // layout of `node_modules` is the workspace's, never a user's.
    assert_eq!(
        pnpm(&PNPM.replace("nodeLinker: isolated\n", "nodeLinker: hoisted\n")),
        failed(
            "the supply-chain configuration: pnpm-workspace.yaml:3: `nodeLinker: hoisted`, \
             where xtask requires `nodeLinker: isolated`"
        ),
        "another layout"
    );
    assert_eq!(
        pnpm(&PNPM.replace("nodeLinker: isolated\n", "")),
        failed(
            "the supply-chain configuration: pnpm-workspace.yaml lacks the top-level key \
             `nodeLinker`"
        ),
        "no layout pinned"
    );
    assert_eq!(
        pnpm("{packages: [], minimumReleaseAge: 10080, overrides: {}, catalog: {}}\n"),
        found(
            "the supply-chain configuration",
            &[
                not_accepted(
                    1,
                    "{packages: [], minimumReleaseAge: 10080, overrides: {}, catalog: {}}"
                ),
                "pnpm-workspace.yaml lacks the top-level key `packages`".to_owned(),
                "pnpm-workspace.yaml lacks the top-level key `minimumReleaseAge`".to_owned(),
                "pnpm-workspace.yaml lacks the top-level key `overrides`".to_owned(),
                "pnpm-workspace.yaml lacks the top-level key `catalog`".to_owned(),
                "pnpm-workspace.yaml lacks the top-level key `nodeLinker`".to_owned(),
            ]
        ),
        "a flow mapping"
    );
}

#[test]
fn refuses_pnpm_settings_outside_the_pnpm_workspace() {
    let package = |text: &str, npm_configs: &[String]| {
        crate::supply_chain_gate(
            &supply_texts(crate::DENY_CONFIG, crate::DEPENDABOT_CONFIG, PNPM, text),
            npm_configs,
        )
    };
    assert_eq!(
        package(r#"{"name": "x", "pnpm": {"overrides": {}}}"#, &[]),
        failed(
            "the supply-chain configuration: package.json holds a `pnpm` key, from which pnpm \
             reads settings: they go in pnpm-workspace.yaml, whose keys xtask checks"
        ),
        "settings in the root manifest"
    );
    for not_an_object in ["[]", "{"] {
        assert_eq!(
            package(not_an_object, &[]),
            failed("the supply-chain configuration: package.json is not a JSON object"),
            "{not_an_object}"
        );
    }
    assert_eq!(
        package(PACKAGE, &[".npmrc".to_owned(), "apps/x/.npmrc".to_owned()]),
        found(
            "the supply-chain configuration",
            &[".npmrc", "apps/x/.npmrc"].map(|path| {
                format!(
                    "{path}: an npm configuration file, from which pnpm reads settings \
                     (`minimum-release-age-exclude` …): they go in pnpm-workspace.yaml, whose \
                     keys xtask checks"
                )
            })
        ),
        "every npm configuration file"
    );
    assert_eq!(
        package(
            PACKAGE,
            &[
                ".pnpmfile.cjs".to_owned(),
                "apps/x/.pnpmfile.mjs".to_owned()
            ]
        ),
        found(
            "the supply-chain configuration",
            &[".pnpmfile.cjs", "apps/x/.pnpmfile.mjs"].map(|path| {
                format!(
                    "{path}: a pnpm hooks file, whose code pnpm runs at every install, \
                     rewriting the manifests it resolves (`readPackage`) and its settings \
                     (`updateConfig`): a setting goes in pnpm-workspace.yaml, whose keys xtask \
                     checks"
                )
            })
        ),
        "every pnpm hooks file, in either module form"
    );
}

/// A reason of the audit exception register, as xtask accepts it: the advisory, then its
/// reason, continued on a hanging indent, citing the roadmap step that removes it.
const REASON: &str =
    "# GHSA-fc5q-39xc-vjpf (picomatch): development tools only,\n#   removed by #24 step 152.\n";

/// The audit exceptions of [`REASON`], as xtask accepts them.
const IGNORED: &str = "auditConfig:\n  ignoreGhsas:\n    - GHSA-fc5q-39xc-vjpf\n";

/// The line of [`IGNORED`] that lists the advisory.
const ITEM: &str = "    - GHSA-fc5q-39xc-vjpf\n";

/// The verdict of the supply-chain gate on `text`, xtask's other files as it requires them.
fn workspace(text: &str) -> Result<(), Failure> {
    crate::supply_chain_gate(
        &supply_texts(crate::DENY_CONFIG, crate::DEPENDABOT_CONFIG, text, PACKAGE),
        &[],
    )
}

#[test]
fn accepts_audit_exceptions_each_with_its_reason() {
    assert_eq!(
        workspace(&format!("{REASON}{IGNORED}{PNPM}")),
        Ok(()),
        "one advisory ignored with its reason, the keys after it read as before"
    );
    assert_eq!(
        workspace(&format!(
            "# GHSA-2222-3333-4444 (@scope/glob-2.x_y~z): a reason cited on its first line, #24 \
             step 1.\n{PNPM}\
             auditConfig:\n\n  ignoreGhsas:\n    - GHSA-2222-3333-4444\n\n{REASON}{ITEM}"
        )),
        Ok(()),
        "two advisories, a reason anywhere at column 0, blank lines in the list"
    );
}

#[test]
fn refuses_an_audit_exception_without_its_reason() {
    let unexplained = |at: usize, id: &str| {
        format!(
            "pnpm-workspace.yaml:{at}: `{id}` ignored by pnpm audit without its reason: \
             write `# {id} (<package>): <reason>, removed by #N step M` at column 0"
        )
    };
    assert_eq!(
        workspace(&format!(
            "{PNPM}{REASON}{IGNORED}    - GHSA-2222-3333-4444\n    - GHSA-2222-3333-4444\n"
        )),
        found(
            "the supply-chain configuration",
            &[
                "pnpm-workspace.yaml:18: `GHSA-2222-3333-4444` ignored a second time".to_owned(),
                unexplained(17, "GHSA-2222-3333-4444"),
            ]
        ),
        "an advisory without its reason, an advisory twice"
    );
    assert_eq!(
        workspace(&format!(
            "{PNPM}{REASON}overrides:\n    - GHSA-fc5q-39xc-vjpf\n"
        )),
        found(
            "the supply-chain configuration",
            &[
                "pnpm-workspace.yaml:14: `overrides` a second time".to_owned(),
                unlisted_reason(12),
            ]
        ),
        "a reason for an advisory the audit does not ignore, the same line under another key"
    );
    assert_eq!(
        workspace(&format!("{PNPM}{REASON}{REASON}{IGNORED}")),
        failed(
            "the supply-chain configuration: pnpm-workspace.yaml:14: the reason of \
             `GHSA-fc5q-39xc-vjpf` a second time"
        ),
        "a reason twice"
    );
}

#[test]
fn refuses_a_reason_that_cites_no_step_saying_what_it_did_not_read() {
    let no_step = |at: usize, unread: &str| {
        format!(
            "pnpm-workspace.yaml:{at}: the reason of `GHSA-fc5q-39xc-vjpf` cites no roadmap \
             step (`#N step M`) that removes the exception (a reason is continued on the \
             lines right under it opening with `#  `){unread}"
        )
    };
    for (reason, unread) in [
        (
            "# GHSA-fc5q-39xc-vjpf (picomatch): development tools only.\n",
            "",
        ),
        (
            "# GHSA-fc5q-39xc-vjpf (picomatch): development tools only,\n# removed by #24 step 152.\n",
            "; line 13, `# removed by #24 step 152.`, is not read as its continuation",
        ),
        (
            "# GHSA-fc5q-39xc-vjpf (picomatch): development tools only,\n#  still read,\n#removed by #24 \
             step 152.\n",
            "; line 14, `#removed by #24 step 152.`, is not read as its continuation",
        ),
        (
            "# GHSA-fc5q-39xc-vjpf (picomatch): development tools only, removed by #24.\n",
            "",
        ),
    ] {
        assert_eq!(
            workspace(&format!("{PNPM}{reason}{IGNORED}")),
            failed(format!(
                "the supply-chain configuration: {}",
                no_step(12, unread)
            )),
            "{reason}"
        );
    }
    assert_eq!(
        workspace(&format!(
            "{PNPM}# GHSA-fc5q-39xc-vjpf (picomatch): development tools only.\n# GHSA-2222-3333-4444 (anymatch): \
             another, removed by #24 step 1.\nauditConfig:\n  ignoreGhsas:\n    - \
             GHSA-fc5q-39xc-vjpf\n    - GHSA-2222-3333-4444\n"
        )),
        failed(format!(
            "the supply-chain configuration: {}",
            no_step(12, "")
        )),
        "the next reason is not a continuation left unread"
    );
    let malformed = |at: usize, line: &str| {
        format!(
            "pnpm-workspace.yaml:{at}: `{line}`, where xtask reads a reason as `# GHSA-… \
             (<package>): <reason>`, continued on lines opening with `#  `"
        )
    };
    for line in [
        "# GHSA-fc5q-39xc-vjpf",
        "# GHSA-fc5q-39xc-vjpf:",
        "# GHSA-fc5q-39xc-vjpf: ",
        "# GHSA-fc5q-39xc-vjpf development tools only, removed by #24 step 152.",
        "# GHSA-fc5q-39xc-vjp: development tools only, removed by #24 step 152.",
        "# GHSA-fc5q-39xc-vjp (picomatch): development tools only, removed by #24 step 152.",
        "# GHSA-FC5Q-39XC-VJPF (picomatch): development tools only, removed by #24 step 152.",
        "# GHSA-fc5q-39xc-vjpf: development tools only, removed by #24 step 152.",
        "# GHSA-fc5q-39xc-vjpf (picomatch) development tools only, removed by #24 step 152.",
        "# GHSA-fc5q-39xc-vjpf (): development tools only, removed by #24 step 152.",
        "# GHSA-fc5q-39xc-vjpf (pico match): development tools only, removed by #24 step 152.",
        "# GHSA-fc5q-39xc-vjpf (Picomatch): development tools only, removed by #24 step 152.",
        "# GHSA-fc5q-39xc-vjpf (@Scope/glob): development tools only, removed by #24 step 152.",
        "# GHSA-fc5q-39xc-vjpf (@scope/Glob): development tools only, removed by #24 step 152.",
        "# GHSA-fc5q-39xc-vjpf (@scope): development tools only, removed by #24 step 152.",
        "# GHSA-fc5q-39xc-vjpf(picomatch): development tools only, removed by #24 step 152.",
        "# GHSA-fc5q-39xc-vjpf (picomatch: development tools only, removed by #24 step 152.",
    ] {
        assert_eq!(
            workspace(&format!("{PNPM}{line}\n{REASON}{IGNORED}")),
            failed(format!(
                "the supply-chain configuration: {}",
                malformed(12, line)
            )),
            "{line}"
        );
    }
}

#[test]
fn accepts_audit_settings_in_their_one_form() {
    let refused = |at: usize, line: &str| {
        format!(
            "pnpm-workspace.yaml:{at}: `{line}`, not a line xtask accepts under `auditConfig` \
             (`  ignoreGhsas:`, then one `    - GHSA-…` per advisory): a setting of pnpm is a \
             change of xtask"
        )
    };
    assert_eq!(
        workspace(&format!(
            "{PNPM}{REASON}auditConfig:\n    - GHSA-fc5q-39xc-vjpf\n  ignoreGhsas:\n{ITEM}"
        )),
        failed(format!(
            "the supply-chain configuration: {}",
            refused(15, "    - GHSA-fc5q-39xc-vjpf")
        )),
        "an advisory before the list"
    );
    let empty = "pnpm-workspace.yaml: `auditConfig` ignores no advisory: remove the key, \
                 absent while the register of exceptions is empty";
    assert_eq!(
        workspace(&format!(
            "{PNPM}{REASON}auditConfig: {{ignoreGhsas: [GHSA-fc5q-39xc-vjpf]}}\n"
        )),
        found(
            "the supply-chain configuration",
            &[
                "pnpm-workspace.yaml:14: `auditConfig: {ignoreGhsas: [GHSA-fc5q-39xc-vjpf]}`, \
                 where xtask accepts `auditConfig:` alone, its advisories on the lines under it"
                    .to_owned(),
                unlisted_reason(12),
                empty.to_owned(),
            ]
        ),
        "a flow mapping"
    );
    assert_eq!(
        workspace(&format!("{PNPM}auditConfig:\n  ignoreGhsas:\n")),
        failed(format!("the supply-chain configuration: {empty}")),
        "an empty list"
    );
    assert_eq!(
        workspace(&format!("{PNPM}{REASON}{IGNORED}{IGNORED}")),
        found(
            "the supply-chain configuration",
            &[
                "pnpm-workspace.yaml:17: `auditConfig` a second time".to_owned(),
                refused(18, "  ignoreGhsas:"),
                "pnpm-workspace.yaml:19: `GHSA-fc5q-39xc-vjpf` ignored a second time".to_owned(),
            ]
        ),
        "the key twice"
    );
}

#[test]
fn refuses_each_kind_of_line_under_audit_settings_saying_what_it_is() {
    let refused = |at: usize, line: &str| {
        format!(
            "pnpm-workspace.yaml:{at}: `{line}`, not a line xtask accepts under `auditConfig` \
             (`  ignoreGhsas:`, then one `    - GHSA-…` per advisory): a setting of pnpm is a \
             change of xtask"
        )
    };
    let comment = |line: &str| {
        format!(
            "pnpm-workspace.yaml:17: `{line}`, a comment under `auditConfig`: a reason is \
             written at column 0, `# <id> (<package>): <reason>`, continued on lines opening \
             with `#  `"
        )
    };
    let not_github = |line: &str| {
        format!(
            "pnpm-workspace.yaml:17: `{line}`, an advisory id not as GitHub writes it: \
             `GHSA-` then three groups of four characters of `23456789cfghjmpqrvwx`, lower \
             case, joined by `-`"
        )
    };
    for (line, problem) in [
        (
            "    - GHSA-FC5Q-39XC-VJPF",
            not_github("    - GHSA-FC5Q-39XC-VJPF"),
        ),
        (
            "    - \"GHSA-fc5q-39xc-vjpf\"",
            not_github("    - \"GHSA-fc5q-39xc-vjpf\""),
        ),
        (
            "    - GHSA-fc5q-39xc-vjp",
            not_github("    - GHSA-fc5q-39xc-vjp"),
        ),
        (
            "    - GHSA-fc5q-39xc-vjpff",
            not_github("    - GHSA-fc5q-39xc-vjpff"),
        ),
        (
            "    - GHSA-fc5q-39xc-vjp1",
            not_github("    - GHSA-fc5q-39xc-vjp1"),
        ),
        (
            "    - GHSA-fc5q-39xc_vjpf",
            not_github("    - GHSA-fc5q-39xc_vjpf"),
        ),
        (
            "    - GHSA-fc5q-39x-cvjpf",
            not_github("    - GHSA-fc5q-39x-cvjpf"),
        ),
        (
            "    - GHSB-fc5q-39xc-vjpf",
            not_github("    - GHSB-fc5q-39xc-vjpf"),
        ),
        ("    - CVE-2099-0001", not_github("    - CVE-2099-0001")),
        ("  ignoreGhsas:", refused(17, "  ignoreGhsas:")),
        ("  ignoreCves:", refused(17, "  ignoreCves:")),
        ("  # A comment.", comment("  # A comment.")),
        (
            "    - GHSA-fc5q-39xc-vjpf # picomatch",
            comment("    - GHSA-fc5q-39xc-vjpf # picomatch"),
        ),
        (
            "   ",
            "pnpm-workspace.yaml:17: a line of spaces under `auditConfig`: leave it empty"
                .to_owned(),
        ),
    ] {
        assert_eq!(
            workspace(&format!("{PNPM}{REASON}{IGNORED}{line}\n")),
            failed(format!("the supply-chain configuration: {problem}")),
            "{line}"
        );
    }
}

/// The problem of the reason of [`REASON`] at line `at` when `auditConfig` ignores nothing.
fn unlisted_reason(at: usize) -> String {
    format!(
        "pnpm-workspace.yaml:{at}: the reason of `GHSA-fc5q-39xc-vjpf`, which `auditConfig` \
         does not ignore: an exception's reason goes with it"
    )
}

#[test]
fn derives_the_gpu_workspace_policy_from_the_root_one() {
    let gpu = crate::gpu_deny_config();
    assert!(gpu.starts_with(crate::GPU_DENY_HEADER), "its own header");
    assert!(
        gpu.ends_with(crate::GPU_DENY_EXCEPTIONS),
        "its exceptions last"
    );
    assert!(
        !gpu.contains("crate = \"libm\"") && crate::DENY_CONFIG.contains("crate = \"libm\""),
        "without the root's libm ban"
    );
    let shared = |text: &str| {
        text.lines()
            .filter(|line| !line.starts_with('#') && !line.contains("libm") && !line.is_empty())
            .take_while(|line| !line.starts_with("[[licenses.exceptions]]"))
            .filter(|line| !matches!(*line, "[[bans.features]]" | "exact = true" | "allow = []"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        shared(&gpu),
        shared(crate::DENY_CONFIG),
        "every other line the root's"
    );
    let mut texts = supply_texts(crate::DENY_CONFIG, crate::DEPENDABOT_CONFIG, PNPM, PACKAGE);
    texts[4] = format!("{gpu}# an exception added\n");
    assert_eq!(
        crate::supply_chain_gate(&texts, &[]),
        failed(
            "the supply-chain configuration: crates/visual-gpu/deny.toml:57: `# an exception added`, where xtask's `gpu_deny_config` has an empty line: the file is xtask's, so a change of its policy (an exception included) is a change of xtask"
        ),
        "names the GPU workspace's file and what xtask derives"
    );
}

#[test]
fn derives_the_wgsl_tools_policy_from_the_root_one() {
    let wgsl = crate::wgsl_deny_config();
    assert!(wgsl.starts_with(crate::WGSL_DENY_HEADER), "its own header");
    assert!(
        wgsl.ends_with(crate::WGSL_DENY_EXCEPTIONS),
        "its exceptions last"
    );
    assert!(
        !wgsl.contains("crate = \"libm\""),
        "without the root's libm ban"
    );
    let body = |text: &str, header: &str| text.strip_prefix(header).map(str::to_owned);
    assert_eq!(
        body(&wgsl, crate::WGSL_DENY_HEADER).and_then(|rest| rest
            .strip_suffix(crate::WGSL_DENY_EXCEPTIONS)
            .map(str::to_owned)),
        body(&crate::gpu_deny_config(), crate::GPU_DENY_HEADER).and_then(|rest| rest
            .strip_suffix(crate::GPU_DENY_EXCEPTIONS)
            .map(str::to_owned)),
        "the same root's policy as the GPU workspace's, between its header and exceptions"
    );
    let mut texts = supply_texts(crate::DENY_CONFIG, crate::DEPENDABOT_CONFIG, PNPM, PACKAGE);
    texts[5] = format!("{wgsl}# an exception added\n");
    assert_eq!(
        crate::supply_chain_gate(&texts, &[]),
        Err(Failure {
            summary: "the supply-chain configuration: tooling/wgsl/deny.toml:56: `# an exception \
                      added`, where xtask's `wgsl_deny_config` has an empty line: the file is \
                      xtask's, so a change of its policy (an exception included) is a change of \
                      xtask"
                .to_owned(),
            details: vec![],
            usage: false,
        }),
        "names the WGSL tools' file and what xtask derives"
    );
}

#[test]
fn derives_the_fuzzing_policy_from_the_wgsl_tools_one() {
    let fuzz = crate::fuzz_deny_config();
    assert!(fuzz.starts_with(crate::FUZZ_DENY_HEADER), "its own header");
    assert_eq!(
        fuzz.strip_prefix(crate::FUZZ_DENY_HEADER)
            .and_then(|rest| rest.strip_suffix(crate::FUZZ_DENY_EXCEPTIONS))
            .map(str::to_owned),
        crate::wgsl_deny_config()
            .strip_prefix(crate::WGSL_DENY_HEADER)
            .map(str::to_owned),
        "the WGSL tools' policy, then libFuzzer's exception"
    );
    assert_eq!(
        crate::FUZZ_DENY_EXCEPTIONS
            .lines()
            .filter(|line| line.starts_with("crate = ") || line.starts_with("allow = "))
            .collect::<Vec<_>>(),
        ["crate = \"libfuzzer-sys\"", "allow = [\"NCSA\"]"],
        "NCSA for libFuzzer's crate alone (the maintainer's decision, 2026-11-26)"
    );
    let mut texts = supply_texts(crate::DENY_CONFIG, crate::DEPENDABOT_CONFIG, PNPM, PACKAGE);
    texts[6] = fuzz.replace("crate = \"libfuzzer-sys\"", "crate = \"cc\"");
    let line = fuzz
        .lines()
        .position(|line| line == "crate = \"libfuzzer-sys\"")
        .expect("its exception")
        .saturating_add(1);
    assert_eq!(
        crate::supply_chain_gate(&texts, &[]),
        failed(format!(
            "the supply-chain configuration: tooling/wgsl/fuzz/deny.toml:{line}: `crate = \"cc\"`, \
             where xtask's `fuzz_deny_config` has `crate = \"libfuzzer-sys\"`: the file is \
             xtask's, so a change of its policy (an exception included) is a change of xtask"
        )),
        "another crate allowed NCSA, refused in the fuzzing workspace's file"
    );
}

#[test]
fn proposes_the_updates_of_every_cargo_workspace() {
    let cargo = crate::DEPENDABOT_CONFIG
        .split("  - package-ecosystem: ")
        .find(|entry| entry.starts_with("cargo\n"))
        .expect("a cargo entry");
    for workspace in crate::Checked::ALL {
        let dir = workspace.dir().trim_start_matches('.');
        assert!(
            cargo.contains(&format!("\n      - /{dir}\n")),
            "{workspace:?}'s lockfile, {dir}: {cargo}"
        );
    }
}

#[test]
fn requires_the_gpu_workspace_to_build_the_cpu_reference_as_the_root() {
    let root = "visual-boxes v0.6.0 (/r/crates/visual-boxes)\nvisual-core feature \"default\" (command-line)\nvisual-core v0.6.0 (/r/crates/visual-core)\n\nvisual-core v0.6.0 (/r/crates/visual-core)\n";
    let gpu = root.replace(" (command-line)", "");
    assert_eq!(
        crate::cpu_reference_gate(root, &gpu),
        Ok(()),
        "the same crates, versions and features: a feature named on the command line at the \
         root is a dependency's in the GPU workspace"
    );
    for (edited, what) in [
        (
            gpu.replace(
                "visual-core v0.6.0 (/r/crates/visual-core)\n\n",
                "visual-core v0.6.0 (/r/crates/visual-core)\nlibm feature \"arch\"\nlibm v0.2.16\n\n",
            ),
            "a dependency, with a feature the GPU's tree turns on",
        ),
        (gpu.replace("v0.6.0", "v0.6.1"), "another version"),
    ] {
        assert_eq!(
            crate::cpu_reference_gate(root, &edited),
            Err(Failure {
                summary: "the GPU workspace builds the CPU reference (visual-core, \
                          visual-boxes) otherwise than the root, so that its tests would \
                          compare the GPU's images with another reference than the shipped \
                          one"
                    .to_owned(),
                details: vec![
                    "the root's tree:".to_owned(),
                    root.to_owned(),
                    "the GPU workspace's tree:".to_owned(),
                    edited.clone(),
                ],
                usage: false,
            }),
            "{what}"
        );
    }
    assert_eq!(
        crate::cpu_reference_command(crate::CargoWorkspace::Apart(crate::ApartWorkspace::Gpu))
            .line(),
        "cargo tree --manifest-path crates/visual-gpu/Cargo.toml -e normal,features --locked \
         --prefix none --package visual-core --package visual-boxes",
        "the shipped dependencies and their features, the same in each workspace"
    );
}

#[test]
fn requires_the_cpu_reference_to_have_no_dependency_nor_feature_to_unify() {
    // The trees compared are the reference built alone in each workspace, never as the GPU
    // workspace's tests build it beside wgpu: equal only because nothing can be unified.
    // So the reference holds nothing to unify, which a dependency or a feature would break.
    let root = "visual-boxes v0.6.0 (/r/crates/visual-boxes)\nvisual-core feature \"default\" (command-line)\nvisual-core v0.6.0 (/r/crates/visual-core)\n\nvisual-core v0.6.0 (/r/crates/visual-core)\n";
    for (line, what) in [
        ("libm v0.2.16", "a dependency"),
        ("libm feature \"arch\"", "a dependency's feature"),
        (
            "visual-core feature \"fast\" (command-line)",
            "a feature of the reference beyond its implicit default",
        ),
        (
            "visual-core-simd v0.1.0 (/r/crates/visual-core-simd)",
            "a crate named alike",
        ),
        ("visual-core v0.6.0", "a crate from no path"),
        (
            "visual-core v0.6.0 (/r/crates/visual-core",
            "a path not closed",
        ),
        (
            "visual-core v0.6.0 /r/crates/visual-core)",
            "a path not opened",
        ),
    ] {
        let edited = root.replace(
            "visual-core v0.6.0 (/r/crates/visual-core)\n\n",
            &format!("visual-core v0.6.0 (/r/crates/visual-core)\n{line}\n\n"),
        );
        assert_eq!(
            crate::cpu_reference_gate(&edited, &edited),
            Err(Failure::from(format!(
                "the CPU reference (visual-core, visual-boxes) holds `{line}`: its trees are \
                 compared built alone in each workspace, never as the GPU workspace's tests \
                 build it, so the reference may have no dependency nor feature to unify; \
                 compare the GPU workspace's unified build (cargo metadata) before adding one"
            ))),
            "{what}, even when both trees agree"
        );
    }
}

/// A pnpm workspace excluding `cross-spawn` from the release age with its reason (`reason`,
/// the comment lines before the key), the register of exclusions `listed` and the overrides
/// `overrides`, xtask's other keys as [`PNPM`] has them.
fn excluding(reason: &str, listed: &str, overrides: &str) -> String {
    format!(
        "packages:\n  - \"apps/*\"\nminimumReleaseAge: 10080\nnodeLinker: isolated\n\
         \noverrides:\n{overrides}\ncatalog:\n  \"vitest\": \"^5.1.0\"\n\n{reason}\
         minimumReleaseAgeExclude:\n{listed}"
    )
}

/// The reason of [`excluding`]'s exclusion, as xtask accepts it: the advisory the release
/// fixes, then its reason, continued on a hanging indent.
const FIXES: &str = "# cross-spawn fixes GHSA-ghv9-86vm-4v8m: command injection on Windows\n\
                     #   through batch files, fixed only in releases younger than a week.\n";

/// The register of [`excluding`]'s exclusion, as xtask accepts it.
const LISTED: &str = "  - cross-spawn\n";

/// The overrides of [`excluding`], pinning the excluded package to one version.
const PINNED: &str = "  \"qs\": \"^6.16.1\"\n  \"cross-spawn\": \"7.1.2\"\n";

/// A pnpm lock file resolving `cross-spawn` to `package` under `packages` and to `snapshot`
/// under `snapshots`, beside a scoped package.
fn locked(package: &str, snapshot: &str) -> String {
    format!(
        "lockfileVersion: '9.0'\n\npackages:\n\n  cross-spawn@{package}:\n    resolution: \
         {{integrity: sha512-x}}\n\n  '@scope/cross-spawn@1.0.0':\n    resolution: \
         {{integrity: sha512-y}}\n\nsnapshots:\n\n  cross-spawn@{snapshot}:\n    \
         dependencies:\n      which: 2.0.2\n\n  eslint@10.14.0(jiti@2.6.1):\n    \
         dependencies:\n      cross-spawn: {snapshot}\n"
    )
}

#[test]
fn accepts_a_release_age_exclusion_with_its_reason_pinned_and_locked() {
    let lock = locked("7.1.2", "7.1.2");
    assert_eq!(
        crate::release_age_exclusions_gate(&excluding(FIXES, LISTED, PINNED), &lock),
        Ok(()),
        "an exclusion in its one form"
    );
    assert_eq!(
        crate::release_age_exclusions_gate(PNPM, ""),
        Ok(()),
        "no exclusion: nothing read, the lock file included"
    );
    assert_eq!(
        crate::release_age_exclusions_gate(
            &excluding(
                &format!("{FIXES}# @scope/b-c fixes GHSA-2345-6789-cfgh: a fix.\n"),
                "  - cross-spawn\n\n  - \"@scope/b-c\"\n",
                &format!("{PINNED}  \"@scope/b-c\": \"1.0.0\"\n")
            ),
            &format!("{lock}\n  '@scope/b-c@1.0.0(x@1.0.0)':\n    dependencies: {{}}\n")
        ),
        Ok(()),
        "two packages, one scoped and so quoted, a blank line between them, a quoted snapshot \
         with its peers"
    );
    assert_eq!(
        crate::release_age_exclusions_gate(
            &format!(
                "{}# The comment of the key after the register.\ncatalog2: {{}}\n",
                excluding(FIXES, LISTED, PINNED)
            ),
            &lock
        ),
        Ok(()),
        "a comment at column 0 after the register, the next key's, not one of its lines"
    );
}

#[test]
fn refuses_a_release_age_exclusion_without_its_reason() {
    let lock = locked("7.1.2", "7.1.2");
    let refused = |workspace: &str| crate::release_age_exclusions_gate(workspace, &lock);
    for (reason, kind) in [
        ("", "no reason"),
        (
            "# cross-spawn until 2026-12-06: GHSA-ghv9-86vm-4v8m, removed by #22 step 9.\n",
            "a reason dated, naming no advisory the release fixes",
        ),
        (
            "# cross-spawn-x fixes GHSA-ghv9-86vm-4v8m: a fix.\n",
            "the reason of a package of a longer name",
        ),
    ] {
        assert_eq!(
            refused(&excluding(reason, LISTED, PINNED)),
            failed(format!(
                "the release-age exclusions: pnpm-workspace.yaml:{}: `cross-spawn` excluded \
                 from the release age without its reason: write `# cross-spawn fixes \
                 GHSA-xxxx-xxxx-xxxx: <reason>` at column 0, naming the advisory the release \
                 fixes",
                14 + reason.lines().count()
            )),
            "{kind}"
        );
    }
    for (line, kind) in [
        ("# cross-spawn fixes a command injection.", "no advisory"),
        (
            "# cross-spawn fixes GHSA-ghv9-86vm-4v8m.",
            "no colon after the advisory",
        ),
        (
            "# cross-spawn fixes GHSA-ghv9-86vm-4v8m: ",
            "an empty reason",
        ),
        (
            "# cross-spawn fixes GHSA-ghv9-86vm-4v8m:  ",
            "a reason of spaces",
        ),
        (
            "# cross-spawn fixes CVE-2026-12345: a fix.",
            "a CVE id in place of the advisory's",
        ),
        (
            "# cross-spawn fixes ghsa-ghv9-86vm-4v8m: a fix.",
            "an advisory id in lower case",
        ),
        (
            "# cross-spawn fixes GHSA-ghv9-86vm: a fix.",
            "an advisory id of two groups",
        ),
        (
            "# cross-spawn fixes GHSA-ghv9-86vm-4v8a: a fix.",
            "an advisory id holding a character outside its alphabet",
        ),
        (
            "# cross-spawn fixes GHSA-ghv9-86vm-4v8m and GHSA-2345-6789-cfgh: two fixes.",
            "two advisories",
        ),
    ] {
        assert_eq!(
            refused(&excluding(&format!("{line}\n"), LISTED, PINNED)),
            failed(format!(
                "the release-age exclusions: pnpm-workspace.yaml:13: `{line}`, where xtask reads \
                 the reason of an exclusion as `# <package> fixes GHSA-xxxx-xxxx-xxxx: \
                 <reason>`, continued on lines opening with `#  `"
            )),
            "{kind}"
        );
    }
}

#[test]
fn refuses_each_kind_of_line_under_the_release_age_exclusions() {
    let lock = locked("7.1.2", "7.1.2");
    let refused = |workspace: &str| crate::release_age_exclusions_gate(workspace, &lock);
    let not_accepted = |at: usize, line: &str| {
        format!(
            "pnpm-workspace.yaml:{at}: `{line}`, not a line xtask accepts under \
             `minimumReleaseAgeExclude` (one `  - <package>` per package, \
             `  - \"@<scope>/<name>\"` when scoped, its version pinned by its override): a \
             setting of pnpm is a change of xtask"
        )
    };
    for line in [
        "  - cross-spawn@7.1.2",
        "  - \"cross-spawn\"",
        "  - @scope/b-c",
        "  - '@scope/b-c'",
        "  - \"@scope/b-c",
        "  - @scope/b-c\"",
        "  - \"@scope\"",
        "  - \"@scope/b-c\" # pinned",
        "    - cross-spawn",
        "  -cross-spawn",
        "  # a comment",
        "  - Cross-Spawn",
        "  - cross-spawn # pinned",
        "   ",
    ] {
        assert_eq!(
            refused(&excluding(FIXES, &format!("{LISTED}{line}\n"), PINNED)),
            failed(format!(
                "the release-age exclusions: {}",
                not_accepted(17, line)
            )),
            "{line}"
        );
    }
    assert_eq!(
        refused(&excluding(FIXES, &format!("{LISTED}{LISTED}"), PINNED)),
        failed(
            "the release-age exclusions: pnpm-workspace.yaml:17: `cross-spawn` excluded a \
             second time"
        ),
        "a package twice"
    );
    assert_eq!(
        refused(&excluding(FIXES, "\n", PINNED)),
        failed(
            "the release-age exclusions: pnpm-workspace.yaml: `minimumReleaseAgeExclude` \
             excludes no package: remove the key, absent while the register of exclusions is \
             empty"
        ),
        "an empty register"
    );
}

#[test]
fn refuses_a_release_age_exclusion_not_pinned_to_one_version() {
    let lock = locked("7.1.2", "7.1.2");
    let unpinned = |at: usize| {
        failed(format!(
            "the release-age exclusions: pnpm-workspace.yaml:{at}: `cross-spawn` excluded from \
             the release age without an override pinning it to one version: write \
             `\"cross-spawn\": \"<x.y.z>\"` under `overrides`"
        ))
    };
    for (overrides, kind) in [
        ("  \"qs\": \"^6.16.1\"\n", "no override"),
        ("  \"cross-spawn\": \"^7.1.2\"\n", "a range"),
        ("  \"cross-spawn\": \"7.1\"\n", "two numbers"),
        ("  \"cross-spawn\": \"7..2\"\n", "an empty number"),
        ("  \"cross-spawn\": \"7.1.2-rc.1\"\n", "a prerelease"),
        ("  \"cross-spawn\": \"7.1.x\"\n", "a wildcard"),
        ("  \"cross-spawn@<7.1.0\": \"7.1.2\"\n", "a selector"),
        ("  cross-spawn: 7.1.2\n", "unquoted"),
        (
            "  \"cross-spawn\": \"7.1.2\" # pinned\n",
            "a comment after it",
        ),
    ] {
        assert_eq!(
            crate::release_age_exclusions_gate(&excluding(FIXES, LISTED, overrides), &lock),
            unpinned(15),
            "{kind}"
        );
    }
    assert_eq!(
        crate::release_age_exclusions_gate(
            &excluding(FIXES, LISTED, "  \"qs\": \"^6.16.1\"\n")
                .replace("catalog:\n", "catalog:\n  \"cross-spawn\": \"7.1.2\"\n"),
            &lock
        ),
        unpinned(16),
        "a pin under another key"
    );
}

#[test]
fn refuses_a_lock_file_resolving_an_excluded_package_to_another_version() {
    let workspace = excluding(FIXES, LISTED, PINNED);
    assert_eq!(
        crate::release_age_exclusions_gate(&workspace, &locked("7.0.6", "7.1.2")),
        failed(
            "the release-age exclusions: pnpm-lock.yaml resolves `cross-spawn` to 7.0.6, where \
             its override pins 7.1.2"
        ),
        "another version among the packages"
    );
    assert_eq!(
        crate::release_age_exclusions_gate(&workspace, &locked("7.1.2", "8.0.0")),
        failed(
            "the release-age exclusions: pnpm-lock.yaml resolves `cross-spawn` to 8.0.0, where \
             its override pins 7.1.2"
        ),
        "another version among the snapshots"
    );
    assert_eq!(
        crate::release_age_exclusions_gate(
            &workspace,
            &locked("7.1.2", "7.1.2").replace("cross-spawn@", "cross-spawn-x@")
        ),
        failed(
            "the release-age exclusions: pnpm-lock.yaml resolves no `cross-spawn`, which \
             pnpm-workspace.yaml excludes from the release age at 7.1.2"
        ),
        "the package not in the lock file, another of a longer name there"
    );
    assert_eq!(
        crate::release_age_exclusions_gate(
            &workspace,
            &format!(
                "importers:\n\n  cross-spawn@6.0.0:\n    x: y\n{}",
                locked("7.1.2", "7.1.2")
            )
        ),
        Ok(()),
        "a key of the package's form under another top-level key, not a resolution"
    );
}
