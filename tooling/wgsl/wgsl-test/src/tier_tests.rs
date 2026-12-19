//! Tests of the proof tier a shader declares: each name read, every malformed declaration
//! refused at its line, and the order of the tiers.

use super::{Misplaced, Tier};
use crate::validation::Stage;

/// What `source` declares, as its refusal's stage and line when refused.
fn read(source: &str) -> Result<Tier, String> {
    Tier::of(source).map_err(|refused| {
        if refused.stage() == Stage::Tier {
            refused.to_string()
        } else {
            format!("another stage: {refused}")
        }
    })
}

/// The forms a declaration takes, as every refusal says them.
const FORMS: &str = "write one line of \"// tier: exact\", \"// tier: measured\" or \
                     \"// tier: not-guaranteed\" in the comments that open the file";

/// What the reader says of `written`, a tier named where no declaration can be, for `cause`: each
/// cause its own words, all the forms the remedy (finding C4b-26 of the fourth deep review of the
/// WGSL proof suite: every one read "declares no tier", quoting a line in the very form the remedy
/// asked for).
fn misplaced(at: &str, written: &str, cause: Misplaced) -> String {
    let said = match cause {
        Misplaced::OtherForm => "names a tier in a comment other than a `//` line",
        Misplaced::AfterText => "names a tier after other text on its line",
        Misplaced::Inside => "names a tier inside another comment",
    };
    format!("{at}: tier: \"{written}\" {said}: {FORMS}")
}

#[test]
fn words_each_cause_of_a_misplaced_tier_apart() {
    // One source per cause, each refused in its own words: a cause added without a row
    // does not compile here.
    for cause in [
        Misplaced::OtherForm,
        Misplaced::AfterText,
        Misplaced::Inside,
    ] {
        let (source, at, written) = match cause {
            Misplaced::OtherForm => ("/// tier: exact\n", "1:1", "/// tier: exact"),
            Misplaced::AfterText => ("fn f() {} // tier: exact\n", "1:11", "// tier: exact"),
            Misplaced::Inside => ("/* see // tier: exact */\n", "1:8", "// tier: exact */"),
        };
        assert_eq!(
            read(source),
            Err(misplaced(at, written, cause)),
            "{cause:?}"
        );
    }
}

#[test]
fn reads_each_tier_by_its_one_name() {
    for (tier, name) in Tier::NAMES {
        assert_eq!(
            read(&format!("// tier: {name}\nfn f() {{}}\n")),
            Ok(tier),
            "{name}"
        );
        assert_eq!(tier.name(), name, "{name}: its name");
        assert_eq!(Tier::named(name), Some(tier), "{name}: named");
    }
    assert_eq!(
        Tier::NAMES.map(|(_, name)| name),
        ["exact", "measured", "not-guaranteed"],
        "#35 step 4's three tiers, the strongest first"
    );
    assert_eq!(Tier::named("Exact"), None, "a name in one spelling only");
    assert_eq!(Tier::named(""), None, "nothing");
}

#[test]
fn reads_a_declaration_anywhere_in_the_opening_comments() {
    for source in [
        "// tier: measured",
        "// A shader.\n//\n// tier: measured\n\nfn f() {}\n",
        "\n\n  // tier: measured  \nfn f() {}\n",
        "// tier: measured\r\nfn f() {}\r\n",
        "//tier: measured\nfn f() {}\n",
        "/// Docs.\n//! More.\n// tier: measured\nfn f() {}\n",
    ] {
        assert_eq!(read(source), Ok(Tier::Measured), "{source:?}");
    }
}

