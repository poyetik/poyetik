//! Tests of the reader of LLVM's textual IR.

use alloc::string::String;
use alloc::vec::Vec;

use super::{FloatTest, Tested, float_tests, linked_functions};

/// The finding of a comparison in `function`.
fn test(function: &str, predicate: &str, tested: Tested) -> FloatTest {
    FloatTest {
        function: function.to_owned(),
        predicate: predicate.to_owned(),
        tested,
    }
}

/// The IR a probe of 2026-11-30 gave: the rewrite of #24 step 180, a test of bits turned
/// into a comparison with zero, after LTO, on wasm32.
const PROBED: &str = "\
; ModuleID = 'top.d1f6a7a6a4ff4b4a-cgu.0'
define dso_local noundef zeroext i1 @planted(float noundef %x) unnamed_addr #0 !guid !6 {
start:
  %_0 = tail call fastcc noundef zeroext i1 @_RNvCslUGtTbbJOaS_3dep9zero_bits(float noundef %x)
  ret i1 %_0
}

define internal fastcc noundef zeroext i1 @_RNvCslUGtTbbJOaS_3dep9zero_bits(float noundef %0) unnamed_addr #1 !guid !7 {
  %2 = fcmp oeq float %0, 0.000000e+00
  ret i1 %2
}
declare i1 @llvm.is.fpclass.f32(float, i32 immarg)
";

#[test]
fn finds_the_rewrite_the_probe_saw() {
    assert_eq!(
        float_tests(PROBED),
        Ok(vec![test(
            "_RNvCslUGtTbbJOaS_3dep9zero_bits",
            "oeq",
            Tested::Zero
        )])
    );
}

#[test]
fn tells_each_constant_apart() {
    for (operands, kind, tested) in [
        ("%x, 0.000000e+00", "float", Some(Tested::Zero)),
        ("%x, -0.000000e+00", "double", Some(Tested::Zero)),
        ("0.000000e+00, %x", "float", Some(Tested::Zero)),
        ("%x, f0x80000000", "float", Some(Tested::Zero)),
        // 2^-149 and 2^-1074, the smallest subnormals, as LLVM writes them: a float's
        // constant is its own eight hexadecimal digits, never read as a double's.
        ("%x, f0x00000001", "float", Some(Tested::Subnormal)),
        ("%x, f0x0000000000000001", "double", Some(Tested::Subnormal)),
        ("%x, f0x807FFFFF", "float", Some(Tested::Subnormal)),
        // The smallest normals, 2^-126 and 2^-1022, of either sign.
        ("%x, f0x00800000", "float", Some(Tested::SmallestNormal)),
        (
            "%x, f0x0010000000000000",
            "double",
            Some(Tested::SmallestNormal),
        ),
        (
            "%x, f0x8010000000000000",
            "double",
            Some(Tested::SmallestNormal),
        ),
        // 2^-126 is a normal double, far above double's smallest normal.
        ("%x, f0x3810000000000000", "double", None),
        // The next float above the smallest normal.
        ("%x, f0x00800001", "float", None),
        ("%x, 1.500000e+00", "float", None),
        ("%x, -2.500000e-300", "double", None),
        ("%x, 4.940656e-324", "double", Some(Tested::Subnormal)),
        ("%x, f0x39B0000000000000", "double", None),
        ("%x, +inf", "double", None),
        ("-inf, %x", "float", None),
        ("%x, %y", "double", None),
    ] {
        let ir = format!("define void @f() {{\n  %c = fcmp olt {kind} {operands}, !dbg !4\n}}\n");
        assert_eq!(
            float_tests(&ir),
            Ok(tested
                .map(|tested| test("f", "olt", tested))
                .into_iter()
                .collect::<Vec<_>>()),
            "{operands} ({kind})"
        );
    }
}

#[test]
fn leaves_a_comparison_of_two_values_to_the_flush_points_and_the_host_mode_laws() {
    // Finding A1 of the fifth catch-up review of xtask and CI: the gate reads comparisons
    // with a zero, a subnormal or the smallest normal and class tests of a zero or a
    // subnormal, never a comparison of two values, though a flush can change its answer when
    // either is subnormal. Excluded on purpose: decision 11's flush points keep the stored
    // values out of the subnormal range, and the host-mode laws compare the state across
    // hosts.
    for kind in ["float", "double"] {
        let ir = format!("define void @f() {{\n  %c = fcmp olt {kind} %a, %b\n}}\n");
        assert_eq!(float_tests(&ir), Ok(Vec::new()), "{kind}");
    }
}

