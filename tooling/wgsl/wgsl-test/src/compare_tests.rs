//! Tests of the comparison with a reference: bit for bit, each tolerance at its edges and
//! around the special values, each refusal in its order, and every report on one line.

use core::cell::Cell;

use super::{Mismatch, Tolerance, Value, Values, compare, place, ulps_apart};

/// The tolerance the tests of a bound use, with its derivation.
fn two_ulps() -> Tolerance {
    Tolerance::ulps(2, "two roundings, each within one ulp").expect("a tolerance")
}

/// The first difference of `actual` from `expected`, as the report reads.
fn reported(actual: Values<'_>, expected: Values<'_>, tolerance: &Tolerance) -> String {
    compare(actual, expected, tolerance, None)
        .expect_err("a difference")
        .to_string()
}

#[test]
fn equal_values_of_each_kind_match_bit_for_bit() {
    let exact = Tolerance::Exact;
    for (actual, expected) in [
        (
            Values::U32(&[0, 7, u32::MAX]),
            Values::U32(&[0, 7, u32::MAX]),
        ),
        (
            Values::I32(&[-1_i32, 0_i32, i32::MIN]),
            Values::I32(&[-1_i32, 0_i32, i32::MIN]),
        ),
        (
            Values::F32(&[-0.0, f32::from_bits(0x7fc0_1234), f32::INFINITY]),
            Values::F32(&[-0.0, f32::from_bits(0x7fc0_1234), f32::INFINITY]),
        ),
        (Values::Bytes(&[0, 255]), Values::Bytes(&[0, 255])),
        (Values::F32(&[]), Values::F32(&[])),
    ] {
        assert_eq!(
            compare(actual, expected, &exact, None),
            Ok(()),
            "{actual:?}"
        );
    }
}

#[test]
fn values_are_equal_exactly_when_their_kind_and_their_bits_are() {
    // Distinct values, two of each kind at least, several of the same bits or the same
    // number: the two zeros, two payloads, the number 1 as each kind.
    let distinct = [
        Value::U32(0),
        Value::U32(1),
        Value::U32(0x3f80_0000),
        Value::I32(0_i32),
        Value::I32(1_i32),
        Value::I32(-1_i32),
        Value::F32(0.0),
        Value::F32(-0.0),
        Value::F32(1.0),
        Value::F32(f32::from_bits(1)),
        Value::F32(f32::from_bits(0x7fc0_0001)),
        Value::F32(f32::from_bits(0x7fc0_0002)),
        Value::Byte(0),
        Value::Byte(1),
    ];
    for (first, left) in distinct.iter().enumerate() {
        for (second, right) in distinct.iter().enumerate() {
            assert_eq!(left == right, first == second, "{left} and {right}");
        }
    }
}

#[test]
fn a_mismatch_holding_a_not_a_number_is_equal_to_itself() {
    let differs = || {
        compare(
            Values::F32(&[f32::from_bits(0x7fc0_0001)]),
            Values::F32(&[1.0]),
            &Tolerance::Exact,
            None,
        )
    };
    assert_eq!(differs(), differs(), "the same report, twice");
}

#[test]
fn bit_for_bit_tells_the_bits_apart() {
    let exact = Tolerance::Exact;
    assert_eq!(
        reported(Values::F32(&[1.0, -0.0]), Values::F32(&[1.0, 0.0]), &exact),
        "first difference at index 1: expected 0.0 (0x00000000), actual -0.0 (0x80000000), bit \
         for bit expected",
        "the two zeros"
    );
    assert_eq!(
        reported(
            Values::F32(&[f32::from_bits(0x7fc0_0001)]),
            Values::F32(&[f32::from_bits(0x7fc0_0002)]),
            &exact
        ),
        "first difference at index 0: expected NaN (0x7fc00002), actual NaN (0x7fc00001), bit \
         for bit expected",
        "two payloads"
    );
    assert_eq!(
        reported(Values::U32(&[5, 6, 7]), Values::U32(&[5, 9, 8]), &exact),
        "first difference at index 1: expected 9 (0x00000009), actual 6 (0x00000006), bit for \
         bit expected",
        "the first of two differences"
    );
    assert_eq!(
        reported(Values::I32(&[-3_i32]), Values::I32(&[3_i32]), &exact),
        "first difference at index 0: expected 3 (0x00000003), actual -3 (0xfffffffd), bit for bit expected",
        "an i32"
    );
    assert_eq!(
        reported(Values::Bytes(&[1, 2]), Values::Bytes(&[1, 0xab]), &exact),
        "first difference at index 1: expected 0xab, actual 0x02, bit for bit expected",
        "a byte"
    );
}

