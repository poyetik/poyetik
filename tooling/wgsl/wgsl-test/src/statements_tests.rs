//! Tests of the classifier of naga's statements: the roles of each block-holding statement
//! as naga lowers it, and none for a statement that holds no block.

use super::{Role, blocks};

/// The roles of the blocks of each statement of the one function of `source` that holds
/// any, in order.
fn roles(source: &str) -> Vec<Vec<Role>> {
    let module = naga::front::wgsl::parse_str(source).expect("a source naga parses");
    let (_, function) = module.functions.iter().next().expect("a function");
    function
        .body
        .iter()
        .map(|statement| {
            blocks(statement)
                .into_iter()
                .map(|(_, role)| role)
                .collect::<Vec<_>>()
        })
        .filter(|found| !found.is_empty())
        .collect()
}

#[test]
fn gives_each_block_its_role() {
    assert_eq!(roles("fn f() { { } }"), [vec![Role::Plain]], "a block");
    assert_eq!(
        roles("fn f(x: u32) { if x == 0u { } else { } }"),
        [vec![Role::Accept, Role::Reject]],
        "an if"
    );
    assert_eq!(
        roles("fn f(x: u32) { switch x { case 1u { } case 2u { } default { } } }"),
        [vec![Role::Case, Role::Case, Role::Case]],
        "a switch of three cases"
    );
    assert_eq!(
        roles("fn f() { loop { break; continuing { } } }"),
        [vec![Role::Body, Role::Continuing]],
        "a loop"
    );
}

#[test]
fn gives_no_block_to_a_statement_that_holds_none() {
    // An emitted product, a store, a call and a return, each present, and none given a block.
    let module = naga::front::wgsl::parse_str(
        "fn g() { } fn f(x: u32) -> u32 { var v = x; v = x * x; g(); return v; }",
    )
    .expect("a source naga parses");
    let (_, function) = module.functions.iter().nth(1).expect("the second function");
    let kinds: Vec<&str> = function
        .body
        .iter()
        .map(|statement| {
            if matches!(statement, naga::Statement::Emit(_)) {
                "emit"
            } else if matches!(statement, naga::Statement::Store { .. }) {
                "store"
            } else if matches!(statement, naga::Statement::Call { .. }) {
                "call"
            } else if matches!(statement, naga::Statement::Return { .. }) {
                "return"
            } else {
                "another"
            }
        })
        .collect();
    for kind in ["emit", "store", "call", "return"] {
        assert!(kinds.contains(&kind), "{kind} among {kinds:?}");
    }
    let holding: Vec<String> = function
        .body
        .iter()
        .filter(|statement| !blocks(statement).is_empty())
        .map(|statement| format!("{statement:?}"))
        .collect();
    assert_eq!(holding, Vec::<String>::new(), "a block in {kinds:?}");
}

#[test]
fn gives_the_blocks_themselves_in_naga_s_order() {
    // The blocks handed out are the statement's own: the accept block holds the return of 1,
    // the else block an emitted sum and its return, told apart by their lengths.
    let module = naga::front::wgsl::parse_str(
        "fn f(x: u32) -> u32 { if x == 0u { return 1u; } else { let y = x + 1u; return y; } }",
    )
    .expect("a source naga parses");
    let (_, function) = module.functions.iter().next().expect("a function");
    let lengths: Vec<Vec<(usize, Role)>> = function
        .body
        .iter()
        .map(|statement| {
            blocks(statement)
                .into_iter()
                .map(|(block, role)| (block.len(), role))
                .collect::<Vec<_>>()
        })
        .filter(|found| !found.is_empty())
        .collect();
    assert_eq!(lengths, [vec![(1, Role::Accept), (2, Role::Reject)]]);
}
