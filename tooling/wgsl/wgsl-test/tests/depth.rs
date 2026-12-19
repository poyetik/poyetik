//! Runs, each in a process of its own, the sources that once made naga exhaust its stack
//! past the depth scan (finding C6 of the first deep review and cluster K1 of the second
//! of WGSL block 1 (#46)), so that a regression of the scan fails its test, never aborts the
//! whole test program; and a control showing that naga alone, with no scan, does abort.

#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    use std::process::{Command, ExitStatus};

    use wgsl_test::{Breadth, Depth, NagaHeight, Stage, naga_height_within, validate_within};

    /// The variable that makes a test the child that does its work.
    const CHILD: &str = "WGSL_TEST_DEPTH_CHILD";

    /// Runs `work` in a child: this test program again, filtered on the test `name`, with
    /// [`CHILD`] set to it; in the child, runs `work` itself. Gives the child's status, in the
    /// parent, once the child said it runs one test, so that a name that matches none (a test
    /// renamed) fails rather than passing on a child that ran nothing; in the child, `None`.
    fn in_child(name: &str, work: impl FnOnce()) -> Option<ExitStatus> {
        if std::env::var(CHILD).as_deref() == Ok(name) {
            work();
            return None;
        }
        let output = Command::new(std::env::current_exe().expect("the test program"))
            .args([name, "--exact", "--test-threads=1"])
            .env(CHILD, name)
            .output()
            .expect("the child runs");
        let said = String::from_utf8_lossy(&output.stdout);
        let ran = said
            .lines()
            .find(|line| line.starts_with("running "))
            .unwrap_or("nothing");
        assert!(
            ran == "running 1 test",
            "the child of {name} ran no test of that name: it said {ran:?}"
        );
        Some(output.status)
    }

    #[test]
    fn refuses_a_child_that_runs_no_test_of_its_name() {
        // The light review of the fixes of the fourth deep review of the WGSL proof suite's
        // catch-up, its nit R1-7: a child filtered on a name that matches no test ran nothing,
        // ended normally, and its test passed.
        let refused = std::panic::catch_unwind(|| in_child("tests::no_test_of_this_name", || ()));
        assert_eq!(
            refused
                .map_err(|panic| panic.downcast_ref::<String>().cloned())
                .err()
                .flatten()
                .as_deref(),
            Some(
                "the child of tests::no_test_of_this_name ran no test of that name: it said \
                 \"running 0 tests\""
            ),
            "refused, naming the test"
        );
    }

    /// A function returning `body`.
    fn returning(body: &str) -> String {
        format!("fn f(x: u32) -> u32 {{ return {body}; }}")
    }

    /// A chain of `operators` products.
    fn chain(operators: usize) -> String {
        format!("x{}", " * x".repeat(operators))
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
            &returning(&vec![chain(3_000); 20].join(" * array<u32, 1>(x)[0] * ")),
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
        // Finding M04 (A4-1) of the fourth catch-up deep review of the WGSL proof suite, reproduced
        // by its probe: `℘` (U+2118) is XID_Start, a letter to naga's lexer, but no
        // alphanumeric character, so a scan reading words as `char::is_alphanumeric` skipped
        // it, missed `℘<y, z>` as a template, and let each comma reset its count. The probe's
        // source: one left-associative chain of 1,800 segments, each 13 `+ x` and a
        // `+ ℘<y, z>`, 25,200 operators for naga, accepted at the default depth, and naga's
        // thread overflowed.
        refused_in_child(
            "tests::refuses_templates_on_an_identifier_naga_reads_as_a_letter_in_a_child",
            &letter_templates(),
        );
    }

    /// The probe's source of finding M04 of the fourth catch-up deep review of the WGSL proof
    /// suite: 1,800 segments, each 13 `* x` and a `* ℘<y, z>`.
    fn letter_templates() -> String {
        let segment = format!("{} * \u{2118}<y, z>", " * x".repeat(13));
        format!(
            "fn f(x: u32, y: u32, z: u32) -> u32 {{ return x{}; }}\n",
            segment.repeat(1_800)
        )
    }

    #[test]
    fn naga_alone_aborts_on_templates_on_a_letter_in_a_child() {
        // The control of the test above (finding L4-10 of the light review of the fixes of that
        // review): its own source, read by naga with no scan on a stack of 4 MiB, aborts the
        // child, so that its refusal is known to protect a child at risk.
        naga_alone_aborts(
            "tests::naga_alone_aborts_on_templates_on_a_letter_in_a_child",
            letter_templates(),
            4 << 20_u32,
        );
    }

    /// A thread far smaller than any naga needs for a deep source, its size explicit so that
    /// no `RUST_MIN_STACK` changes it: 256 KiB, the stack on which the pass 4b review's probe
    /// saw naga's module, dropped there, overflow.
    const SMALL: usize = 256 << 10_u32;

    /// The longest chain of `if` along `else` branches `Depth::MOST` accepts, 4,223: its
    /// 4,096 links of `else if` (a quarter of its 16,384 levels) inside 125 `else` blocks
    /// nested, the innermost a short-circuit, which naga lowers to an `if`, every brace naga
    /// lets nest used. naga's tree of it, one `if` in the `else` block of the one before, is
    /// dropped by a recursion as deep.
    fn longest_chain() -> String {
        let mut inner = format!(
            "if p {{ }} {}else {{ let t = p && q; }}",
            "else if q { } ".repeat(4_096)
        );
        for _ in 0..125_u32 {
            inner = format!("if p {{ }} else {{ {inner} }}");
        }
        format!("fn f(p: bool, q: bool) {{ {inner} }}\n")
    }

    /// Asserts that naga's tree of [`longest_chain`] holds its 4,223 `if`, at the edge of
    /// `Depth::MOST`, whose levels are asserted first.
    fn assert_the_longest_chain() {
        assert_eq!(
            Depth::MOST.levels(),
            16_384,
            "the levels the chain is sized from"
        );
        assert_eq!(
            naga_height_within(&longest_chain(), Depth::MOST, Breadth::MOST)
                .map(NagaHeight::if_chain),
            Ok(4_223),
            "the chain at the most depth"
        );
    }

    /// Asserts that a child ended on a stack overflow: not normally and, on Unix, by
    /// `SIGABRT`, so that a child failing for another reason (a panic, an exit) fails its
    /// control.
    fn assert_overflowed(status: ExitStatus) {
        assert!(!status.success(), "the child ended normally: {status}");
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt as _;
            assert_eq!(status.signal(), Some(6_i32), "SIGABRT, a stack overflow");
        }
    }

    #[test]
    fn validates_the_longest_chain_from_a_small_thread_in_a_child() {
        // Finding C4b-01 of pass 4b of the fourth deep review of the WGSL proof suite's catch-up:
        // naga's module was handed out of naga's thread and dropped on the caller's, so that a
        // caller on a small stack aborted on a source the scan accepts. Validated here from
        // such a thread: all of naga's work, the drop of its tree included, is on its own.
        let status = in_child(
            "tests::validates_the_longest_chain_from_a_small_thread_in_a_child",
            || {
                assert_the_longest_chain();
                let caller = std::thread::Builder::new()
                    .stack_size(SMALL)
                    .spawn(|| validate_within(&longest_chain(), Depth::MOST, Breadth::MOST))
                    .expect("a thread");
                assert_eq!(caller.join().expect("no panic"), Ok(()));
            },
        );
        if let Some(status) = status {
            assert!(status.success(), "the child ended {status}, not normally");
        }
    }

    #[test]
    fn naga_s_module_dropped_on_a_small_thread_aborts_in_a_child() {
        // The control of the test above: the module naga makes of the same source, parsed on a
        // large stack and dropped on a thread of `SMALL`, aborts the child, so that the test
        // above is known to catch a module handed out of naga's thread.
        let status = in_child(
            "tests::naga_s_module_dropped_on_a_small_thread_aborts_in_a_child",
            || {
                let reader = std::thread::Builder::new()
                    .stack_size(64 << 20_u32)
                    .spawn(|| naga::front::wgsl::parse_str(&longest_chain()))
                    .expect("a thread");
                let module = reader
                    .join()
                    .expect("no panic")
                    .expect("a source naga parses");
                let dropper = std::thread::Builder::new()
                    .stack_size(SMALL)
                    .spawn(move || drop(module))
                    .expect("a thread");
                drop(dropper.join());
            },
        );
        if let Some(status) = status {
            assert_the_longest_chain();
            assert_overflowed(status);
        }
    }

    /// The stack `height_tests`'s `measures_trees_taller_than_a_recursion_would_hold` measures
    /// naga's tallest trees on, explicit so that no `RUST_MIN_STACK` changes it.
    const WALKED: usize = 64 << 10_u32;

    /// The height of `handle`'s tree of operations in `arena`, by a recursion as deep as the
    /// tree: the walk naga's height must not be.
    fn recursive_height(
        arena: &naga::Arena<naga::Expression>,
        handle: naga::Handle<naga::Expression>,
    ) -> usize {
        match arena.try_get(handle) {
            Ok(naga::Expression::Binary { left, right, .. }) => recursive_height(arena, *left)
                .max(recursive_height(arena, *right))
                .saturating_add(1),
            _ => 1,
        }
    }

    /// The longest chain of `if` in `block`, by a recursion as deep as the chain.
    fn recursive_chain(block: &naga::Block) -> usize {
        block
            .iter()
            .map(|statement| {
                if let naga::Statement::If { accept, reject, .. } = statement {
                    recursive_chain(accept)
                        .max(recursive_chain(reject))
                        .saturating_add(1)
                } else {
                    0
                }
            })
            .max()
            .unwrap_or(0)
    }

    /// The tallest tree of the one function of `module`, walked recursively.
    fn walked_expressions(module: &naga::Module) -> usize {
        module
            .functions
            .iter()
            .map(|(_, function)| {
                function
                    .expressions
                    .iter()
                    .map(|(handle, _)| handle)
                    .next_back()
                    .map_or(0, |last| recursive_height(&function.expressions, last))
            })
            .max()
            .unwrap_or(0)
    }

    /// The longest chain of `if` of the functions of `module`, walked recursively.
    fn walked_chain(module: &naga::Module) -> usize {
        module
            .functions
            .iter()
            .map(|(_, function)| recursive_chain(&function.body))
            .max()
            .unwrap_or(0)
    }

    /// What `walk` measures of naga's module of `source`, the module made and dropped on a
    /// large thread and walked on one of `stack`.
    fn walked_on(stack: usize, source: String, walk: fn(&naga::Module) -> usize) -> usize {
        std::thread::Builder::new()
            .stack_size(64 << 20_u32)
            .spawn(move || {
                let module = naga::front::wgsl::parse_str(&source).expect("a source naga parses");
                std::thread::scope(|scope| {
                    std::thread::Builder::new()
                        .stack_size(stack)
                        .spawn_scoped(scope, || walk(&module))
                        .expect("a thread")
                        .join()
                        .expect("no panic")
                })
            })
            .expect("a thread")
            .join()
            .expect("no panic")
    }

    /// Asserts that `walk`, recursive, measures `tall` of `source` on a large stack, in the
    /// parent, and aborts on a thread of `WALKED`, in a child of the test `name`.
    fn recursion_overflows_in_child(
        name: &str,
        source: &str,
        walk: fn(&naga::Module) -> usize,
        tall: usize,
    ) {
        let status = in_child(name, || {
            assert_eq!(
                walked_on(WALKED, source.to_owned(), walk),
                tall,
                "the small thread"
            );
        });
        if let Some(status) = status {
            assert_eq!(
                walked_on(64 << 20_u32, source.to_owned(), walk),
                tall,
                "the walk measures the tree"
            );
            assert_overflowed(status);
        }
    }

    #[test]
    fn a_recursive_walk_of_naga_s_tallest_expression_overflows_a_small_thread_in_a_child() {
        // The control of `measures_trees_taller_than_a_recursion_would_hold`'s products (pass
        // 4b of the fourth deep review of the WGSL proof suite's catch-up, its finding C4b-33): a
        // walk recursing over the same tree, on the same stack, aborts.
        recursion_overflows_in_child(
            "tests::a_recursive_walk_of_naga_s_tallest_expression_overflows_a_small_thread_in_a_child",
            &returning(&chain(4_096)),
            walked_expressions,
            4_097,
        );
    }

    #[test]
    fn a_recursive_walk_of_naga_s_longest_chain_overflows_a_small_thread_in_a_child() {
        // The control of the same test's chain of `if`.
        let links = " else if x == 1u { }".repeat(1_024);
        recursion_overflows_in_child(
            "tests::a_recursive_walk_of_naga_s_longest_chain_overflows_a_small_thread_in_a_child",
            &format!("fn f(x: u32) {{ if x == 0u {{ }}{links} }}"),
            walked_chain,
            1_025,
        );
    }

    #[test]
    fn naga_alone_aborts_on_a_deep_chain_in_a_child() {
        // The control: the same depth, read by naga with no scan on a stack of 4 MiB, aborts
        // the child, so that a child the scan protects is known to have been at risk.
        naga_alone_aborts(
            "tests::naga_alone_aborts_on_a_deep_chain_in_a_child",
            returning(&chain(60_000)),
            4 << 20_u32,
        );
    }

    /// Asserts that naga alone, with no scan, reading `source` on a thread of `stack` bytes,
    /// aborts the child of the test `name` on a stack overflow.
    fn naga_alone_aborts(name: &str, source: String, stack: usize) {
        let status = in_child(name, || {
            let reader = std::thread::Builder::new()
                .stack_size(stack)
                .spawn(move || drop(naga::front::wgsl::parse_str(&source)))
                .expect("a thread");
            drop(reader.join());
        });
        if let Some(status) = status {
            assert_overflowed(status);
        }
    }
}
