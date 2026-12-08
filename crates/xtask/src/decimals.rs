//! The decimals of the tracked JSON files ([`decimals_gate`]).

use crate::steps::{Failure, verdict};

/// The tokens of `text` that stand outside its strings and start a number (a `-` or a digit),
/// each running over the characters a JSON number can hold (`0-9`, `-`, `+`, `.`, `e`, `E`),
/// in order: what a JSON reader reads as numbers, and anything else written in their place.
fn number_tokens(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut in_string = false;
    let mut escaped = false;
    let mut start: Option<usize> = None;
    for (index, character) in text.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            continue;
        }
        let part = character.is_ascii_digit() || matches!(character, '-' | '+' | '.' | 'e' | 'E');
        match start {
            Some(begun) if !part => {
                tokens.extend(text.get(begun..index));
                start = None;
            }
            None if character.is_ascii_digit() || character == '-' => start = Some(index),
            _ => {}
        }
        in_string = start.is_none() && character == '"';
    }
    tokens.extend(start.and_then(|begun| text.get(begun..)));
    tokens
}

/// Whether `token` is a JSON number (RFC 8259, section 6):
/// `-? (0 | [1-9][0-9]*) (. [0-9]+)? ([eE] [-+]? [0-9]+)?`.
fn is_json_number(token: &str) -> bool {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let rest = token.strip_prefix('-').unwrap_or(token);
    let whole = digits(rest);
    // At least one digit, and no leading zero but a lone one.
    let integer_ok = whole > 0 && (whole == 1 || !rest.starts_with('0'));
    let Some(mut rest) = rest.get(whole..).filter(|_| integer_ok) else {
        return false;
    };
    if let Some(fraction) = rest.strip_prefix('.') {
        let count = digits(fraction);
        if count == 0 {
            return false;
        }
        rest = fraction.get(count..).unwrap_or_default();
    }
    if let Some(exponent) = rest.strip_prefix(['e', 'E']) {
        let exponent = exponent.strip_prefix(['-', '+']).unwrap_or(exponent);
        let count = digits(exponent);
        return count > 0 && count == exponent.len();
    }
    rest.is_empty()
}

/// The significant digits of the decimal `number` (a JSON number, or Rust's `{:e}` form of a
/// value), without leading or trailing zeros, and the power of ten of the first of them, or
/// `None` for a zero: `440.25` gives `("44025", 2)`, `1.5e-3` gives `("15", -3)`.
fn significant(number: &str) -> Option<(String, i64)> {
    let unsigned = number.strip_prefix('-').unwrap_or(number);
    let (mantissa, exponent) = unsigned
        .split_once(['e', 'E'])
        .map_or((unsigned, 0_i64), |(mantissa, exponent)| {
            (mantissa, exponent.parse().unwrap_or(0_i64))
        });
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all = format!("{whole}{fraction}");
    let leading = all.bytes().take_while(|&digit| digit == b'0').count();
    let digits = all.get(leading..).unwrap_or_default().trim_end_matches('0');
    (!digits.is_empty()).then(|| {
        let first = i64::try_from(whole.len())
            .unwrap_or(i64::MAX)
            .saturating_sub(i64::try_from(leading).unwrap_or(i64::MAX))
            .saturating_sub(1);
        (digits.to_owned(), exponent.saturating_add(first))
    })
}

/// Checks that every decimal of the tracked JSON files is read exactly, with the digits its
/// value needs.
///
/// A decimal is a number with a fraction or an exponent, in `sources` (each path with its
/// text). The gate checks that it is a JSON number, that it lies in the range of binary64, that
/// `serde_json`, as every crate reads it (`float_roundtrip`, `EVERY_DEPENDENT_FEATURES` of the
/// features gate), reads it as its correctly rounded value (Rust's `str::parse`), and that it
/// has no more significant digits than the shortest form of that value (zeros at either end are
/// no significant digits; where two forms of that length read alike, at a tie of their last
/// digit as `2^-25`, `2.9802322387695312e-8` or `…313e-8`, either is), so that every correctly
/// rounding reader, in Rust, TypeScript or Python, reads the same bits from the same digits
/// (`serde_json`'s default parser read `1.942890293094024e-14` an ulp off). An integer is left
/// to its readers, which read it exactly below 2^53.
///
/// # Errors
///
/// Returns every token in a number's place that is no JSON number, every decimal beyond the
/// range of binary64, read otherwise than correctly rounded, or with more significant digits
/// than its value needs.
pub fn decimals_gate(sources: &[(String, String)]) -> Result<(), Failure> {
    let mut problems = Vec::new();
    for (path, text) in sources {
        for token in number_tokens(text) {
            if !is_json_number(token) {
                problems.push(format!(
                    "{path}: `{token}` stands for a number but is no JSON number"
                ));
                continue;
            }
            if !token.contains(['.', 'e', 'E']) {
                continue;
            }
            let exact: f64 = token.parse().unwrap_or(f64::NAN);
            if !exact.is_finite() {
                problems.push(format!(
                    "{path}: `{token}` lies beyond the range of binary64"
                ));
                continue;
            }
            let read = serde_json::from_str::<f64>(token).unwrap_or(f64::NAN);
            if read.to_bits() != exact.to_bits() {
                problems.push(format!(
                    "{path}: serde_json reads `{token}` as {read:e} ({:#018x}), not its correctly \
                     rounded value {exact:e} ({:#018x}): it must request `float_roundtrip` \
                     (EVERY_DEPENDENT_FEATURES)",
                    read.to_bits(),
                    exact.to_bits()
                ));
            }
            let shortest = format!("{exact:e}");
            let count = |number: &str| significant(number).map_or(0, |(digits, _)| digits.len());
            if count(token) > count(&shortest) {
                problems.push(format!(
                    "{path}: `{token}` has more significant digits than its value needs: write \
                     `{shortest}`"
                ));
            }
        }
    }
    verdict(
        "every decimal of the tracked JSON files is read exactly, with the digits its value needs",
        problems,
    )
}

#[cfg(test)]
#[path = "decimals_tests.rs"]
mod tests;
