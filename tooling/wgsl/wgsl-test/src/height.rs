//! How tall naga's own tree of a shader is: the height of its tallest expression, as naga lowers it
//! and its writers recurse over it (a name a `let` gives read as a leaf), and the longest chain of
//! `if` statements nested along their `else` branches. Both are computed without recursion, so that
//! a tree of any height is measured on any stack: an expression's height in the order of naga's
//! arena of expressions, where every operand comes before what reads it, and the chains of `if`
//! with a stack of blocks.
//!
//! The depth scan ([`Depth`]) bounds these from the source, before naga reads
//! it; this reads naga's tree after, so that the scan's bound can be held to it (its tests'
//! law, and the fuzz target of `validate`).

#[cfg(test)]
#[path = "height_tests.rs"]
mod tests;

use naga::{
    Arena, Block, CooperativeData, Expression, Handle, ImageQuery, Module, SampleLevel, Statement,
};

use crate::depth::spawned;
use crate::validation::checked_spawned;
use crate::{Breadth, Depth, Invalid};

/// How tall naga's tree of a shader is ([`naga_height`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NagaHeight {
    /// The height of its tallest expression.
    expressions: u32,
    /// The longest chain of `if` nested along `else` branches.
    branches: u32,
}

impl NagaHeight {
    /// The height of the tallest expression of any of its functions, its entry points and the
    /// module itself (an override's or a constant's initializer), as naga lowers it and its writers
    /// recurse over it: a literal, a variable or an argument is 1, and every other expression one
    /// more than its tallest operand (`o[i]` on a storage array is a load of an access, so 3 for a
    /// literal index), an operand a `let` names counting 1, since naga's writers print its name
    /// where it is read; the expression the `let` names keeps its own height.
    #[must_use]
    pub const fn expressions(self) -> u32 {
        self.expressions
    }

    /// The longest chain of `if` statements each in the `else` branch of the one before:
    /// a chain of `else if`, or of `else { if … }`, which naga's tree does not tell apart.
    /// An `if` alone is 1; 0 when there is none.
    #[must_use]
    pub const fn branches(self) -> u32 {
        self.branches
    }
}

/// How tall naga's tree of `source` is, once it is validated as [`validate`](crate::validate)
/// validates it: within the default depth and breadth, naga reading it on a thread whose
/// stack the levels it reaches size.
///
/// # Errors
///
/// Returns what [`validate`](crate::validate) returns for a source it refuses.
pub fn naga_height(source: &str) -> Result<NagaHeight, Invalid> {
    naga_height_within(source, Depth::DEFAULT, Breadth::DEFAULT)
}

/// How tall naga's tree of `source` is, once it is validated within `depth` and `breadth`,
/// as [`validate_within`](crate::validate_within) validates it.
///
/// # Errors
///
/// Returns what [`validate_within`](crate::validate_within) returns for a source it refuses.
pub fn naga_height_within(
    source: &str,
    depth: Depth,
    breadth: Breadth,
) -> Result<NagaHeight, Invalid> {
    checked_spawned(source, depth, breadth, spawned, of)
}

/// How tall naga's tree `module` is.
pub(crate) fn of(module: &Module) -> NagaHeight {
    let functions = module
        .functions
        .iter()
        .map(|(_, function)| function)
        .chain(module.entry_points.iter().map(|entry| &entry.function));
    // The module's own expressions too, an override's or a constant's initializer, where no
    // `let` names anything.
    let (mut expressions, mut branches) =
        (arena_height(&module.global_expressions, |_| false), 0_u32);
    for function in functions {
        let named = &function.named_expressions;
        expressions = expressions.max(arena_height(&function.expressions, |operand| {
            named.contains_key(&operand)
        }));
        branches = branches.max(longest_chain(&function.body));
    }
    NagaHeight {
        expressions,
        branches,
    }
}

/// The height of naga's tree of the expressions of `arena`: each one more than its tallest
/// operand, an operand `named` (one a function's `let` statements name) a leaf of 1, as
/// naga's writers read its name, computed in the arena's order, where every operand comes
/// before what reads it, so with no recursion.
fn arena_height(arena: &Arena<Expression>, named: impl Fn(Handle<Expression>) -> bool) -> u32 {
    let mut heights: Vec<u32> = Vec::with_capacity(arena.len());
    for (_, expression) in arena.iter() {
        let tallest = operands(expression)
            .into_iter()
            .map(|operand| {
                if named(operand) {
                    1
                } else {
                    // An operand after what reads it, which naga's validator refuses
                    // (`check_dep`) and its front end never writes: counted as the arena's
                    // length, a height none in it passes, never as less.
                    heights
                        .get(operand.index())
                        .copied()
                        .unwrap_or_else(|| u32::try_from(arena.len()).unwrap_or(u32::MAX))
                }
            })
            .max()
            .unwrap_or(0);
        heights.push(tallest.saturating_add(1));
    }
    heights.into_iter().max().unwrap_or(0)
}