#[test]
fn takes_a_test_of_not_a_number_or_a_constant_answer_for_no_value_comparison() {
    for predicate in ["false", "ord", "uno", "true"] {
        let ir =
            format!("define void @f() {{\n  %c = fcmp {predicate} double %x, 0.000000e+00\n}}\n");
        assert_eq!(float_tests(&ir), Ok(Vec::new()), "{predicate}");
    }
    for predicate in [
        "oeq", "ueq", "une", "one", "olt", "ult", "ole", "ule", "ogt", "ugt", "oge", "uge",
    ] {
        let ir =
            format!("define void @f() {{\n  %c = fcmp {predicate} double %x, 0.000000e+00\n}}\n");
        assert_eq!(
            float_tests(&ir),
            Ok(vec![test("f", predicate, Tested::Zero)]),
            "{predicate}"
        );
    }
}

#[test]
fn reads_fast_math_flags_class_tests_and_quoted_names() {
    let ir = "define internal i1 @\"weird name\"(double %x) {\n  %a = fcmp nnan nsz une double %x, 0.000000e+00\n  %b = call i1 @llvm.is.fpclass.f64(double %x, i32 144)\n  ret i1 %b\n}\n";
    assert_eq!(
        float_tests(ir),
        Ok(vec![
            test("weird name", "une", Tested::Zero),
            test("weird name", "is.fpclass 144", Tested::Class),
        ])
    );
}

#[test]
fn keeps_a_class_test_only_when_its_mask_asks_about_a_zero_or_a_subnormal() {
    // Each class of the mask alone: signaling and quiet not-a-number, negative infinity,
    // normal, subnormal and zero, positive zero, subnormal, normal and infinity.
    for (mask, kept) in [
        (1_u32, false),
        (2, false),
        (4, false),
        (8, false),
        (16, true),
        (32, true),
        (64, true),
        (128, true),
        (256, false),
        (512, false),
        (1023, true),
        (240, true),
        (783, false),
    ] {
        for comment in ["", "/* (zero sub) */ "] {
            let ir = format!(
                "define void @f() {{\n  %b = tail call noundef i1 @llvm.is.fpclass.f32(float %x, {comment}i32 {mask})\n}}\n"
            );
            let expected: Vec<FloatTest> = if kept {
                vec![test("f", &format!("is.fpclass {mask}"), Tested::Class)]
            } else {
                Vec::new()
            };
            assert_eq!(float_tests(&ir), Ok(expected), "{mask} {comment}");
        }
    }
}

/// Asserts that a function holding the one line `body` is refused for `why`, the line
/// named by its number and its text.
fn refused(body: &str, why: &str) {
    let ir = format!("define void @f() {{\n{body}\n}}\n");
    assert_eq!(
        float_tests(&ir),
        Err(format!("line 2: {why}: {}", body.trim_start())),
        "{body}"
    );
}

#[test]
fn passes_over_a_declaration_and_metadata_holding_fcmp() {
    // Finding A2 of the fifth catch-up review of xtask and CI: every other line holding
    // `fcmp` is refused, these two hold no instruction.
    let ir = "declare i1 @llvm.experimental.constrained.fcmp.f64(double, double, metadata, \
              metadata)\n\
              define void @f() {\n\
              \x20 call void @fcmp_helper()\n\
              \x20 %r = call i1 @a.fcmp_bits(double %x)\n\
              \x20 ret void\n\
              }\n\
              !7 = !DISubprogram(name: \"fcmp_bits\", scope: !1)\n";
    // A name holding
    // `fcmp` is no comparison either.
    assert_eq!(float_tests(ir), Ok(Vec::new()));
}