#[test]
fn refuses_values_of_another_kind_first() {
    let all = [
        Values::U32(&[1]),
        Values::I32(&[1_i32]),
        Values::F32(&[1.0]),
        Values::Bytes(&[1]),
    ];
    let names = ["u32", "i32", "f32", "bytes"];
    for (actual, actual_name) in all.iter().zip(names) {
        for (expected, expected_name) in all.iter().zip(names) {
            let found = compare(*actual, *expected, &Tolerance::Exact, None);
            if actual_name == expected_name {
                assert_eq!(found, Ok(()), "{actual_name}");
            } else {
                assert_eq!(
                    found,
                    Err(Mismatch::Kinds {
                        actual: actual_name,
                        expected: expected_name
                    }),
                    "{actual_name} against {expected_name}"
                );
            }
        }
    }
    assert_eq!(
        compare(Values::U32(&[]), Values::F32(&[1.0]), &two_ulps(), None)
            .map_err(|mismatch| mismatch.to_string()),
        Err("different kinds: u32 values compared with a reference of f32".to_owned()),
        "before the tolerance and the lengths"
    );
}

#[test]
fn refuses_a_tolerance_that_cannot_apply_before_the_lengths() {
    for (values, kind) in [
        (Values::U32(&[1]), "u32"),
        (Values::I32(&[1_i32]), "i32"),
        (Values::Bytes(&[1]), "bytes"),
    ] {
        for tolerance in [
            two_ulps(),
            Tolerance::absolute(1.0, "a bound").expect("a tolerance"),
        ] {
            assert_eq!(
                compare(values, values, &tolerance, None),
                Err(Mismatch::BadTolerance(format!(
                    "a tolerance on {kind}: only f32 values take one, the others are compared \
                     bit for bit"
                ))),
                "{kind} under {tolerance:?}"
            );
        }
    }
}

#[test]
fn refuses_a_tolerance_that_never_applies_when_it_is_made() {
    for derivation in ["", " \t\n"] {
        for made in [
            Tolerance::ulps(1, derivation),
            Tolerance::absolute(1.0, derivation),
        ] {
            assert_eq!(
                made.map(drop),
                Err(Mismatch::BadTolerance(
                    "a tolerance with no derivation: say why the bound holds".to_owned()
                )),
                "{derivation:?}"
            );
        }
    }
    for (max, shown) in [
        (f32::NAN, "NaN"),
        (f32::INFINITY, "inf"),
        (f32::NEG_INFINITY, "-inf"),
        (-1.0e-30, "-1e-30"),
    ] {
        assert_eq!(
            Tolerance::absolute(max, "a bound")
                .map(drop)
                .map_err(|mismatch| mismatch.to_string()),
            Err(format!(
                "bad tolerance: an absolute tolerance of {shown}: give a finite bound, not \
                 negative"
            )),
            "{shown}"
        );
    }
    assert_eq!(
        reported(
            Values::F32(&[0.0]),
            Values::F32(&[-0.0]),
            &Tolerance::default()
        ),
        "first difference at index 0: expected -0.0 (0x80000000), actual 0.0 (0x00000000), bit for \
         bit expected",
        "the default one, bit for bit"
    );
    for max in [0.0, -0.0, f32::MAX] {
        assert_eq!(
            compare(
                Values::F32(&[1.0]),
                Values::F32(&[1.0]),
                &Tolerance::absolute(max, "a bound").expect("a tolerance"),
                None
            ),
            Ok(()),
            "a bound of {max:?}"
        );
    }
}

