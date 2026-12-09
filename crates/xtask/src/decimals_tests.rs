use super::{decimals_gate, is_json_number, number_tokens, significant};
use crate::Failure;

/// The gate over one file, `spec/v.json`, holding `text`.
fn gate(text: &str) -> Result<(), Failure> {
    decimals_gate(&[("spec/v.json".to_owned(), text.to_owned())])
}

/// What the gate says of `problems`.
fn refused(problems: &[&str]) -> Result<(), Failure> {
    crate::steps::verdict(
        "every decimal of the tracked JSON files is read exactly, with the digits its value needs",
        problems.iter().map(|&problem| problem.to_owned()).collect(),
    )
}

#[test]
fn finds_the_numbers_outside_the_strings() {
    assert_eq!(
        number_tokens(r#"{"a1": [1, -2.5e3, "3.0", "\"4\"", 5], "b": true, "c": null}"#),
        ["1", "-2.5e3", "5"],
        "numbers in keys and strings, escaped quotes among them, are skipped"
    );
    assert_eq!(number_tokens("7"), ["7"], "a number ending the text");
    assert_eq!(
        number_tokens("[1.e5,--1,0x1]"),
        ["1.e5", "--1", "0", "1"],
        "tokens in a number's place, whatever else stands between them"
    );
    assert_eq!(
        number_tokens(r#""\\" 6"#),
        ["6"],
        "an escaped backslash ends no string"
    );
}

#[test]
fn reads_exactly_the_forms_of_a_json_number() {
    for number in [
        "0", "-0", "1", "-12", "0.5", "10.25", "1e5", "1E+5", "1e-5", "-0.0e0",
    ] {
        assert!(is_json_number(number), "{number}");
    }
    for number in [
        "", "-", "01", "-01", "1.", ".5", "1e", "1e+", "1.5.2", "1e5e", "+1", "--1", "1-",
    ] {
        assert!(!is_json_number(number), "{number}");
    }
}

#[test]
fn takes_the_significant_digits_and_their_power() {
    for (number, digits, power) in [
        ("440.25", "44025", 2_i64),
        ("1.5e-3", "15", -3),
        ("0.0015", "15", -3),
        ("15e-4", "15", -3),
        ("-1500.0", "15", 3),
        ("1.942890293094024e-14", "1942890293094024", -14),
    ] {
        assert_eq!(
            significant(number),
            Some((digits.to_owned(), power)),
            "{number}"
        );
    }
    for zero in ["0", "-0.0", "0e5", "0.000", "0e0"] {
        assert_eq!(significant(zero), None, "{zero}");
    }
}

#[test]
fn accepts_every_decimal_read_exactly_in_its_shortest_form() {
    assert_eq!(
        gate(
            "{\"a\": [0.5, -0.0, 1e-300, 440.25, 1.942890293094024e-14, 12, 123456789012345678901]}"
        ),
        Ok(()),
        "integers are left to their readers"
    );
}

#[test]
fn refuses_each_decimal_not_read_exactly_in_its_shortest_form() {
    // The literal serde_json's default parser read an ulp off: this crate's serde_json reads it
    // as Rust's correctly rounded parse, its `float_roundtrip` requested, and the gate accepts it.
    let literal = "1.942890293094024e-14";
    let read: f64 = serde_json::from_str(literal).expect("a number");
    assert_eq!(
        read.to_bits(),
        literal.parse::<f64>().expect("a number").to_bits(),
        "read exactly"
    );
    assert_eq!(gate(literal), Ok(()), "accepted");
    for (text, problem) in [
        (
            "[0.1000000000000000055511151231257827]",
            "`0.1000000000000000055511151231257827` has more significant digits than its value needs: write `1e-1`",
        ),
        (
            "[1.0000000000000001]",
            "`1.0000000000000001` has more significant digits than its value needs: write `1e0`",
        ),
        (
            "[1e-400]",
            "`1e-400` has more significant digits than its value needs: write `0e0`",
        ),
        ("[1e400]", "`1e400` lies beyond the range of binary64"),
        ("[-1e400]", "`-1e400` lies beyond the range of binary64"),
        ("[1.e5]", "`1.e5` stands for a number but is no JSON number"),
        ("[01]", "`01` stands for a number but is no JSON number"),
    ] {
        assert_eq!(
            gate(text),
            refused(&[&format!("spec/v.json: {problem}")]),
            "{text}"
        );
    }
    assert_eq!(
        gate("[0.50, 2.0e0, 1500.000, 0.10]"),
        Ok(()),
        "zeros at either end are no significant digits"
    );
    // 2^-25 = 2.98023223876953125e-8: two 17-digit forms read alike, Python's and Rust's.
    assert_eq!(
        gate("[2.9802322387695312e-08, 2.9802322387695313e-8]"),
        Ok(()),
        "either form of a tie"
    );
    assert_eq!(
        decimals_gate(&[
            (
                "a.json".to_owned(),
                "[0.30000000000000004441, 1]".to_owned()
            ),
            (
                "b.json".to_owned(),
                "[2.00000000000000001e0, 1e999]".to_owned()
            ),
        ]),
        refused(&[
            "a.json: `0.30000000000000004441` has more significant digits than its value needs: write `3.0000000000000004e-1`",
            "b.json: `2.00000000000000001e0` has more significant digits than its value needs: write `2e0`",
            "b.json: `1e999` lies beyond the range of binary64",
        ]),
        "every file, every decimal"
    );
}