#[test]
fn refuses_every_instruction_it_does_not_read() {
    for (body, why) in [
        (
            "  %c = fcmp olt <4 x float> %x, zeroinitializer",
            "an fcmp of a type the gate does not read",
        ),
        (
            "  %c = fcmp olt half %x, 0xH0000",
            "an fcmp of a type the gate does not read",
        ),
        (
            "  %c = fcmp bad float %x, %y",
            "an fcmp with no predicate the gate knows",
        ),
        ("  %c = fcmp olt float %x", "an fcmp with one operand"),
        (
            "  %c = fcmp olt float %x, %y, %z",
            "an fcmp with more than two operands",
        ),
        (
            "  %c = select i1 fcmp (float 1.0, float 2.0), i1 0, i1 1",
            "an fcmp that is not an instruction the gate reads",
        ),
        // Finding A2 of the fifth catch-up review of xtask and CI: the constrained
        // comparisons, quiet and signaling, hold `fcmp` with no space after it, and were
        // skipped.
        (
            "  %c = call i1 @llvm.experimental.constrained.fcmp.f64(double %x, double \
             0.000000e+00, metadata !\"olt\", metadata !\"fpexcept.strict\")",
            "an fcmp that is not an instruction the gate reads",
        ),
        (
            "  %c = call i1 @llvm.experimental.constrained.fcmps.f32(float %x, float \
             0.000000e+00, metadata !\"oeq\", metadata !\"fpexcept.strict\")",
            "an fcmp that is not an instruction the gate reads",
        ),
        (
            "  %b = call i1 @llvm.is.fpclass.f32(float %x, i32 %m)",
            "a class test with no mask the gate reads",
        ),
        (
            "  %b = call i1 @llvm.is.fpclass.f32(float %x, i32 1024)",
            "a class test with no mask the gate reads",
        ),
        (
            "  %b = call i1 @llvm.is.fpclass.f32(float %x, i32 )",
            "a class test with no mask the gate reads",
        ),
        (
            // A sign the standard parser reads, which LLVM never writes.
            "  %b = call i1 @llvm.is.fpclass.f32(float %x, i32 +16)",
            "a class test with no mask the gate reads",
        ),
        (
            "  %b = call i1 @llvm.is.fpclass.f32(float %x, i64 16)",
            "a class test with no mask the gate reads",
        ),
        (
            "  %b = call i1 @llvm.is.fpclass.f32(float %x, i32 16",
            "a class test with no mask the gate reads",
        ),
        (
            "  %b = call i1 @llvm.is.fpclass.f32(float %x, // */ i32 16)",
            "a class test with no mask the gate reads",
        ),
        (
            "  %b = call i1 @llvm.is.fpclass.f32(float %x)",
            "a class test with no mask the gate reads",
        ),
        (
            "  store ptr @llvm.is.fpclass.f32, ptr %p",
            "a class test that is not a call",
        ),
    ] {
        refused(body, why);
    }
}

#[test]
fn refuses_every_operand_it_does_not_read() {
    for (body, why) in [
        (
            "  %c = fcmp olt float %x, undef",
            "an operand the gate does not read: undef",
        ),
        (
            "  %c = fcmp olt double %x, 0x0010000000000000",
            "an operand the gate does not read: 0x0010000000000000",
        ),
        (
            "  %c = fcmp olt double %x, 1.5",
            "an operand the gate does not read: 1.5",
        ),
        (
            "  %c = fcmp olt double %x, 1.500000e+0",
            "an operand the gate does not read: 1.500000e+0",
        ),
        (
            "  %c = fcmp olt double %x, 1.500000e+0000",
            "an operand the gate does not read: 1.500000e+0000",
        ),
        (
            "  %c = fcmp olt double %x, 1.50000e+00",
            "an operand the gate does not read: 1.50000e+00",
        ),
        (
            "  %c = fcmp olt double %x, 15.000000e+00",
            "an operand the gate does not read: 15.000000e+00",
        ),
        (
            "  %c = fcmp olt double %x, x.000000e+00",
            "an operand the gate does not read: x.000000e+00",
        ),
        (
            "  %c = fcmp olt double %x, 1.00000xe+00",
            "an operand the gate does not read: 1.00000xe+00",
        ),
        (
            "  %c = fcmp olt double %x, 1.000000e+0x",
            "an operand the gate does not read: 1.000000e+0x",
        ),
        (
            "  %c = fcmp olt double %x, 1.000000x+00",
            "an operand the gate does not read: 1.000000x+00",
        ),
        (
            "  %c = fcmp olt double %x, 1000000e+00",
            "an operand the gate does not read: 1000000e+00",
        ),
        (
            "  %c = fcmp olt double %x, 1.000000e00",
            "an operand the gate does not read: 1.000000e00",
        ),
        (
            "  %c = fcmp olt double %x, -nan",
            "an operand the gate does not read: -nan",
        ),
        (
            "  %c = fcmp olt float %x, f0x0010000000000000",
            "a hexadecimal constant the gate does not read: f0x0010000000000000",
        ),
        (
            "  %c = fcmp olt double %x, f0x00800000",
            "a hexadecimal constant the gate does not read: f0x00800000",
        ),
        (
            "  %c = fcmp olt float %x, f0x0080000G",
            "a hexadecimal constant the gate does not read: f0x0080000G",
        ),
        (
            // A sign the standard parser reads, as many characters as a float's digits.
            "  %c = fcmp olt float %x, f0x+0800000",
            "a hexadecimal constant the gate does not read: f0x+0800000",
        ),
    ] {
        refused(body, why);
    }
}

