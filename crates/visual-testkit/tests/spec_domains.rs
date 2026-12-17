//! Section 11 of `spec/visual-design.md` states the domains of instants and shutters, and what
//! falls outside them under an open shutter: each figure it states is the one the constants and
//! the constructors of `visual-core` give, recomputed here, so that the text cannot state another.

#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    use visual_core::{ImageRate, Instant, Shutter, VisualError};

    /// The visual design, as the repository holds it.
    const DESIGN: &str = include_str!("../../../spec/visual-design.md");

    /// `2` raised to `exponent`, written as the specification writes a power: `2⁹⁶`.
    fn power_of_two(exponent: u32) -> String {
        const SUPERSCRIPTS: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
        let digits: String = exponent
            .to_string()
            .chars()
            .map(|digit| {
                digit
                    .to_digit(10)
                    .and_then(|value| SUPERSCRIPTS.get(usize::try_from(value).ok()?).copied())
                    .unwrap_or(digit)
            })
            .collect();
        format!("2{digits}")
    }

    /// The paragraph of the design that opens with `opening`, up to the next blank line, or
    /// `None` when no paragraph opens so.
    fn paragraph(opening: &str) -> Option<&'static str> {
        let start = DESIGN.find(&format!("\n{opening}"))?;
        let rest = DESIGN.get(start..)?.strip_prefix('\n')?;
        Some(rest.split("\n\n").next().unwrap_or(rest))
    }

    /// The greatest common divisor of `first` and `second`, by Euclid's algorithm: a reference
    /// of this test, independent of the library's.
    const fn gcd(mut first: u128, mut second: u128) -> u128 {
        while let Some(remainder) = first.checked_rem(second) {
            (first, second) = (second, remainder);
        }
        first
    }

    #[test]
    fn states_the_instant_domain_as_the_constants_give_it() {
        let domains = paragraph("**Domains.**").expect("section 11's paragraph of domains");
        let bound = Instant::NUMERATOR_BOUND;
        assert_eq!(
            bound.count_ones(),
            1,
            "the numerator's bound is a power of two"
        );
        let numerator_bits = bound.trailing_zeros();
        let denominator_bits = u32::BITS;
        let stated = [
            format!("its numerator `a` below {}", power_of_two(numerator_bits)),
            format!(
                "its denominator `b` from 1 to {} − 1",
                power_of_two(denominator_bits)
            ),
            format!(
                "`b` from 1 to {} − 1 and `a` from 0 to `b`",
                power_of_two(denominator_bits)
            ),
            format!(
                "an instant's numerator at {} or above",
                power_of_two(numerator_bits)
            ),
            format!(
                "an image index below {} times a rate's denominator below {} stays below {}",
                power_of_two(u64::BITS),
                power_of_two(denominator_bits),
                power_of_two(numerator_bits)
            ),
            format!(
                "{} × {} = {}",
                power_of_two(numerator_bits),
                power_of_two(denominator_bits),
                power_of_two(u128::BITS)
            ),
        ];
        let missing: Vec<&String> = stated
            .iter()
            .filter(|text| !domains.contains(text.as_str()))
            .collect();
        assert_eq!(missing, Vec::<&String>::new(), "in: {domains}");
        // What the text states is what the constructors keep.
        assert!(Instant::new(bound - 1, 1).is_ok(), "the last numerator");
        assert_eq!(
            Instant::new(bound, 1),
            Err(VisualError::InvalidInstant {
                numerator: bound,
                denominator: 1
            }),
            "the bound itself"
        );
        assert!(Instant::new(1, u32::MAX).is_ok(), "the last denominator");
        assert_eq!(
            Instant::new(1, 0),
            Err(VisualError::InvalidInstant {
                numerator: 1,
                denominator: 0
            }),
            "a denominator of 0"
        );
        assert_eq!(
            Instant::new(2, 4),
            Err(VisualError::InvalidInstant {
                numerator: 2,
                denominator: 4
            }),
            "a fraction not reduced"
        );
        assert!(Shutter::new(1, 1).is_ok(), "a shutter of 1");
        assert_eq!(
            Shutter::new(u32::MAX, u32::MAX - 1),
            Err(VisualError::InvalidShutter {
                numerator: u32::MAX,
                denominator: u32::MAX - 1
            }),
            "a shutter above 1"
        );
        // The derivations: every image of every rate is an instant, and a numerator times a
        // 32-bit term fits a 128-bit integer.
        assert!(
            u128::from(u64::MAX) * u128::from(u32::MAX) < bound,
            "every image's numerator"
        );
        assert!(
            (bound - 1).checked_mul(u128::from(u32::MAX)).is_some(),
            "a product with a 32-bit term"
        );
    }

    #[test]
    fn states_what_falls_outside_the_domains_as_computed() {
        let outside =
            paragraph("**Outside the domains.**").expect("section 11's paragraph past the domains");
        let largest = u128::from(u32::MAX);
        // The end of image n at rate p / q under the shutter a / b is q (n b + a) / (p b).
        let denominator = u64::from(u32::MAX).checked_mul(u64::from(u32::MAX));
        assert!(denominator.is_some(), "p b fits 64 bits");
        let numerator = u128::from(u64::MAX)
            .checked_mul(largest)
            .and_then(|nb| nb.checked_add(largest))
            .and_then(|nba| nba.checked_mul(largest));
        assert!(numerator.is_some(), "q (n b + a) fits 128 bits");
        // The example: rate (2³² − 1) / (2³² − 2), shutter 1/3, image 0.
        let (rate_numerator, rate_denominator) = (u32::MAX, u32::MAX - 1);
        assert!(
            ImageRate::new(rate_numerator, rate_denominator).is_ok(),
            "a rate the library takes"
        );
        assert!(Shutter::new(1, 3).is_ok(), "a shutter the library takes");
        let (end_numerator, end_denominator) =
            (u128::from(rate_denominator), u128::from(rate_numerator) * 3);
        let divisor = gcd(end_numerator, end_denominator);
        let reduced = end_denominator / divisor;
        assert_eq!(reduced, 3 * largest, "already reduced");
        assert!(reduced > largest, "past an instant's 32 bits");
        let stated = [
            format!(
                "its denominator reaches `p b`, below {}",
                power_of_two(u64::BITS)
            ),
            format!("its numerator stays below {}", power_of_two(u128::BITS)),
            format!(
                "at rate ({two} − 1) / ({two} − 2) under the shutter 1/3, the end of image 0 has the reduced denominator 3 × ({two} − 1)",
                two = power_of_two(u32::BITS)
            ),
        ];
        let missing: Vec<&String> = stated
            .iter()
            .filter(|text| !outside.contains(text.as_str()))
            .collect();
        assert_eq!(missing, Vec::<&String>::new(), "in: {outside}");
    }
}