/// The expressions `expression` reads, naga's operands of it: every variant named and every
/// field of each, no `..`, so that a variant or a field a later naga adds fails to compile here
/// rather than counting as a leaf (a rule of this function held by review; the exact-height
/// tests hold each field it reads).
#[expect(
    clippy::too_many_lines,
    reason = "one arm per variant of naga's expressions, every field named: one match, which \
              the compiler holds exhaustive"
)]
fn operands(expression: &Expression) -> Vec<Handle<Expression>> {
    let present = |handles: &[Option<Handle<Expression>>]| {
        handles.iter().flatten().copied().collect::<Vec<_>>()
    };
    match expression {
        Expression::Literal(_)
        | Expression::Constant(_)
        | Expression::Override(_)
        | Expression::ZeroValue(_)
        | Expression::FunctionArgument(_)
        | Expression::GlobalVariable(_)
        | Expression::LocalVariable(_)
        | Expression::CallResult(_)
        | Expression::AtomicResult {
            ty: _,
            comparison: _,
        }
        | Expression::WorkGroupUniformLoadResult { ty: _ }
        | Expression::RayQueryProceedResult
        | Expression::SubgroupBallotResult
        | Expression::SubgroupOperationResult { ty: _ } => Vec::new(),
        Expression::Compose { ty: _, components } => components.clone(),
        Expression::Access { base, index } => vec![*base, *index],
        Expression::AccessIndex { base, index: _ } => vec![*base],
        Expression::Splat { size: _, value } => vec![*value],
        Expression::Swizzle {
            size: _,
            vector,
            pattern: _,
        } => vec![*vector],
        Expression::Load { pointer } => vec![*pointer],
        Expression::ImageSample {
            image,
            sampler,
            gather: _,
            coordinate,
            array_index,
            offset,
            level,
            depth_ref,
            clamp_to_edge: _,
        } => {
            let (first, second) = match *level {
                SampleLevel::Auto | SampleLevel::Zero => (None, None),
                SampleLevel::Exact(level) | SampleLevel::Bias(level) => (Some(level), None),
                SampleLevel::Gradient { x, y } => (Some(x), Some(y)),
            };
            present(&[
                Some(*image),
                Some(*sampler),
                Some(*coordinate),
                *array_index,
                *offset,
                first,
                second,
                *depth_ref,
            ])
        }
        Expression::ImageLoad {
            image,
            coordinate,
            array_index,
            sample,
            level,
        } => present(&[
            Some(*image),
            Some(*coordinate),
            *array_index,
            *sample,
            *level,
        ]),
        Expression::ImageQuery { image, query } => {
            let level = match *query {
                ImageQuery::Size { level } => level,
                ImageQuery::NumLevels | ImageQuery::NumLayers | ImageQuery::NumSamples => None,
            };
            present(&[Some(*image), level])
        }
        Expression::Unary { op: _, expr }
        | Expression::Derivative {
            axis: _,
            ctrl: _,
            expr,
        }
        | Expression::As {
            expr,
            kind: _,
            convert: _,
        }
        | Expression::Relational {
            fun: _,
            argument: expr,
        }
        | Expression::ArrayLength(expr)
        | Expression::RayQueryVertexPositions {
            query: expr,
            committed: _,
        }
        | Expression::RayQueryGetIntersection {
            query: expr,
            committed: _,
        } => vec![*expr],
        Expression::Binary { op: _, left, right } => vec![*left, *right],
        Expression::Select {
            condition,
            accept,
            reject,
        } => vec![*condition, *accept, *reject],
        Expression::Math {
            fun: _,
            arg,
            arg1,
            arg2,
            arg3,
        } => present(&[Some(*arg), *arg1, *arg2, *arg3]),
        Expression::CooperativeLoad {
            columns: _,
            rows: _,
            role: _,
            data:
                CooperativeData {
                    pointer,
                    stride,
                    row_major: _,
                },
        } => vec![*pointer, *stride],
        Expression::CooperativeMultiplyAdd {
            a: first,
            b: second,
            c: third,
        } => vec![*first, *second, *third],
    }
}

/// The longest chain of `if` nested along `else` branches in `body`, with a stack of the
/// blocks still to read, each with the chain it continues: an `if` in a block reached as an
/// `else` continues its chain, every other block starts none.
fn longest_chain(body: &Block) -> u32 {
    let mut longest = 0_u32;
    let mut pending: Vec<(&Block, u32)> = vec![(body, 0)];
    while let Some((block, chain)) = pending.pop() {
        for statement in block {
            for (inner, continued) in blocks(statement, chain) {
                pending.push((inner, continued));
            }
            if matches!(statement, Statement::If { .. }) {
                longest = longest.max(chain.saturating_add(1));
            }
        }
    }
    longest
}

/// The blocks `statement` holds, each with the chain of `if` it continues: an `if`'s `else`
/// one more than `chain`, every other block none. Every variant named, as in [`operands`].
fn blocks(statement: &Statement, chain: u32) -> Vec<(&Block, u32)> {
    match statement {
        Statement::Block(block) => vec![(block, 0)],
        Statement::If { accept, reject, .. } => {
            vec![(accept, 0), (reject, chain.saturating_add(1))]
        }
        Statement::Switch { cases, .. } => cases.iter().map(|case| (&case.body, 0)).collect(),
        Statement::Loop {
            body, continuing, ..
        } => vec![(body, 0), (continuing, 0)],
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