#[test]
fn refuses_different_lengths_before_any_value() {
    for (actual, expected) in [(2, 3), (3, 2), (0, 1)] {
        let values = [1.0_f32, 2.0, 3.0];
        let found = compare(
            Values::F32(values.get(..actual).expect("in range")),
            Values::F32([9.0, 9.0, 9.0].get(..expected).expect("in range")),
            &Tolerance::Exact,
            None,
        );
        assert_eq!(
            found.as_ref().map_err(ToString::to_string),
            Err(format!(
                "different lengths: {actual} values compared with a reference of {expected}"
            )),
            "{actual} against {expected}"
        );
    }
}

#[test]
fn a_bound_in_ulps_holds_to_its_edge() {
    let tolerance = two_ulps();
    let one = 1.0_f32.to_bits();
    for apart in [0, 1, 2] {
        assert_eq!(
            compare(
                Values::F32(&[f32::from_bits(one.wrapping_add(apart))]),
                Values::F32(&[1.0]),
                &tolerance,
                None
            ),
            Ok(()),
            "{apart} ulps above"
        );
        assert_eq!(
            compare(
                Values::F32(&[f32::from_bits(one.wrapping_sub(apart))]),
                Values::F32(&[1.0]),
                &tolerance,
                None
            ),
            Ok(()),
            "{apart} ulps below"
        );
    }
    assert_eq!(
        reported(
            Values::F32(&[f32::from_bits(one.wrapping_add(3))]),
            Values::F32(&[1.0]),
            &tolerance
        ),
        "first difference at index 0: expected 1.0 (0x3f800000), actual 1.0000004 (0x3f800003), \
         3 ulps apart, at most 2 allowed: two roundings, each within one ulp",
        "one ulp past the bound"
    );
    assert_eq!(
        reported(
            Values::F32(&[f32::from_bits(one.wrapping_sub(3))]),
            Values::F32(&[1.0]),
            &tolerance
        ),
        "first difference at index 0: expected 1.0 (0x3f800000), actual 0.9999998 \
         (0x3f7ffffd), 3 ulps apart, at most 2 allowed: two roundings, each within one ulp",
        "one ulp past the bound, below"
    );
}

#[test]
fn places_each_float_in_the_order_of_the_number_line() {
    let smallest = f32::from_bits(1);
    assert_eq!(
        [
            -f32::MAX,
            -1.0,
            -smallest,
            -0.0,
            0.0,
            smallest,
            1.0,
            f32::MAX
        ]
        .map(place),
        [
            -0x7f7f_ffff_i64,
            -0x3f80_0000_i64,
            -1_i64,
            0_i64,
            0_i64,
            1_i64,
            0x3f80_0000_i64,
            0x7f7f_ffff_i64
        ],
        "negative below zero, positive above, each float one step from the next"
    );
}

