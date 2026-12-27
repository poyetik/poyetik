//! Tests of commit messages: their types, scopes and CI markers, and the commit-msg gate.

use crate::tests::{failed, passing, run_cli};
use crate::{COMMIT_HEADER_MAX, commit_msg_gate};

#[test]
fn accepts_conventional_commit_messages() {
    for message in [
        "feat: add the plan",
        "fix(audio-core): keep box state across blocks\n\nBody text.\nCo-Authored-By: x",
        "refactor(xtask)!: rename the gate",
        "build(audio-wasm): bump the format",
        "chore(roadmap): tick",
        "docs(deep-review): add a check",
        "test(config): cover",
        "docs!: rewrite the readme",
        "# comment from git\nci: run on every push\n# another comment\n",
    ] {
        assert_eq!(commit_msg_gate(message), Ok(()), "{message:?}");
    }
    let header = format!("feat: {}", "x".repeat(COMMIT_HEADER_MAX - 6));
    assert_eq!(
        commit_msg_gate(&header),
        Ok(()),
        "header of exactly the maximum length"
    );
    for kind in [
        "feat", "fix", "docs", "test", "refactor", "perf", "build", "ci", "chore", "style",
        "revert",
    ] {
        assert_eq!(
            commit_msg_gate(&format!("{kind}: x")),
            Ok(()),
            "{kind} is allowed"
        );
    }
}

#[test]
fn rejects_other_commit_messages() {
    let expected = |reason: &str| {
        failed(format!(
            "invalid commit message: {reason}\nexpected: <type>(<scope>)!: <summary>, type one of feat, fix, docs, test, refactor, perf, build, ci, chore, style, revert"
        ))
    };
    let long = format!("feat: {}", "x".repeat(COMMIT_HEADER_MAX - 5));
    let unknown = |scope: &str| {
        format!(
            "unknown scope \"{scope}\": name a crate, a package or a scope of xtask's \
             COMMIT_SCOPE_EXTRAS (audio-core, audio-boxes, audio-patch, audio-hash, audio-host, \
             visual-core, visual-boxes, visual-hash, visual-testkit, visual-cli, visual-host, visual-gpu, \
             visual-wasm, \
             alloc-counter, fpenv, audio-battery, audio-testkit, audio-cli, \
             audio-wasm, coordinator, web-page, wgsl-test, xtask, config, oracle, wasm-build, playground, roadmap, \
             spec, \
             conformance, ci, build, release, changelog, glossary, deep-review)"
        )
    };
    let cases: [(&str, String); 18] = [
        ("refactor(wasm): rename", unknown("wasm")),
        ("feat(core)!: add", unknown("core")),
        ("docs(bindings): x", unknown("bindings")),
        ("fix(x2): y", unknown("x2")),
        ("", "missing \"<type>: \" prefix".to_owned()),
        (
            "Merge whatever I want",
            "missing \"<type>: \" prefix".to_owned(),
        ),
        (
            "Merge branch 'main' into feature",
            "missing \"<type>: \" prefix".to_owned(),
        ),
        (
            "Revert \"anything goes",
            "missing \"<type>: \" prefix".to_owned(),
        ),
        ("Add the plan", "missing \"<type>: \" prefix".to_owned()),
        ("feature: add", "unknown type \"feature\"".to_owned()),
        ("Feat: add", "unknown type \"Feat\"".to_owned()),
        (
            "feat(): add",
            "the scope must be lowercase letters, digits or hyphens".to_owned(),
        ),
        (
            "feat(Core): add",
            "the scope must be lowercase letters, digits or hyphens".to_owned(),
        ),
        (
            "feat(core: add",
            "the scope must be lowercase letters, digits or hyphens".to_owned(),
        ),
        (
            "feat:  ",
            "the summary must be non-empty and must not end with a period".to_owned(),
        ),
        (
            "feat: add the plan.",
            "the summary must be non-empty and must not end with a period".to_owned(),
        ),
        (
            long.as_str(),
            format!("the header is longer than {COMMIT_HEADER_MAX} characters"),
        ),
        (
            "feat: add\nbody right away",
            "a blank line must separate the header from the body".to_owned(),
        ),
    ];
    for (message, reason) in cases {
        assert_eq!(commit_msg_gate(message), expected(&reason), "{message:?}");
    }
}

