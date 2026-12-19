//! Tests of the WGSL gate: the valid shaders validated together, each invalid fixture
//! alone and required refused, every way it can fail said.

use crate::steps::Failure;
use crate::tests::passing;
use crate::{COPIES, INVALID_SHADERS, copies_gate, wgsl_command, wgsl_gate};

/// The command validating the fixture of a rule broken alone, the one these tests break.
fn refusal() -> String {
    let [_, (invalid, _)] = INVALID_SHADERS;
    wgsl_command(&[invalid]).line()
}

/// The refusal of the gate saying `problems`.
fn refused(problems: &[String]) -> Result<(), Failure> {
    crate::steps::verdict(
        "every WGSL shader valid, the invalid fixtures refused",
        problems.to_vec(),
    )
}

#[test]
fn validates_the_tracked_shaders_with_wgsl_test_at_its_locked_versions() {
    assert_eq!(
        wgsl_command(&["a.wgsl", "b.wgsl"]).line(),
        "cargo run --manifest-path tooling/wgsl/Cargo.toml --package wgsl-test --locked --quiet \
         -- validate a.wgsl b.wgsl",
        "the WGSL tools workspace's own build"
    );
    assert_eq!(
        INVALID_SHADERS,
        [
            ("tooling/wgsl/wgsl-test/tests/fixtures/endless.wgsl", "6:5"),
            ("tooling/wgsl/wgsl-test/tests/fixtures/invalid.wgsl", "5:12")
        ],
        "the fixtures wgsl-test's tests require refused, where each is: a loop with no way \
         out, which naga lets through, and a rule broken, which it refuses"
    );
    let mut fake = passing();
    assert_eq!(wgsl_gate(&mut fake), Ok(()), "{:?}", fake.ran);
    let validated = wgsl_command(&["crates/visual-core/src/display.wgsl"]).line();
    assert!(
        fake.ran.contains(&validated) && fake.ran.contains(&refusal()),
        "the valid shaders together, the fixture alone: {:?}",
        fake.ran
    );
}

#[test]
fn says_the_valid_shaders_refused() {
    let mut fake = passing();
    let validated = wgsl_command(&["crates/visual-core/src/display.wgsl"]).line();
    fake.fail = Some(validated.clone());
    assert_eq!(
        wgsl_gate(&mut fake),
        refused(&[format!("`{validated}` exited with code 3")]),
        "wgsl-test said each problem itself"
    );
}

#[test]
fn validates_nothing_together_when_only_fixtures_are_tracked() {
    let mut fake = passing();
    drop(fake.files.remove("crates/visual-core/src/display.wgsl"));
    assert_eq!(wgsl_gate(&mut fake), Ok(()));
    let alone: Vec<String> = INVALID_SHADERS
        .iter()
        .map(|&(shader, _)| wgsl_command(&[shader]).line())
        .collect();
    assert!(
        !fake
            .ran
            .iter()
            .any(|line| line.contains("validate") && !alone.contains(line)),
        "no run without a valid shader to give it, each fixture validated alone: {:?}",
        fake.ran
    );
}

#[test]
fn requires_each_invalid_fixture_tracked_and_refused() {
    let [_, (invalid, _)] = INVALID_SHADERS;
    let mut untracked = passing();
    drop(untracked.files.remove(invalid));
    assert_eq!(
        wgsl_gate(&mut untracked),
        refused(&[format!(
            "{invalid} belongs to INVALID_SHADERS but is not tracked: add it (see: git add --force \
             -- ':/{invalid}'), or remove it"
        )]),
        "a stale entry"
    );
    let mut accepted = passing();
    drop(accepted.files.remove(&format!("rejects {}", refusal())));
    assert_eq!(
        wgsl_gate(&mut accepted),
        refused(&[format!(
            "{invalid} belongs to INVALID_SHADERS but is valid: make it invalid at 5:12 again, \
             or remove it from INVALID_SHADERS"
        )]),
        "a fixture turned valid"
    );
}