#[test]
fn ulps_count_across_zero_and_to_the_largest_floats() {
    let smallest = f32::from_bits(1);
    assert_eq!(ulps_apart(0.0, -0.0), 0, "the two zeros are one");
    assert_eq!(ulps_apart(smallest, -smallest), 2, "across zero");
    assert_eq!(ulps_apart(-smallest, smallest), 2, "either way");
    assert_eq!(ulps_apart(smallest, 0.0), 1, "the smallest subnormal");
    assert_eq!(
        ulps_apart(f32::MAX, -f32::MAX),
        4_278_190_078,
        "twice 0x7f7fffff, beyond i32 and without overflow"
    );
    assert_eq!(
        ulps_apart(f32::MIN_POSITIVE, 0.0),
        0x0080_0000,
        "the subnormals"
    );
    assert_eq!(
        compare(
            Values::F32(&[-0.0, smallest]),
            Values::F32(&[0.0, -smallest]),
            &two_ulps(),
            None
        ),
        Ok(()),
        "within two ulps across zero"
    );
    assert_eq!(
        compare(
            Values::F32(&[f32::MAX]),
            Values::F32(&[-f32::MAX]),
            &Tolerance::ulps(4_278_190_078, "the widest finite span").expect("a tolerance"),
            None
        ),
        Ok(()),
        "the largest floats of both signs, at the bound"
    );
    assert_eq!(
        compare(
            Values::F32(&[f32::MAX]),
            Values::F32(&[-f32::MAX]),
            &Tolerance::ulps(4_278_190_077, "one short").expect("a tolerance"),
            None
        )
        .map_err(|mismatch| mismatch.to_string()),
        Err(
            "first difference at index 0: expected -3.4028235e38 (0xff7fffff), actual \
             3.4028235e38 (0x7f7fffff), 4278190078 ulps apart, at most 4278190077 allowed: \
             one short"
                .to_owned()
        ),
        "one ulp past the bound"
    );
}

/// Pins the maintainer's decision of 2026-11-20: a tolerance treats a NaN as bit for
/// bit does, matching the same bits only.
#[test]
fn a_tolerance_matches_a_value_that_is_not_finite_with_the_same_bits_only() {
    let nan = f32::from_bits(0x7fc0_0001);
    let other_nan = f32::from_bits(0xffc0_0002);
    for (tolerance, bound) in [
        (
            Tolerance::ulps(u32::MAX, "every float").expect("a tolerance"),
            "at most 4294967295 ulps allowed: every float",
        ),
        (
            Tolerance::absolute(f32::MAX, "every float").expect("a tolerance"),
            "at most 3.4028234663852886e38 allowed: every float",
        ),
    ] {
        assert_eq!(
            compare(
                Values::F32(&[nan, other_nan, f32::INFINITY, f32::NEG_INFINITY]),
                Values::F32(&[nan, other_nan, f32::INFINITY, f32::NEG_INFINITY]),
                &tolerance,
                None
            ),
            Ok(()),
            "the same bits under {tolerance:?}"
        );
        for (actual, expected) in [
            (nan, other_nan),
            (other_nan, nan),
            (nan, f32::from_bits(0x7fc0_0002)),
            (nan, 1.0),
            (1.0, nan),
            (nan, f32::INFINITY),
            (f32::INFINITY, nan),
            (f32::INFINITY, f32::MAX),
            (f32::MAX, f32::INFINITY),
            (f32::NEG_INFINITY, f32::INFINITY),
            (f32::NEG_INFINITY, -f32::MAX),
        ] {
            assert_eq!(
                reported(Values::F32(&[actual]), Values::F32(&[expected]), &tolerance),
                format!(
                    "first difference at index 0: expected {}, actual {}, not both finite, so \
                     equal only with the same bits ({bound})",
                    Value::F32(expected),
                    Value::F32(actual)
                ),
                "under {tolerance:?}"
            );
        }
    }
}

#[test]
fn an_absolute_bound_holds_to_its_edge() {
    let tolerance =
        Tolerance::absolute(0.25, "a quarter, the step of the grid").expect("a tolerance");
    assert_eq!(
        compare(
            Values::F32(&[1.25, 0.75, 1.0, -0.125, 1.125]),
            Values::F32(&[1.0, 1.0, 1.0, 0.125, 1.0]),
            &tolerance,
            None
        ),
        Ok(()),
        "at the bound either way, within it, and at it across zero"
    );
    assert_eq!(
        reported(Values::F32(&[1.5]), Values::F32(&[1.0]), &tolerance),
        "first difference at index 0: expected 1.0 (0x3f800000), actual 1.5 (0x3fc00000), 0.5 \
         apart, at most 0.25 allowed: a quarter, the step of the grid",
        "past the bound"
    );
    assert_eq!(
        reported(
            Values::F32(&[f32::from_bits(1.25_f32.to_bits().wrapping_add(1))]),
            Values::F32(&[1.0]),
            &tolerance
        ),
        "first difference at index 0: expected 1.0 (0x3f800000), actual 1.2500001 (0x3fa00001), \
         0.25000011920928955 apart, at most 0.25 allowed: a quarter, the step of the grid",
        "one ulp past the bound"
    );
    assert_eq!(
        reported(
            Values::F32(&[f32::MAX]),
            Values::F32(&[-f32::MAX]),
            &Tolerance::absolute(f32::MAX, "the largest").expect("a tolerance")
        ),
        "first difference at index 0: expected -3.4028235e38 (0xff7fffff), actual 3.4028235e38 \
         (0x7f7fffff), 6.805646932770577e38 apart, at most 3.4028234663852886e38 allowed: the largest",
        "a distance beyond f32, in f64"
    );
    assert_eq!(
        compare(
            Values::F32(&[-0.0]),
            Values::F32(&[0.0]),
            &Tolerance::absolute(0.0, "none").expect("a tolerance"),
            None
        ),
        Ok(()),
        "the two zeros are one number"
    );
}