#[test]
fn cli_checks_commit_messages() {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args = ["commit-msg".to_owned(), "COMMIT_EDITMSG".to_owned()];
    assert_eq!(
        run_cli(&args, &mut passing(), &mut out, &mut err),
        0,
        "a valid message"
    );
    assert!(out.is_empty() && err.is_empty(), "silent on success");

    let mut bad = passing();
    let replaced = bad
        .files
        .insert("COMMIT_EDITMSG".to_owned(), "wip".to_owned());
    assert!(replaced.is_some(), "message replaced");
    let (mut bad_out, mut bad_err) = (Vec::new(), Vec::new());
    assert_eq!(
        run_cli(&args, &mut bad, &mut bad_out, &mut bad_err),
        1,
        "an invalid message"
    );
    assert_eq!(
        String::from_utf8(bad_err).expect("UTF-8"),
        "error: invalid commit message: missing \"<type>: \" prefix\n",
        "one line on stderr"
    );
    assert_eq!(
        String::from_utf8(bad_out).expect("UTF-8"),
        "expected: <type>(<scope>)!: <summary>, type one of feat, fix, docs, test, refactor, \
         perf, build, ci, chore, style, revert\n",
        "the expected form on stdout"
    );

    let mut missing_err = Vec::new();
    let missing = ["commit-msg".to_owned(), "nowhere".to_owned()];
    assert_eq!(
        run_cli(&missing, &mut passing(), &mut Vec::new(), &mut missing_err),
        1,
        "a missing file"
    );
    assert_eq!(
        missing_err, b"error: cannot read nowhere: missing\n",
        "named on stderr"
    );
}

#[test]
fn confines_the_ci_marker_to_a_line_of_its_own() {
    let ok = "ci: rerun the check\n\nAsked by the maintainer.\n\n[ci]\n";
    assert_eq!(commit_msg_gate(ok), Ok(()), "alone on a line");
    assert_eq!(
        crate::ci_marker("docs: x\n\n  [ci]  \n"),
        None,
        "spaces around it"
    );
    assert_eq!(
        crate::ci_marker("docs: x\n\nno marker at all\n"),
        None,
        "none"
    );
    let expected = Some(
        "invalid commit message: [ci] asks CI to run, and `[ci <part> <part>…]` some parts of it (in the order the list gives, the final part apart, then windows (see: cargo xtask list --full --parts)); write one alone on a line, or none at all"
            .to_owned(),
    );
    for message in [
        "docs: x\n\n[CI]\n",
        "docs: x\n\n [Ci] \n",
        "docs: x\n\n[cı]\n",
    ] {
        assert_eq!(
            crate::ci_marker(message),
            None,
            "GitHub reads the marker in any case: {message:?}"
        );
    }
    for message in [
        "docs: x\n\nA push runs CI when it says [ci] in its message.\n",
        "docs: run [ci] now\n",
        "docs: x\n\n[ci] please\n",
        "docs: x\n\nA push runs CI when it says [CI] in its message.\n",
        "docs: run [Ci] now\n",
        "docs: x\n\n[cI] please\n",
        "docs: x\n\nsee [cı] here\n",
    ] {
        assert_eq!(crate::ci_marker(message), expected, "{message:?}");
        assert_eq!(
            commit_msg_gate(message).map_err(|failure| Some(failure.summary)),
            Err(expected.clone()),
            "{message:?}"
        );
    }
    let record = |hash: &str, message: &str| format!("\u{1e}{hash}\u{1f}{message}");
    let sentence = "docs: x\n\nIt runs with [ci] in the message.\n";
    assert_eq!(
        crate::history_gate(
            &record("1111111111111111111111111111111111111111", sentence),
            "",
            ""
        )
        .map_err(|failure| failure.summary),
        Err("the history breaks the commit rules: commit 1111111: invalid commit message: [ci] asks CI to run, and `[ci <part> <part>…]` some parts of it (in the order the list gives, the final part apart, then windows (see: cargo xtask list --full --parts)); write one alone on a line, or none at all".to_owned()),
        "the history refuses it too"
    );
    assert_eq!(
        crate::history_gate(&record(crate::CI_MARKER_EXEMPT[0], sentence), "", ""),
        Ok(()),
        "except the published commit that predates the rule"
    );
}