#[test]
fn reads_prose_about_tiers_as_no_declaration() {
    // A comment that only mentions tiers declares nothing: only `tier` or `tiers`, first or
    // after `proof`, then an `=`, a colon or a tier's name names one.
    for source in [
        "// tiers of proof\n// tiered rendering\n// tier: exact\n",
        "// The tier: of this shader is exact.\n// tier: exact\n",
        "// tier\n// tier: exact\n",
        "// tierexact\n// tier, exact\n// tier exactly\n// tier: exact\n",
        "// The proof tier: exact\n// proof of tier: exact\n// proofs tier: exact\n// tier: exact\n",
        "// proof\n// prooftier: exact\n// tier: exact\n",
    ] {
        assert_eq!(read(source), Ok(Tier::Exact), "{source:?}");
    }
}

#[test]
fn refuses_each_near_declaration_at_its_line() {
    // Finding A7 of the deep review of the WGSL proof suite's tier and stack sizing (#46 steps 35
    // and 46), whose decided disposition is a refusal of each near form (the light review of the
    // fixes of the fourth deep review of the WGSL proof suite): a comment whose first word, or the
    // word after `proof`, is `tier` or `tiers`, then an `=`, a colon or a tier's name, means a
    // declaration, and is refused as malformed, alone or beside a valid line, rather than read as
    // prose.
    for near in [
        "tier = exact",
        "tier=exact",
        "Tier = measured",
        "tier exact",
        "tiers not-guaranteed",
        "TIER Measured",
        "Proof tier: exact",
        "proof tier = exact",
        "proof tiers exact",
        "PROOF TIER: measured",
    ] {
        let said = format!("// {near}");
        for (source, line) in [
            (format!("// A shader.\n{said}\nfn f() {{}}\n"), 2_u32),
            (format!("// tier: measured\n// A shader.\n{said}\n"), 3_u32),
        ] {
            assert_eq!(
                read(&source),
                Err(format!(
                    "{line}:1: tier: \"{said}\" declares no tier: {FORMS}"
                )),
                "{near:?} in {source:?}"
            );
        }
    }
}

#[test]
fn refuses_a_source_that_declares_no_tier() {
    for source in ["", "fn f() {}\n", "// A shader.\nfn f() {}\n"] {
        assert_eq!(
            read(source),
            Err(format!("tier: no tier declared: {FORMS}")),
            "{source:?}"
        );
    }
}

#[test]
fn refuses_each_malformed_declaration_at_its_line() {
    for line in [
        "Tier: exact",
        "TIER: exact",
        "tier:exact",
        "tier : exact",
        "tier:  exact",
        "tier: Exact",
        "tier: exact.",
        "tier: exact measured",
        "tier: precise",
        "tier:",
        "tier: ",
    ] {
        let source = format!("// A shader.\n// {line}\nfn f() {{}}\n");
        let said = format!("// {line}").trim_end().to_owned();
        assert_eq!(
            read(&source),
            Err(format!("2:1: tier: \"{said}\" declares no tier: {FORMS}")),
            "{line:?}"
        );
    }
}

#[test]
fn refuses_a_tier_in_any_other_form_of_comment_at_its_column() {
    // Finding T1 of the review of the WGSL proof suite's proof tier (#46 step 46): another form
    // beside a valid line was skipped. Each is refused where its comment starts, before or after
    // the valid line, and alone, naming the one form; WGSL has no strings, so a marker always opens
    // a comment.
    for (written, line, column, cause) in [
        (
            "/// tier: exact",
            "/// tier: exact",
            1_u32,
            Misplaced::OtherForm,
        ),
        (
            "//! tier: exact",
            "//! tier: exact",
            1,
            Misplaced::OtherForm,
        ),
        (
            "/* tier: exact */",
            "/* tier: exact */",
            1,
            Misplaced::OtherForm,
        ),
        (
            "/** tier: exact */",
            "/** tier: exact */",
            1,
            Misplaced::OtherForm,
        ),
        (
            "  /// tier: exact",
            "/// tier: exact",
            3,
            Misplaced::OtherForm,
        ),
        (
            "fn f() {} // tier: exact",
            "// tier: exact",
            11,
            Misplaced::AfterText,
        ),
        (
            "fn f() {} /* tier: exact */",
            "/* tier: exact */",
            11,
            Misplaced::OtherForm,
        ),
    ] {
        for (source, at) in [
            (format!("// tier: measured\n{written}\n"), 2_u32),
            (format!("{written}\n// tier: measured\n"), 1),
            (format!("{written}\n"), 1),
        ] {
            assert_eq!(
                read(&source),
                Err(misplaced(&format!("{at}:{column}"), line, cause)),
                "{source:?}"
            );
        }
    }
}