#[test]
fn describes_the_inputs_of_the_first_difference_only() {
    let calls = Cell::new(0_u32);
    let describe = |index: usize| {
        calls.set(calls.get().wrapping_add(1));
        format!("x = {index}\nforged: line")
    };
    assert_eq!(
        compare(
            Values::U32(&[1, 2, 3, 4]),
            Values::U32(&[1, 0, 3, 0]),
            &Tolerance::Exact,
            Some(&describe)
        )
        .map_err(|mismatch| mismatch.to_string()),
        Err(
            "first difference at index 1: expected 0 (0x00000000), actual 2 (0x00000002), bit \
             for bit expected; inputs: x = 1\\u{a}forged: line"
                .to_owned()
        ),
        "the inputs at its index, on one line"
    );
    assert_eq!(calls.get(), 1, "described once");
    assert_eq!(
        compare(
            Values::U32(&[1]),
            Values::U32(&[1]),
            &Tolerance::Exact,
            Some(&describe)
        ),
        Ok(()),
        "a match"
    );
    assert_eq!(calls.get(), 1, "nothing described when nothing differs");
}

#[test]
fn says_each_mismatch_on_one_safe_line() {
    let lines = [
        Mismatch::NotWritten {
            group: 1,
            binding: 2,
        }
        .to_string(),
        Mismatch::BadTolerance("why\nnot".to_owned()).to_string(),
        Mismatch::Kinds {
            actual: "mixed or padded",
            expected: "f32",
        }
        .to_string(),
        Mismatch::Unread(crate::RunError::BadBuffer("gone\r".to_owned())).to_string(),
        reported(
            Values::F32(&[2.0]),
            Values::F32(&[1.0]),
            &Tolerance::ulps(0, "none\u{202e}").expect("a tolerance"),
        ),
        Mismatch::In {
            place: crate::Place::Binding {
                group: 0,
                binding: 3,
            },
            mismatch: Box::new(Mismatch::BadTolerance("why\nnot".to_owned())),
        }
        .to_string(),
    ];
    assert_eq!(
        lines,
        [
            "not written: group 1 binding 2 is no read_write buffer of the kernel",
            "bad tolerance: why\\u{a}not",
            "different kinds: mixed or padded values compared with a reference of f32: compare bytes",
            "unread: bad buffer: gone\\u{d}",
            "first difference at index 0: expected 1.0 (0x3f800000), actual 2.0 (0x40000000), \
             8388608 ulps apart, at most 0 allowed: none\\u{202e}",
            "group 0 binding 3: bad tolerance: why\\u{a}not",
        ],
        "each line"
    );
    assert_eq!(
        [
            Value::U32(10),
            Value::I32(-10),
            Value::F32(-1.5),
            Value::Byte(10),
        ]
        .map(|value| value.to_string()),
        [
            "10 (0x0000000a)",
            "-10 (0xfffffff6)",
            "-1.5 (0xbfc00000)",
            "0x0a"
        ],
        "each value"
    );
    let payload = Value::F32(f32::from_bits(0x7fc0_0001));
    assert_eq!(
        format!("{payload:?}"),
        "NaN (0x7fc00001)",
        "in a failed test, which prints Debug, as shown: its payload, not NaN alone"
    );
    let mismatch = Mismatch::BadTolerance("why\nnot".to_owned());
    assert_eq!(
        format!("{mismatch:?}"),
        "bad tolerance: why\\u{a}not",
        "a mismatch too"
    );
}

