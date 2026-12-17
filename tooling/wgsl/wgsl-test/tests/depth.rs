//! Runs, each in a process of its own, the sources that once made naga exhaust its stack
//! past the depth scan (finding C6 of the first deep review and cluster K1 of the second
//! of WGSL block 1 (#46)), so that a regression of the scan fails its test, never aborts the
//! whole test program; and a control showing that naga alone, with no scan, does abort.

#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    use std::process::{Command, ExitStatus};

    use wgsl_test::{Breadth, Depth, Stage, validate_within};

    /// The variable that makes a test the child that does its work.
    const CHILD: &str = "WGSL_TEST_DEPTH_CHILD";

    /// Runs `work` in a child: this test program again, filtered on the test `name`, with
    /// [`CHILD`] set to it; in the child, runs `work` itself. Gives the child's status, in the
    /// parent; in the child, `None`.
    fn in_child(name: &str, work: impl FnOnce()) -> Option<ExitStatus> {
        if std::env::var(CHILD).as_deref() == Ok(name) {
            work();
            return None;
        }
        Some(
            Command::new(std::env::current_exe().expect("the test program"))
                .args([name, "--exact", "--test-threads=1"])
                .env(CHILD, name)
                .output()
                .expect("the child runs")
                .status,
        )
    }

    /// A function returning `body`.
    fn returning(body: &str) -> String {
        format!("fn f(x: u32) -> u32 {{ return {body}; }}")
    }

    /// A chain of `operators` additions.
    fn chain(operators: usize) -> String {
        format!("x{}", " + x".repeat(operators))
    }

    /// Asserts that `source`, far deeper than naga's stack allows, is refused as too deep by
    /// the scan, in a child of the test `name`, which ends normally.
    fn refused_in_child(name: &str, source: &str) {
        let status = in_child(name, || {
            let refused =
                validate_within(source, Depth::DEFAULT, Breadth::DEFAULT).expect_err("too deep");
            assert_eq!(refused.stage(), Stage::Depth, "{refused}");
        });
        if let Some(status) = status {
            assert!(status.success(), "the child ended {status}, not normally");
        }
    }

    #[test]
    fn refuses_deep_arguments_before_a_comma_in_a_child() {
        // 3 nested calls of 1,400 levels each side of their comma, as K1's A16-1: each item
        // within the limit, their sum far past it.
        let mut body = chain(1_400);
        for _ in 0..3_u32 {
            body = format!("max({body}, x) + {}", chain(1_400));
        }
        refused_in_child(
            "tests::refuses_deep_arguments_before_a_comma_in_a_child",
            &returning(&body),
        );
    }

    #[test]
    fn refuses_a_deep_expression_after_a_comment_ended_by_a_carriage_return_in_a_child() {
        refused_in_child(
            "tests::refuses_a_deep_expression_after_a_comment_ended_by_a_carriage_return_in_a_child",
            &returning(&format!("// c\r{}", chain(60_000))),
        );
    }

    #[test]
    fn refuses_template_commas_inside_a_chain_in_a_child() {
        refused_in_child(
            "tests::refuses_template_commas_inside_a_chain_in_a_child",
            &returning(&vec![chain(3_000); 20].join(" + array<u32, 1>(x)[0] + ")),
        );
    }

    #[test]
    fn refuses_a_member_chain_on_a_literal_in_a_child() {
        refused_in_child(
            "tests::refuses_a_member_chain_on_a_literal_in_a_child",
            &returning(&format!("1u{}", ".x".repeat(60_000))),
        );
    }

    #[test]
    fn refuses_else_if_chains_parted_by_a_direction_mark_in_a_child() {
        let links = " else\u{200e} if x == 1u { return 1u; }".repeat(20_000);
        refused_in_child(
            "tests::refuses_else_if_chains_parted_by_a_direction_mark_in_a_child",
            &format!("fn f(x: u32) -> u32 {{ if x == 0u {{ return 0u; }}{links} return 2u; }}"),
        );
    }

    #[test]
    fn refuses_templates_on_an_identifier_naga_reads_as_a_letter_in_a_child() {
        // Finding M04 (A4-1) of the fourth catch-up deep review of the WGSL trains, reproduced
        // by its probe: `℘` (U+2118) is XID_Start, a letter to naga's lexer, but no
        // alphanumeric character, so a scan reading words as `char::is_alphanumeric` skipped
        // it, missed `℘<y, z>` as a template, and let each comma reset its count. The probe's
        // source: one left-associative chain of 1,800 segments, each 13 `+ x` and a
        // `+ ℘<y, z>`, 25,200 operators for naga, accepted at the default depth, and naga's
        // thread overflowed.
        let segment = format!("{} + \u{2118}<y, z>", " + x".repeat(13));
        let source = format!(
            "fn f(x: u32, y: u32, z: u32) -> u32 {{ return x{}; }}\n",
            segment.repeat(1_800)
        );
        refused_in_child(
            "tests::refuses_templates_on_an_identifier_naga_reads_as_a_letter_in_a_child",
            &source,
        );
    }

    #[test]
    fn naga_alone_aborts_on_a_deep_chain_in_a_child() {
        // The control: the same depth, read by naga with no scan on a stack of 4 MiB, aborts
        // the child, so that a child the scan protects is known to have been at risk.
        let status = in_child(
            "tests::naga_alone_aborts_on_a_deep_chain_in_a_child",
            || {
                let source = returning(&chain(60_000));
                let reader = std::thread::Builder::new()
                    .stack_size(4 << 20_u32)
                    .spawn(move || drop(naga::front::wgsl::parse_str(&source)))
                    .expect("a thread");
                drop(reader.join());
            },
        );
        if let Some(status) = status {
            assert!(!status.success(), "the child ended normally: {status}");
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt as _;
                assert_eq!(status.signal(), Some(6_i32), "SIGABRT, a stack overflow");
            }
        }
    }
}
