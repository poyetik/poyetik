//! The blocks of statements each of naga's statements holds, each with the role it plays: the
//! one exhaustive reading of naga's `Statement` in this crate, which every walk of naga's
//! tree reads (the chains of `if` naga's height measures, the loops validation refuses, and
//! the ways out of them), so that a statement naga adds is classified once, where the
//! compiler asks for it.

#[cfg(test)]
#[path = "statements_tests.rs"]
mod tests;

use naga::{Block, Statement};

/// What a block is to the statement that holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// The block of a `{ … }` statement: run in place.
    Plain,
    /// An `if`'s block run when its condition holds.
    Accept,
    /// An `if`'s `else` block, where an `if` continues the chain.
    Reject,
    /// A case of a `switch`, out of which a `break` exits the `switch`.
    Case,
    /// A loop's body, out of which a `break` exits the loop.
    Body,
    /// A loop's `continuing` block.
    Continuing,
}

/// The blocks `statement` holds, in naga's order, each with its role; none for a statement
/// that holds no block. Every variant named, so that a new one does not compile unread.
pub(crate) fn blocks(statement: &Statement) -> Vec<(&Block, Role)> {
    match statement {
        Statement::Block(block) => vec![(block, Role::Plain)],
        Statement::If { accept, reject, .. } => {
            vec![(accept, Role::Accept), (reject, Role::Reject)]
        }
        Statement::Switch { cases, .. } => {
            cases.iter().map(|case| (&case.body, Role::Case)).collect()
        }
        Statement::Loop {
            body, continuing, ..
        } => vec![(body, Role::Body), (continuing, Role::Continuing)],
        Statement::Emit(_)
        | Statement::Break
        | Statement::Continue
        | Statement::Return { .. }
        | Statement::Kill
        | Statement::ControlBarrier(_)
        | Statement::MemoryBarrier(_)
        | Statement::Store { .. }
        | Statement::ImageStore { .. }
        | Statement::Atomic { .. }
        | Statement::ImageAtomic { .. }
        | Statement::WorkGroupUniformLoad { .. }
        | Statement::Call { .. }
        | Statement::RayQuery { .. }
        | Statement::RayPipelineFunction(_)
        | Statement::SubgroupBallot { .. }
        | Statement::SubgroupGather { .. }
        | Statement::SubgroupCollectiveOperation { .. }
        | Statement::CooperativeStore { .. } => Vec::new(),
    }
}