#[test]
fn f64_rounds_the_difference_of_two_floats_only_past_exponents_29_apart() {
    // Exponents 29 apart: the 53 bits of an f64 hold both 24-bit significands; 30 apart, not.
    let apart = |exponent: u32| {
        let large = f64::from(f32::from_bits(0x3fff_ffff));
        let small = f64::from(f32::from_bits(0x3f80_0001)) / f64::from(2_u32.pow(exponent));
        let difference = large - small;
        (difference + small).to_bits() == large.to_bits()
            && (large - difference).to_bits() == small.to_bits()
    };
    assert!(apart(29), "exponents 29 apart: exact");
    assert!(!apart(30), "exponents 30 apart: rounded");
}

#[test]
fn an_absolute_bound_holds_exactly_however_far_apart_the_values_lie() {
    // 2^30 and 2^-30, whose difference f64 rounds to 2^30: a refused pair at that tie is
    // more than the bound apart, and its report says so, never "at most" what it exceeds.
    let (large, small) = (f32::from_bits(0x4e80_0000), f32::from_bits(0x3080_0000));
    let bound = Tolerance::absolute(large, "the larger value").expect("a tolerance");
    let at_the_tie = "more than 1073741824.0 apart, at most 1073741824.0 allowed: the larger value";
    let beyond = "2147483648.0 apart, at most 1073741824.0 allowed: the larger value";
    for (actual, expected, said) in [
        (large, -small, Some(at_the_tie)),
        (large, small, None),
        (-large, small, Some(at_the_tie)),
        (-large, -small, None),
        (small, -large, Some(at_the_tie)),
        (small, large, None),
        (-small, large, Some(at_the_tie)),
        (-small, -large, None),
        (large, -large, Some(beyond)),
    ] {
        let compared = compare(
            Values::F32(&[actual]),
            Values::F32(&[expected]),
            &bound,
            None,
        );
        match said {
            None => assert!(
                compared.is_ok(),
                "{actual:?} against {expected:?}: within, beyond f64's rounding"
            ),
            Some(report) => assert!(
                matches!(&compared, Err(Mismatch::Differs { apart: Some(apart), .. }) if apart == report),
                "{actual:?} against {expected:?}: {compared:?}"
            ),
        }
    }
}

#[test]
fn shows_how_far_apart_made_safe_as_every_text_it_quotes() {
    // A difference built by a test, its distance holding a control character, prints it
    // escaped, as the inputs and the adapter are (finding D13-n5 of the second deep review
    // of WGSL block 1).
    assert_eq!(
        Mismatch::Differs {
            index: 0,
            expected: Value::U32(1),
            actual: Value::U32(2),
            apart: Some("one\napart".to_owned()),
            inputs: None,
            adapter: None,
        }
        .to_string(),
        "first difference at index 0: expected 1 (0x00000001), actual 2 (0x00000002), \
         one\\u{a}apart",
        "the distance escaped, on one line"
    );
}

#[test]
fn shows_a_place_in_a_failed_test_as_its_report_does() {
    // A failed test prints its error's `Debug`: a place's is its `Display`, as every error of
    // the crate's (the targeted review of finding A8-4 of the second deep review of WGSL
    // block 1).
    let place = crate::Place::Binding {
        group: 0,
        binding: 3,
    };
    assert_eq!(
        (format!("{place:?}"), place.to_string()),
        (
            "group 0 binding 3".to_owned(),
            "group 0 binding 3".to_owned()
        ),
        "the same words"
    );
}