#[test]
fn defers_to_wgsl_test_s_remedy_for_an_invalid_fixture_refused_for_its_tier() {
    // Finding T7 of the review of the WGSL proof suite's proof tier (#46 step 46): a fixture refused for its tier, which
    // naga's validator never reached, is told to declare it, not to be made invalid again.
    let [_, (invalid, _)] = INVALID_SHADERS;
    let answer = |line: String| {
        let mut fake = passing();
        drop(fake.files.insert(format!("stdout {}", refusal()), line));
        fake
    };
    for (mut fake, problem, why) in [
        (
            answer(format!("{invalid}: tier: no tier declared: x\n")),
            format!(
                "{invalid}: refused, but not by naga's validator at 5:12 alone, as \
                 INVALID_SHADERS lists it: wgsl-test wrote \"{invalid}: tier: no tier declared: \
                 x\"; fix its tier as wgsl-test's line says, or change its place in \
                 INVALID_SHADERS"
            ),
            "refused for declaring no tier (finding T7 of the review of the WGSL proof suite's proof tier (#46 step 46))",
        ),
        (
            answer(format!(
                "{invalid}:2:1: tier: \"// tier: x\" declares no tier: x\n"
            )),
            format!(
                "{invalid}: refused, but not by naga's validator at 5:12 alone, as \
                 INVALID_SHADERS lists it: wgsl-test wrote \"{invalid}:2:1: tier: \"// tier: \
                 x\" declares no tier: x\"; fix its tier as wgsl-test's line says, or change its \
                 place in INVALID_SHADERS"
            ),
            "refused for a malformed tier, at its place",
        ),
        (
            answer(format!(
                "{invalid}:3:1: tier: a second tier declared: declare one\n"
            )),
            format!(
                "{invalid}: refused, but not by naga's validator at 5:12 alone, as \
                 INVALID_SHADERS lists it: wgsl-test wrote \"{invalid}:3:1: tier: a second tier \
                 declared: declare one\"; fix its tier as wgsl-test's line says, or change its \
                 place in INVALID_SHADERS"
            ),
            "refused for a second tier, which no declaring would fix: wgsl-test's line alone \
             says the remedy (pass 4b of the fourth deep review of the WGSL proof suite's \
             catch-up, its finding C4b-53)",
        ),
        (
            answer(format!("{invalid}:12 tier: x\n")),
            format!(
                "{invalid}: refused, but not by naga's validator at 5:12 alone, as \
                 INVALID_SHADERS lists it: wgsl-test wrote \"{invalid}:12 tier: x\"; make it \
                 invalid at 5:12 again, or change its place in INVALID_SHADERS"
            ),
            "a place of another form, no tier refusal (finding A9 of the deep review of the WGSL proof suite's tier and stack sizing (#46 steps 35 and 46))",
        ),
    ] {
        assert_eq!(wgsl_gate(&mut fake), refused(&[problem]), "{why}");
    }
}