#[test]
fn refuses_a_float_test_outside_a_function_and_a_function_badly_laid_out() {
    for (ir, why) in [
        (
            "  %c = fcmp olt float %x, %y\n",
            "line 1: a float test outside a function: %c = fcmp olt float %x, %y",
        ),
        (
            "define void @f() {\ndefine void @g() {\n}\n",
            "line 2: a function defined inside another: define void @g() {",
        ),
        (
            "define void @() {\n}\n",
            "line 1: a definition with no name: define void @() {",
        ),
        ("define void @f() {\n", "the function f does not close"),
    ] {
        assert_eq!(float_tests(ir), Err(String::from(why)), "{ir}");
    }
}

#[test]
fn keys_a_function_by_its_path_without_the_crate_hashes() {
    // Symbols of the shipped engine module, read from its IR on 2026-11-30: a method, a
    // generic instantiated in another crate with a const argument, and a function of libm.
    for (symbol, key) in [
        (
            "_RNvMs2_NtCskvQkMQQkR5j_10audio_core7limiterNtB5_15LimiterSettings3new",
            "<audio_core::limiter::LimiterSettings>::new",
        ),
        (
            "_RINvMs1_NtCskvQkMQQkR5j_10audio_core6outputINtB6_6StreamNtNtB8_4math8Binary64E18replace_then_limitKj40_ECsdHEjidA0tNx_10audio_host",
            "<audio_core::output::Stream<audio_core::math::Binary64>>::replace_then_limit::<64>",
        ),
        (
            "_RNvNtNtCsi2Md6BXtmUV_4libm4math4sqrt4sqrt",
            "libm::math::sqrt::sqrt",
        ),
        // The same method under another crate hash, as after a version bump: the same key.
        (
            "_RNvMs2_NtCs0000000000_10audio_core7limiterNtB5_15LimiterSettings3new",
            "<audio_core::limiter::LimiterSettings>::new",
        ),
        ("planted", "planted"),
    ] {
        assert_eq!(test(symbol, "oeq", Tested::Zero).key(), key, "{symbol}");
    }
}

#[test]
fn names_each_kind_of_test_as_a_review_writes_it() {
    assert_eq!(
        [
            Tested::Zero,
            Tested::Subnormal,
            Tested::SmallestNormal,
            Tested::Class
        ]
        .map(Tested::name),
        ["zero", "subnormal", "smallest normal", "class"]
    );
}

/// A run of bytes as the WebAssembly format writes it: its length (one byte, under 128),
/// then the bytes.
fn sized(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![u8::try_from(bytes.len()).unwrap_or(u8::MAX)];
    out.extend_from_slice(bytes);
    out
}

/// A module of version 1 holding `sections`, each an id and its content.
fn module(sections: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    for (id, content) in sections {
        out.push(*id);
        out.extend(sized(content));
    }
    out
}

/// The `name` custom section holding `subsections`, each an id and its content.
fn name_section(subsections: &[(u8, Vec<u8>)]) -> (u8, Vec<u8>) {
    let mut content = sized(b"name");
    for (id, sub) in subsections {
        content.push(*id);
        content.extend(sized(sub));
    }
    (0, content)
}

/// The function names subsection naming `names`, indexed from 0.
fn function_names(names: &[&[u8]]) -> (u8, Vec<u8>) {
    let mut content = vec![u8::try_from(names.len()).unwrap_or(u8::MAX)];
    for (index, name) in (0_u8..).zip(names) {
        content.push(index);
        content.extend(sized(name));
    }
    (1, content)
}