#[test]
fn refuses_github_s_skip_markers_in_any_case() {
    const TRAILER: &str = "a skip-checks: trailer";
    // Finding A11 of the fifth catch-up review of xtask and CI: a skip marker GitHub documents
    // passed both hooks, and in a pull request's last commit it skips the full check.
    let refused = |marker: &str| {
        let effect = if marker == TRAILER {
            "which, set true, makes GitHub skip"
        } else {
            "with which GitHub skips"
        };
        format!(
            "invalid commit message: it holds {marker}, {effect} the workflow runs of its \
             commit, a pull request's full check included; reword it"
        )
    };
    for (message, marker) in [
        ("docs: x\n\nDone. [skip ci]\n", "[skip ci]"),
        ("docs: x\n\n[SKIP CI]\n", "[skip ci]"),
        ("docs: [no ci] x\n", "[no ci]"),
        ("docs: x\n\n[No Ci]\n", "[no ci]"),
        ("docs: x\n\n[skip actions]\n", "[skip actions]"),
        ("docs: x\n\n[Skip Actions]\n", "[skip actions]"),
        ("docs: x\n\n[actions skip]\n", "[actions skip]"),
        ("docs: x\n\n[ACTIONS SKIP]\n", "[actions skip]"),
        ("docs: x\n\n\nskip-checks: true\n", TRAILER),
        ("docs: x\n\n\nskip-checks:true\n", TRAILER),
        ("docs: x\n\n\n  Skip-Checks: TRUE\n", TRAILER),
        ("docs: x\n\n\nskip-checks: false\n", TRAILER),
    ] {
        assert_eq!(
            commit_msg_gate(message).map_err(|failure| failure.summary),
            Err(refused(marker)),
            "{message:?}"
        );
    }
    // `[ci skip]` holds the opening of a CI marker, whose rule refuses it first, in any case.
    for message in ["docs: x\n\n[ci skip]\n", "docs: x\n\n[CI SKIP]\n"] {
        assert_eq!(
        commit_msg_gate(message).map_err(|failure| failure.summary),
        Err(
            "invalid commit message: [ci] asks CI to run, and `[ci <part> <part>…]` some parts \
             of it (in the order the list gives, the final part apart, then windows (see: cargo xtask list \
             --full --parts)); write one alone on a line, or none at all"
                .to_owned()
        ),
        "{message:?}"
    );
    }
    for message in [
        "docs: skip the slow tests in CI\n\nThe check may skip a step; no skip-checks here.\n",
        "docs: x\n\n# [skip ci] in a comment git strips\n",
    ] {
        assert_eq!(commit_msg_gate(message), Ok(()), "{message:?}");
    }
    let record = |hash: &str, message: &str| format!("\u{1e}{hash}\u{1f}{message}");
    let sentence = "docs: x\n\nWrite [skip ci] in the last commit, on request.\n";
    assert_eq!(
        crate::history_gate(
            &record("1111111111111111111111111111111111111111", sentence),
            "",
            ""
        )
        .map_err(|failure| failure.summary),
        Err(format!(
            "the history breaks the commit rules: commit 1111111: {}",
            refused("[skip ci]")
        )),
        "the history refuses it too"
    );
    for hash in crate::SKIP_MARKER_EXEMPT {
        assert_eq!(
            crate::history_gate(&record(hash, sentence), "", ""),
            Ok(()),
            "except the published commits that predate the rule"
        );
    }
}

/// The parts named by `names`, separated by spaces, as a run names them.
fn parts_named(names: &str) -> Vec<crate::Part> {
    names
        .split(' ')
        .map(|name| {
            crate::nameable_parts()
                .into_iter()
                .find(|part| part.name() == name)
                .expect("a part a run may name")
        })
        .collect()
}