#[test]
fn says_what_wgsl_test_wrote_of_an_invalid_fixture_refused_otherwise() {
    let [_, (invalid, _)] = INVALID_SHADERS;
    let mut silent = passing();
    drop(silent.files.remove(&format!("stdout {}", refusal())));
    let mut other_name = passing();
    drop(other_name.files.insert(
        format!("stdout {}", refusal()),
        "other.wgsl:1:1: invalid: x\n".to_owned(),
    ));
    let mut two_lines = passing();
    drop(two_lines.files.insert(
        format!("stdout {}", refusal()),
        format!("{invalid}:5:12: invalid: x\n{invalid}:5:12: invalid: y\n"),
    ));
    let answer = |line: String| {
        let mut fake = passing();
        drop(fake.files.insert(format!("stdout {}", refusal()), line));
        fake
    };
    let parsed = answer(format!("{invalid}:5:12: parse error: x\n"));
    let elsewhere = answer(format!("{invalid}:4:11: invalid: x\n"));
    let unread = answer(format!("{invalid}: cannot read: x\n"));
    let wrote = |what: &str| {
        format!(
            "{invalid}: refused, but not by naga's validator at 5:12 alone, as \
             INVALID_SHADERS lists it: wgsl-test wrote {what}; make it invalid at 5:12 again, \
             or change its place in INVALID_SHADERS"
        )
    };
    for (mut fake, problem, why) in [
        (
            silent,
            wrote("nothing on stdout"),
            "refused without its problem line",
        ),
        (
            other_name,
            wrote("\"other.wgsl:1:1: invalid: x\""),
            "a line naming another file",
        ),
        (
            two_lines,
            wrote(&format!(
                "\"{invalid}:5:12: invalid: x\\u{{a}}{invalid}:5:12: invalid: y\""
            )),
            "two lines for one file",
        ),
        (
            parsed,
            wrote(&format!("\"{invalid}:5:12: parse error: x\"")),
            "refused by the parser, not the validator",
        ),
        (
            elsewhere,
            wrote(&format!("\"{invalid}:4:11: invalid: x\"")),
            "refused at another place",
        ),
        (
            unread,
            wrote(&format!("\"{invalid}: cannot read: x\"")),
            "not read",
        ),
        (
            answer(format!("{invalid}:5:12: invalid: \u{1b}[2J\n")),
            String::new(),
            "its own line, whatever naga says",
        ),
    ] {
        let expected = if problem.is_empty() {
            Ok(())
        } else {
            refused(&[problem])
        };
        assert_eq!(wgsl_gate(&mut fake), expected, "{why}");
    }
    let mut forged = answer(format!(
        "{invalid}:4:11: invalid: \u{1b}[2J\nerror: forged\n"
    ));
    assert_eq!(
        wgsl_gate(&mut forged),
        refused(&[wrote(&format!(
            "\"{invalid}:4:11: invalid: \\u{{1b}}[2J\\u{{a}}error: forged\""
        ))]),
        "what wgsl-test wrote, escaped"
    );
}

#[test]
fn says_an_invalid_fixture_wgsl_test_did_not_validate_with_its_failure() {
    let [_, (invalid, _)] = INVALID_SHADERS;
    let mut usage = passing();
    drop(usage.files.remove(&format!("rejects {}", refusal())));
    usage.refuse = Some(refusal());
    drop(usage.files.insert(
        format!("stderr {}", refusal()),
        "error: unknown argument \"-x\"\n".to_owned(),
    ));
    assert_eq!(
        wgsl_gate(&mut usage),
        refused(&[format!(
            "{invalid}: wgsl-test did not validate it: `{}` exited with code 2: error: unknown \
             argument \"-x\"",
            refusal()
        )]),
        "a usage error, with wgsl-test's own line"
    );
}

#[test]
fn says_every_problem_at_once_and_why_the_shaders_cannot_be_listed() {
    let mut both = passing();
    let validated = wgsl_command(&["crates/visual-core/src/display.wgsl"]).line();
    both.fail = Some(validated.clone());
    drop(both.files.remove(&format!("rejects {}", refusal())));
    let [_, (invalid, _)] = INVALID_SHADERS;
    assert_eq!(
        wgsl_gate(&mut both),
        refused(&[
            format!("`{validated}` exited with code 3"),
            format!(
                "{invalid} belongs to INVALID_SHADERS but is valid: make it invalid at 5:12 again, \
             or remove it from INVALID_SHADERS"
            ),
        ]),
        "the valid ones' failure and the fixture's"
    );
    let mut unlisted = passing();
    unlisted.broken = Some("list *.wgsl".to_owned());
    assert_eq!(
        wgsl_gate(&mut unlisted),
        Err(Failure {
            summary: "cannot list the WGSL shaders: `git ls-files -- *.wgsl` exited with code \
                      128: fatal: not a git repository"
                .to_owned(),
            details: vec![],
            usage: false,
        }),
        "git's failure, naming what it listed"
    );
}