#[test]
fn reads_the_functions_a_module_names() {
    let names = module(&[
        (1, vec![0x60, 0, 0]),
        (0, [sized(b"producers"), b"anything".to_vec()].concat()),
        name_section(&[
            (0, sized(b"module")),
            function_names(&[b"engine_limiter", b"_RNvNtNtCs1_4libm4math4sqrt4sqrt"]),
            (2, vec![0]),
        ]),
    ]);
    assert_eq!(
        linked_functions(&names),
        Ok(vec![
            String::from("engine_limiter"),
            String::from("_RNvNtNtCs1_4libm4math4sqrt4sqrt")
        ])
    );
    // Counts and sizes of several bytes: 130 names, a subsection of 392 bytes.
    let mut many = leb(130);
    for index in 0_u8..130 {
        many.extend([index & 0x7f, 1, b'f']);
    }
    let mut content = sized(b"name");
    content.push(1);
    content.extend(leb(many.len()));
    content.extend(&many);
    let mut bytes = b"\0asm\x01\0\0\0".to_vec();
    bytes.push(0);
    bytes.extend(leb(content.len()));
    bytes.extend(&content);
    assert_eq!(linked_functions(&bytes).map(|found| found.len()), Ok(130));
}

/// `value` in unsigned LEB128, seven bits a byte, low bits first.
fn leb(value: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = value;
    loop {
        let low = u8::try_from(rest & 0x7f).unwrap_or(0);
        rest >>= 7;
        if rest == 0 {
            out.push(low);
            return out;
        }
        out.push(low | 0x80);
    }
}

#[test]
fn writes_numbers_in_leb128_as_the_format_does() {
    assert_eq!(
        [0, 127, 128, 392, 624_485].map(leb),
        [
            vec![0],
            vec![0x7f],
            vec![0x80, 0x01],
            vec![0x88, 0x03],
            vec![0xe5, 0x8e, 0x26]
        ]
    );
}

#[test]
fn refuses_a_module_it_cannot_read_whole() {
    let named = name_section(&[function_names(&[b"f"])]);
    let mut truncated = module(core::slice::from_ref(&named));
    let _ = truncated.pop();
    let mut long_name = module(&[name_section(&[function_names(&[b"f"])])]);
    // The name's length, past the end of its subsection.
    let at = long_name.len() - 2;
    if let Some(length) = long_name.get_mut(at) {
        *length = 9;
    }
    for (bytes, why) in [
        (
            b"\0asm\x02\0\0\0".to_vec(),
            "not a WebAssembly module of version 1",
        ),
        (b"\0wasm".to_vec(), "not a WebAssembly module of version 1"),
        (
            module(&[]),
            "no function names: the module was stripped of its name section",
        ),
        (
            module(&[(0, sized(b"producers"))]),
            "no function names: the module was stripped of its name section",
        ),
        (
            module(&[name_section(&[(0, sized(b"module"))])]),
            "no function names: the module was stripped of its name section",
        ),
        (truncated, "a section that runs past its end"),
        (long_name, "a section that runs past its end"),
        (
            module(&[name_section(&[function_names(&[b"\xff"])])]),
            "a function name that is not UTF-8",
        ),
        (
            module(&[named.clone(), named]),
            "two lists of function names",
        ),
        (
            [
                b"\0asm\x01\0\0\0".as_slice(),
                &[1, 0x80, 0x80, 0x80, 0x80, 0x10],
            ]
            .concat(),
            "a number of more than 32 bits",
        ),
        (
            [
                b"\0asm\x01\0\0\0".as_slice(),
                &[1, 0x80, 0x80, 0x80, 0x80, 0x80, 0],
            ]
            .concat(),
            "a number of more than 32 bits",
        ),
        (
            [
                b"\0asm\x01\0\0\0".as_slice(),
                &[1, 0xff, 0xff, 0xff, 0xff, 0x0f],
            ]
            .concat(),
            "a section that runs past its end",
        ),
        (
            [b"\0asm\x01\0\0\0".as_slice(), &[1, 0x80]].concat(),
            "a section that runs past its end",
        ),
    ] {
        assert_eq!(
            linked_functions(&bytes),
            Err(String::from(why)),
            "{bytes:?}"
        );
    }
}