#[test]
fn writes_the_ci_marker_of_some_parts_in_one_form() {
    assert_eq!(
        crate::ci_parts_marker(&crate::matrix_parts()),
        "[ci]",
        "every part"
    );
    assert_eq!(crate::ci_parts_marker(&[]), "[ci]", "none: every part");
    assert_eq!(
        crate::ci_parts_marker(&parts_named("bindings-audio-wasm gates")),
        "[ci gates bindings-audio-wasm]",
        "in the order of the matrix, one space apart"
    );
    assert_eq!(
        crate::ci_parts_marker(&[crate::Part::Final, crate::Part::Coverage]),
        "[ci coverage]",
        "the final part is no part of the matrix"
    );
    assert_eq!(
        crate::ci_parts_marker(&[crate::Part::Windows]),
        "[ci windows]",
        "the platform part alone"
    );
    assert_eq!(
        crate::ci_parts_marker(&parts_named("windows gates")),
        "[ci gates windows]",
        "the platform part after the matrix's"
    );
    assert_eq!(
        crate::ci_parts_marker(&crate::nameable_parts()),
        "[ci]",
        "every part and the platform part: a full run, which checks both"
    );
}

#[test]
fn reads_parts_named_by_hand_in_any_order_each_once() {
    assert_eq!(
        crate::named_parts(" bindings-audio-wasm \t rust\n"),
        Ok(parts_named("rust bindings-audio-wasm")),
        "in the order of the matrix, whatever the spaces"
    );
    assert_eq!(
        crate::named_parts("final"),
        Err(
            "unknown part \"final\" (one of the parts the list gives, the final one apart, or windows (see: cargo xtask list --full --parts))"
                .to_owned()
        ),
        "the final part runs only after every part"
    );
    assert_eq!(
        crate::named_parts("rust Rust"),
        Err(
            "unknown part \"Rust\" (one of the parts the list gives, the final one apart, or windows (see: cargo xtask list --full --parts))"
                .to_owned()
        ),
        "names as the matrix writes them"
    );
    assert_eq!(
        crate::named_parts("gates coverage gates"),
        Err("part \"gates\" named twice".to_owned())
    );
    assert_eq!(crate::named_parts("  "), Err("no part named".to_owned()));
    assert_eq!(
        crate::named_parts("windows gates"),
        Ok(vec![crate::Part::Gates, crate::Part::Windows]),
        "the platform part, after the matrix's"
    );
}

#[test]
fn accepts_a_marker_of_some_parts_only_in_its_one_form() {
    for message in [
        "ci: x\n\n[ci gates bindings-audio-wasm]\n",
        "ci: x\n\n  [ci tooling-oracle]  \n",
        "ci: x\n\n[CI GATES BINDINGS-AUDIO-WASM]\n",
        "ci: x\n\n[ci gates]\n\nAgain:\n[ci gates]\n",
        "ci: x\n\n[ci windows]\n",
        "ci: x\n\n[ci gates windows]\n",
        "ci: x\n\n[cite] a source, [circa] then\n",
    ] {
        assert_eq!(crate::ci_marker(message), None, "{message:?}");
    }
    let refused = Some(
        "invalid commit message: [ci] asks CI to run, and `[ci <part> <part>…]` some parts of it (in the order the list gives, the final part apart, then windows (see: cargo xtask list --full --parts)); write one alone on a line, or none at all"
            .to_owned(),
    );
    for message in [
        "ci: x\n\n[ci bindings-audio-wasm gates]\n",
        "ci: x\n\n[ci gates  bindings-audio-wasm]\n",
        "ci: x\n\n[ci nope]\n",
        "ci: x\n\n[ci final]\n",
        "ci: x\n\n[ci windows gates]\n",
        "ci: x\n\n[ci gates gates]\n",
        "ci: x\n\n[ci ]\n",
        "ci: x\n\n[ci gates\n",
        "ci: x\n\nrun [ci gates] now\n",
    ] {
        assert_eq!(crate::ci_marker(message), refused, "{message:?}");
        assert_eq!(
            commit_msg_gate(message).map_err(|failure| Some(failure.summary)),
            Err(refused.clone()),
            "{message:?}"
        );
    }
    let every: String = crate::matrix_parts()
        .into_iter()
        .map(crate::Part::name)
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(
        crate::ci_marker(&format!("ci: x\n\n[ci {every}]\n")),
        refused,
        "every part is written [ci]"
    );
    assert_eq!(
        crate::ci_marker("ci: x\n\n[ci]\n[ci gates]\n"),
        Some("invalid commit message: its CI markers ask for different parts".to_owned()),
        "two markers, two sets of parts"
    );
}