#[test]
fn refuses_a_tier_inside_any_comment_of_any_line() {
    // Finding A1 of the deep review of the WGSL proof suite's tier and stack sizing (#46 steps 35
    // and 46): the reader read only a line's first comment, and no line inside a block comment, so
    // these were skipped beside a valid declaration. Each is refused where its piece starts.
    for (source, at, written, cause) in [
        (
            "// tier: measured\n/**\n * tier: exact\n */\nfn f() {}\n",
            "3:2",
            "* tier: exact",
            Misplaced::Inside,
        ),
        (
            "// tier: measured\n/* x */ /* tier: exact */\n",
            "2:9",
            "/* tier: exact */",
            Misplaced::OtherForm,
        ),
        (
            "// tier: measured\n/* see // tier: exact */\n",
            "2:8",
            "// tier: exact */",
            Misplaced::Inside,
        ),
        (
            "// tier: measured\n/* a */ // tier: exact\n",
            "2:9",
            "// tier: exact",
            Misplaced::AfterText,
        ),
        (
            "// tier: measured\n/* outer /* inner */\ntier: exact */\n",
            "3:1",
            "tier: exact */",
            Misplaced::Inside,
        ),
        (
            "// tier: measured\n// see // tier: exact\n",
            "2:8",
            "// tier: exact",
            Misplaced::Inside,
        ),
    ] {
        assert_eq!(
            read(source),
            Err(misplaced(at, written, cause)),
            "{source:?}"
        );
    }
    // Prose inside a block comment names no tier, and a block closed on its line leaves
    // the next line's `//` comment its own.
    assert_eq!(
        read("// tier: exact\n/* tiers of proof\n   and more */\nfn f() {}\n"),
        Ok(Tier::Exact),
        "prose in a block"
    );
    // A line with no comment at all is none: no line left one open, and it opens none.
    assert_eq!(
        read("// tier: exact\ntier: measured\nfn f() {}\n"),
        Ok(Tier::Exact),
        "no comment open at the line's end"
    );
    // Nor does a `*/` outside every comment close one: the text before it is no comment, and
    // names no tier there (naga refuses the line; the tier is read before naga parses).
    assert_eq!(
        read("// tier: exact\ntier: measured */\nfn f() {}\n"),
        Ok(Tier::Exact),
        "a closing marker with no comment open"
    );
}

#[test]
fn counts_a_first_line_byte_order_mark_in_the_column() {
    // Finding A5 of the deep review of the WGSL proof suite's tier and stack sizing (#46 steps 35
    // and 46): naga counts the mark's three bytes on the first line as on any other.
    assert_eq!(
        read("\u{feff}/// tier: exact\n"),
        Err(misplaced("1:4", "/// tier: exact", Misplaced::OtherForm)),
        "past the mark"
    );
}

#[test]
fn refuses_a_malformed_declaration_at_its_column() {
    // Finding T6 of the review of the WGSL proof suite's proof tier (#46 step 46): an indented line
    // is refused where its comment starts, and a plural key is read as a malformed declaration, not
    // as prose.
    assert_eq!(
        read("// tier: exact\n   // tier:exact\n"),
        Err(format!(
            "2:4: tier: \"// tier:exact\" declares no tier: {FORMS}"
        )),
        "indented"
    );
    assert_eq!(
        read("// tiers: exact\n"),
        Err(format!(
            "1:1: tier: \"// tiers: exact\" declares no tier: {FORMS}"
        )),
        "plural"
    );
    assert_eq!(
        read("//* tier: exact\n"),
        Err(misplaced("1:1", "//* tier: exact", Misplaced::OtherForm)),
        "a star after the declaration's marker"
    );
}