#[test]
fn requires_each_copy_identical_to_its_original() {
    assert_eq!(
        COPIES,
        [
            (
                "tooling/wgsl/wgsl-test/tests/data/safe-message-vectors.json",
                "spec/safe-message-vectors.json"
            ),
            (
                "tooling/wgsl/wgsl-test/tests/data/test-matrix.json",
                "conformance/test-matrix.json"
            )
        ],
        "the shared vectors of the safe message rule, and the shared test matrix"
    );
    let same = ("{}\n".to_owned(), "{}\n".to_owned());
    assert_eq!(
        copies_gate(&[same.clone(), same.clone()]),
        Ok(()),
        "identical"
    );
    let [(copy, original), (matrix, matrix_original)] = COPIES;
    assert_eq!(
        copies_gate(&[same, ("{}".to_owned(), "{}\n".to_owned())]),
        crate::steps::verdict(
            "every copy the WGSL tools hold identical to the project's file",
            vec![format!(
                "{matrix} differs from {matrix_original}, which it copies: copy \
                 {matrix_original} over it"
            )],
        ),
        "the second copy read too"
    );
    for (texts, why) in [
        (("{}".to_owned(), "{}\n".to_owned()), "a byte missing"),
        (("{}\r\n".to_owned(), "{}\n".to_owned()), "another line end"),
    ] {
        assert_eq!(
            copies_gate(&[texts]),
            crate::steps::verdict(
                "every copy the WGSL tools hold identical to the project's file",
                vec![format!(
                    "{copy} differs from {original}, which it copies: copy {original} over it"
                )],
            ),
            "{why}"
        );
    }
    let mut fake = passing();
    drop(
        fake.files
            .insert(copy.to_owned(), "{\"x\": 1}\n".to_owned()),
    );
    let ran = |checked: &mut crate::tests::Fake| {
        crate::actions::run_action(
            &crate::Action::WgslCopiesGate,
            checked,
            &mut Vec::new(),
            &mut None,
        )
    };
    assert_eq!(
        ran(&mut passing()),
        Ok(()),
        "the copy and its original, read"
    );
    assert_eq!(
        ran(&mut fake),
        Err(Failure {
            summary: format!(
                "every copy the WGSL tools hold identical to the project's file: {copy} differs \
                 from {original}, which it copies: copy {original} over it"
            ),
            details: vec![],
            usage: false,
        }),
        "a copy changed, refused"
    );
    for missing in [copy, original] {
        let mut unread = passing();
        drop(unread.files.remove(missing));
        assert_eq!(
            ran(&mut unread),
            Err(Failure {
                summary: format!("cannot read {missing}: missing"),
                details: vec![],
                usage: false,
            }),
            "{missing} unread, named"
        );
    }
}

#[test]
fn reads_a_tier_refusal_at_a_place_of_two_numbers_or_none_alone() {
    // A fixture per place form the tier refusal is read at or not (the light review of the
    // fixes of the fourth deep review of the WGSL proof suite's catch-up, its finding L4-19):
    // a place is a line and a column, each of at least one digit, then a colon; any other form
    // is no tier refusal, its remedy the place's.
    let shader = "tooling/wgsl/wgsl-test/tests/fixtures/invalid.wgsl";
    let read = |rest: &str| super::refused_for_its_tier(shader, &format!("{shader}{rest}\n"));
    let misread: Vec<(&str, bool)> = [
        (": tier: x", true),
        (":5:12: tier: x", true),
        (":123:4: tier: x", true),
        ("::12: tier: x", false),
        (":5:: tier: x", false),
        ("::: tier: x", false),
        (":: tier: x", false),
        (":5: tier: x", false),
        (":a:12: tier: x", false),
        (":5:1b: tier: x", false),
        (":5:12 tier: x", false),
        (":5:12: tier:x", false),
        (":5:12: invalid: x", false),
    ]
    .into_iter()
    .filter(|&(rest, tier)| read(rest) != tier)
    .collect();
    assert_eq!(misread, Vec::new(), "each form read as it is");
}

#[test]
fn names_the_module_of_the_gate_s_inputs_by_its_path_from_the_root() {
    // The path the light check compares the changed paths with, written as the fact it is.
    assert_eq!(super::GATE_SOURCE, "crates/xtask/src/wgsl.rs");
}