#[test]
fn reads_the_parts_a_run_of_the_workflow_checks() {
    let every = crate::matrix_parts();
    assert_eq!(
        crate::ci_parts("pull_request", "", "gates"),
        Ok(every.clone()),
        "a pull request checks every part"
    );
    assert_eq!(
        crate::ci_parts("workflow_dispatch", "", " "),
        Ok(every.clone()),
        "by hand, no part given"
    );
    assert_eq!(
        crate::ci_parts("workflow_dispatch", "[ci gates]", "coverage rust"),
        Ok(parts_named("rust coverage")),
        "by hand, the parts given, the message not read"
    );
    assert_eq!(
        crate::ci_parts("workflow_dispatch", "", "nope"),
        Err(
            "unknown part \"nope\" (one of the parts the list gives, the final one apart, or windows (see: cargo xtask list --full --parts))"
                .to_owned()
        )
    );
    assert_eq!(
        crate::ci_parts("push", "ci: x\n\n[ci]\n", "gates"),
        Ok(every),
        "a push asking for every part, the input not read"
    );
    assert_eq!(
        crate::ci_parts("push", "ci: x\n\n[ci gates bindings-audio-wasm]\n", ""),
        Ok(parts_named("gates bindings-audio-wasm"))
    );
    assert_eq!(
        crate::ci_parts("workflow_dispatch", "", "windows"),
        Ok(vec![crate::Part::Windows]),
        "by hand, the platform part alone"
    );
    assert_eq!(
        crate::ci_parts("push", "ci: x\n\n[ci windows]\n", ""),
        Ok(vec![crate::Part::Windows]),
        "a push asking for the platform part alone"
    );
    assert_eq!(
        crate::ci_parts("push", "docs: x\n", ""),
        Ok(Vec::new()),
        "a push asking for nothing"
    );
    assert_eq!(
        crate::ci_parts("push", "ci: x\n\n[ci bindings-audio-wasm gates]\n", ""),
        Err("invalid commit message: [ci] asks CI to run, and `[ci <part> <part>…]` some parts of it (in the order the list gives, the final part apart, then windows (see: cargo xtask list --full --parts)); write one alone on a line, or none at all".to_owned()),
        "a marker in another form"
    );
    assert_eq!(
        crate::ci_parts("schedule", "", ""),
        Err("the workflow does not run on \"schedule\"".to_owned())
    );
}

#[test]
fn checks_a_pull_request_into_the_integration_branch_in_the_default_mode_alone() {
    use crate::CiMode::{Default, Full};
    assert_eq!(
        crate::ci_mode("pull_request", "dev"),
        Ok(Default),
        "into the integration branch: the default check's mutants of the changes"
    );
    assert_eq!(
        crate::ci_mode("pull_request", "main"),
        Ok(Full),
        "into main: the full check"
    );
    for event in ["push", "workflow_dispatch"] {
        assert_eq!(
            crate::ci_mode(event, ""),
            Ok(Full),
            "{event}: the full check, which has no base branch"
        );
        assert_eq!(
            crate::ci_mode(event, "dev"),
            Err(format!(
                "the workflow's {event} has no base branch, but \"dev\" was given"
            )),
            "{event}: a base branch refused, never read"
        );
    }
    for base in ["topic", "", "Dev", "dev ", "origin/dev", "main\n"] {
        assert_eq!(
            crate::ci_mode("pull_request", base),
            Err(format!(
                "the workflow checks a pull request into dev or main, not into \"{base}\""
            )),
            "a base outside the closed set refused: {base:?}"
        );
    }
    assert_eq!(
        crate::ci_mode("schedule", ""),
        Err("the workflow does not run on \"schedule\"".to_owned())
    );
    assert_eq!(
        [Default, Full].map(crate::CiMode::name),
        ["default", "full"],
        "the mode as the workflow reads it"
    );
}