#[test]
fn refuses_a_second_declaration_at_its_line() {
    assert_eq!(
        read("// tier: exact\n// tier: exact\n"),
        Err("2:1: tier: a second tier declared: declare one".to_owned()),
        "even the same"
    );
    assert_eq!(
        read("// tier: exact\n\n// tier: measured\nfn f() {}\n"),
        Err("3:1: tier: a second tier declared: declare one".to_owned()),
        "another"
    );
}

#[test]
fn refuses_a_declaration_after_the_first_line_of_code() {
    for (source, line) in [
        ("fn f() {}\n// tier: exact\n", 2_u32),
        ("// tier: exact\nfn f() {}\n// tier: measured\n", 3),
        ("/* a block */\n// tier: exact\n", 2),
    ] {
        assert_eq!(
            read(source),
            Err(format!(
                "{line}:1: tier: a tier declared after the file's first line that is neither blank nor a `//` \
                 comment: declare it in the `//` comments that open the file"
            )),
            "{source:?}"
        );
    }
}

#[test]
fn reads_a_declaration_after_a_byte_order_mark() {
    assert_eq!(
        read("\u{feff}// tier: exact\nfn f() {}\n"),
        Ok(Tier::Exact),
        "the mark opens no code"
    );
    assert_eq!(
        read("// A shader.\n\u{feff}// tier: exact\n"),
        Err(misplaced("2:4", "// tier: exact", Misplaced::AfterText)),
        "only the file's first character may be one: past it, the mark opens the line, and the \
         comment after it is refused where it starts (its three bytes before it), never skipped"
    );
}

#[test]
fn makes_a_declaration_s_words_safe_to_show() {
    assert_eq!(
        read("// tier: \u{1b}[2J\n"),
        Err(format!(
            "1:1: tier: \"// tier: \\u{{1b}}[2J\" declares no tier: {FORMS}"
        )),
        "a control character escaped"
    );
}

#[test]
fn declares_none_or_a_tier_for_a_kernel() {
    assert_eq!(Tier::declared("fn f() {}\n"), Ok(None), "none needed");
    assert_eq!(
        Tier::declared("// tier: not-guaranteed\n"),
        Ok(Some(Tier::NotGuaranteed)),
        "the one declared"
    );
    assert_eq!(
        Tier::declared("// tier: exactly\n").map_err(|refused| refused.to_string()),
        Err(format!(
            "1:1: tier: \"// tier: exactly\" declares no tier: {FORMS}"
        )),
        "a malformed one refused all the same"
    );
}

#[test]
fn orders_the_tiers_from_the_strongest() {
    use Tier::{Exact, Measured, NotGuaranteed};
    for (one, other, weakest) in [
        (Exact, Exact, Exact),
        (Exact, Measured, Measured),
        (Exact, NotGuaranteed, NotGuaranteed),
        (Measured, Measured, Measured),
        (Measured, NotGuaranteed, NotGuaranteed),
        (NotGuaranteed, NotGuaranteed, NotGuaranteed),
    ] {
        assert_eq!(one.weakest(other), weakest, "{one:?} and {other:?}");
        assert_eq!(other.weakest(one), weakest, "{other:?} and {one:?}");
    }
}

#[test]
fn says_of_values_the_weakest_of_their_writer_and_inputs() {
    use Tier::{Exact, Measured};
    for (writer, inputs, said) in [
        (Some(Exact), Some(Exact), Some(Exact)),
        (Some(Exact), Some(Measured), Some(Measured)),
        (Some(Measured), Some(Exact), Some(Measured)),
        (None, Some(Exact), None),
        (Some(Exact), None, None),
        (None, None, None),
    ] {
        assert_eq!(
            Tier::of_values(writer, inputs),
            said,
            "{writer:?} from {inputs:?}"
        );
    }
}