#[test]
fn writes_the_parts_as_the_outputs_of_the_first_job() {
    assert_eq!(
        crate::ci_outputs(
            &parts_named("gates bindings-audio-wasm"),
            crate::CiMode::Full
        ),
        [
            "parts=[\"gates\",\"bindings-audio-wasm\"]".to_owned(),
            "full=false".to_owned(),
            "windows=false".to_owned(),
            "mode=full".to_owned()
        ]
    );
    assert_eq!(
        crate::ci_outputs(&[], crate::CiMode::Default),
        [
            "parts=[]".to_owned(),
            "full=false".to_owned(),
            "windows=false".to_owned(),
            "mode=default".to_owned()
        ],
        "none: no job of the matrix"
    );
    assert_eq!(
        crate::ci_outputs(&[crate::Part::Windows], crate::CiMode::Full),
        [
            "parts=[]".to_owned(),
            "full=false".to_owned(),
            "windows=true".to_owned(),
            "mode=full".to_owned()
        ],
        "the platform part alone: its job, none of the matrix, no final part"
    );
    assert_eq!(
        crate::ci_outputs(&parts_named("gates windows"), crate::CiMode::Full),
        [
            "parts=[\"gates\"]".to_owned(),
            "full=false".to_owned(),
            "windows=true".to_owned(),
            "mode=full".to_owned()
        ],
        "the platform part beside a part of the matrix"
    );
    assert_eq!(
        crate::ci_outputs(&crate::nameable_parts(), crate::CiMode::Full),
        crate::ci_outputs(&crate::matrix_parts(), crate::CiMode::Full),
        "every part with the platform part named: the same full run"
    );
    let [parts, full, windows, mode] =
        crate::ci_outputs(&crate::matrix_parts(), crate::CiMode::Default);
    assert_eq!(
        mode, "mode=default",
        "every part, in the default mode: the mode said apart from the parts"
    );
    assert_eq!(
        windows, "windows=true",
        "every part: the platform part runs"
    );
    assert!(
        parts.starts_with("parts=[\"rust\",\"coverage\",\"mutation-0\","),
        "{parts}"
    );
    assert!(
        parts.ends_with(
            ",\"bindings-visual-wasm\",\"bindings-web-page\",\"apps-playground\",\"apps-roadmap\"]"
        ),
        "{parts}"
    );
    assert_eq!(full, "full=true", "every part: the final part runs");
}

#[test]
fn cli_prints_the_parts_of_a_run_or_why_not() {
    let run = |list: &[&str]| {
        let args: Vec<String> = list.iter().map(|arg| (*arg).to_owned()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run_cli(&args, &mut passing(), &mut out, &mut err);
        (
            code,
            String::from_utf8(out).expect("UTF-8"),
            String::from_utf8(err).expect("UTF-8"),
        )
    };
    assert_eq!(
        run(&["ci-parts", "push", "ci: x\n\n[ci coverage]\n", "", ""]),
        (
            0,
            "parts=[\"coverage\"]\nfull=false\nwindows=false\nmode=full\n".to_owned(),
            String::new()
        )
    );
    let (code, out, err) = run(&["ci-parts", "pull_request", "", "", "dev"]);
    assert_eq!(
        (code, out.lines().skip(1).collect::<Vec<_>>(), err),
        (
            0,
            vec!["full=true", "windows=true", "mode=default"],
            String::new()
        ),
        "a pull request into the integration branch: every part, in the default mode"
    );
    assert_eq!(
        run(&["ci-parts", "pull_request", "", "", "topic"]),
        (
            1,
            String::new(),
            "error: the workflow checks a pull request into dev or main, not into \"topic\"\n"
                .to_owned()
        ),
        "a pull request into another branch fails the run"
    );
    assert_eq!(
        run(&["ci-parts", "workflow_dispatch", "", "nope", ""]),
        (
            1,
            String::new(),
            "error: unknown part \"nope\" (one of the parts the list gives, the final one apart, or windows (see: cargo xtask list --full --parts))\n"
                .to_owned()
        ),
        "a part that is none fails the run"
    );
    assert_eq!(
        run(&["ci-parts", "push", "", ""]),
        (
            2,
            String::new(),
            "error: `ci-parts` takes an event, a commit message, the parts given by hand and the base branch of a pull request (see: cargo xtask help)\n"
                .to_owned()
        ),
        "four arguments"
    );
}
