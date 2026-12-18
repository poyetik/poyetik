//! How tall naga 30.0.2's own tree of a shader is, and the bound the depth scan's counts of
//! the source hold it to: the height of its tallest expression in each of naga's arenas, as
//! naga lowers it and its writers recurse over it (a name a `let` gives read as a leaf), and
//! the longest chain of `if` statements nested along their `else` branches. Every height is
//! computed with no recursion of its own, so that the walk's stack does not grow with the
//! tree's height: an expression's height in the order of naga's arena of expressions, where
//! every operand comes before what reads it, and the chains of `if` with a stack of blocks.
//! It runs on naga's thread, where the module is made and dropped; its tests measure the
//! tallest trees on a thread far smaller, where a recursive walk overflows.
//!
//! The depth scan ([`Depth`]) counts a source before naga reads it; this reads naga's tree
//! after, and [`held`] holds the tree to the counts (its tests' law, and the fuzz target of
//! `validate`). The heights follow naga's lowering at the version this crate pins: a test of
//! each mechanism the bound covers fails by name when an update changes one. Test support,
//! hidden from the documentation: the published crate promises nothing of naga's lowering.

#[cfg(test)]
#[path = "height_tests.rs"]
mod tests;

use alloc::collections::BTreeSet;
use core::fmt;

use naga::{
    Arena, Block, CooperativeData, Expression, Handle, ImageQuery, Module, SampleLevel, Statement,
};

use crate::depth::{Counted, spawned};
use crate::validation::checked_spawned;
use crate::{Breadth, Depth, Invalid};

/// How tall naga's tree of a shader is ([`naga_height`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NagaHeight {
    /// The height of the tallest expression of its functions.
    expressions: u32,
    /// The height of the tallest expression of the module's own arena outside its constants.
    globals: u32,
    /// The height of its tallest value tree, of a constant or copied into a function.
    values: u32,
    /// The longest chain of `if` nested along `else` branches.
    if_chain: u32,
}

impl NagaHeight {
    /// The height of the tallest expression of any of its functions and entry points, as naga
    /// lowers it and its writers recurse over it: a literal, a variable or an argument is 1,
    /// and every other expression one more than its tallest operand (`o[i]` on a storage array
    /// is a load of an access, so 3 for a literal index), an operand a `let` names counting 1,
    /// since naga's writers print its name where it is read; the expression the `let` names
    /// keeps its own height. A constant read in a function is a copy of its value's tree.
    #[must_use]
    pub const fn expressions(self) -> u32 {
        self.expressions
    }

    /// The height of the tallest expression of the module's own arena outside the values of its
    /// constants: an override's initializer, a variable's, a size.
    #[must_use]
    pub const fn globals(self) -> u32 {
        self.globals
    }

    /// The height of its tallest value tree, in any arena: an expression of the five kinds naga's
    /// constant evaluator copies (`Literal`, `Constant`, `ZeroValue`, `Compose`, `Splat`) over
    /// operands of those kinds. It holds a constant's value in the module's own arena, and the
    /// copy naga makes of it in a function where it is read in a constant expression or is
    /// abstract (naga keeps no abstract constant in the module), as tall as the original.
    #[must_use]
    pub const fn values(self) -> u32 {
        self.values
    }

    /// The longest chain of `if` statements each in the `else` branch of the one before:
    /// a chain of `else if`, or of `else { if … }`, which naga's tree does not tell apart.
    /// An `if` alone is 1; 0 when there is none.
    #[must_use]
    pub const fn if_chain(self) -> u32 {
        self.if_chain
    }
}

/// The levels of a constant's value no declaration of the source pays for, the scan counting
/// a `const`, a `struct` and an `array` each one: a vector of a vector of a vector of a scalar
/// in a matrix's column (`mat4x4(vec4(vec3(vec2(1.0, 2.0), 3.0), 4.0), …)`), four levels of
/// composition and the scalar's own, the deepest naga 30.0.2's copy of a value builds of the
/// five expressions it copies (`Literal`, `Constant`, `ZeroValue`, `Compose`, `Splat`) without
/// a type the source declares. A reading of naga's source, held by
/// `holds_the_deepest_value_no_declaration_pays_for`.
pub(crate) const UNPAID: u32 = 5;

/// Where naga's tree of a source passed the bound the scan's counts of it give.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Past {
    /// The tallest value tree, past the declarations and the five levels no declaration pays
    /// for.
    Values {
        /// Its height.
        height: u32,
        /// The bound.
        bound: u32,
    },
    /// The tallest expression of the module's own arena, past the deepest expression and one.
    Globals {
        /// Its height.
        height: u32,
        /// The bound.
        bound: u32,
    },
    /// The tallest expression of a function, past the deepest expression and the larger of 2,
    /// a load of a variable, and the values' height, a constant's value copied.
    Functions {
        /// Its height.
        height: u32,
        /// The bound.
        bound: u32,
    },
}

impl fmt::Display for Past {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (what, height, bound) = match *self {
            Self::Values { height, bound } => ("a value", height, bound),
            Self::Globals { height, bound } => ("the module's own expressions", height, bound),
            Self::Functions { height, bound } => ("a function's expressions", height, bound),
        };
        write!(
            formatter,
            "naga's tree of {what}, {height} tall, past the {bound} the source's counts allow"
        )
    }
}

/// Whether naga's tree `height` of a source is within the bound the scan's `counted` of it
/// give: its value trees at most its declarations and [`UNPAID`] (a value's tree follows its
/// type's nesting, each level of which a declaration or an `array` pays for, but a matrix of
/// vectors composed of vectors), the module's own
/// expressions at most its deepest expression and one (an override read is a leaf), and its
/// functions' expressions at most its deepest expression and the larger of 2 and its
/// values' height. Every level naga builds above a leaf is a level the scan counts (an
/// operator, `+ - / %` and an assignment by an operator two, an index two, a bracket); the
/// leaves the scan counts none of are a variable's load (2: a load of the variable) and a
/// constant's value, copied whole into the function that reads it.
///
/// # Errors
///
/// Returns the first part past its bound ([`Past`]).
pub(crate) fn held(height: NagaHeight, counted: Counted) -> Result<(), Past> {
    let values = counted.declared.saturating_add(UNPAID);
    if height.values > values {
        return Err(Past::Values {
            height: height.values,
            bound: values,
        });
    }
    let globals = counted.expression.saturating_add(1);
    if height.globals > globals {
        return Err(Past::Globals {
            height: height.globals,
            bound: globals,
        });
    }
    let functions = counted.expression.saturating_add(height.values.max(2));
    if height.expressions > functions {
        return Err(Past::Functions {
            height: height.expressions,
            bound: functions,
        });
    }
    Ok(())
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
    checked_spawned(source, depth, breadth, spawned, |module, _| of(module))
}

/// [`naga_height_within`], and whether the height is [`held`] to the scan's counts of
/// `source`, on naga's thread.
///
/// # Errors
///
/// Returns what [`validate_within`](crate::validate_within) returns for a source it refuses.
pub(crate) fn naga_held_within(
    source: &str,
    depth: Depth,
    breadth: Breadth,
) -> Result<(NagaHeight, Result<(), Past>), Invalid> {
    checked_spawned(source, depth, breadth, spawned, |module, counted| {
        let height = of(module);
        (height, held(height, counted))
    })
}

/// How tall naga's tree `module` is.
pub(crate) fn of(module: &Module) -> NagaHeight {
    let global = arena_heights(&module.global_expressions, |_| false);
    // The values of the constants, and every expression inside one, apart from the rest of
    // the module's own arena: marked from each value down to its operands, in the arena's
    // reverse order, where an operand comes after what reads it.
    let mut inside: BTreeSet<usize> = module
        .constants
        .iter()
        .map(|(_, constant)| constant.init.index())
        .collect();
    for (handle, expression) in module.global_expressions.iter().rev() {
        if inside.contains(&handle.index()) {
            inside.extend(operands(expression).iter().map(|operand| operand.index()));
        }
    }
    let mut values = value_height(&module.global_expressions);
    let globals = global
        .iter()
        .enumerate()
        .filter(|(index, _)| !inside.contains(index))
        .map(|(_, &height)| height)
        .max()
        .unwrap_or(0);
    let functions = module
        .functions
        .iter()
        .map(|(_, function)| function)
        .chain(module.entry_points.iter().map(|entry| &entry.function));
    let (mut expressions, mut if_chain) = (0_u32, 0_u32);
    for function in functions {
        let named = &function.named_expressions;
        expressions = expressions.max(arena_height(&function.expressions, |operand| {
            named.contains_key(&operand)
        }));
        if_chain = if_chain.max(longest_chain(&function.body));
        values = values.max(value_height(&function.expressions));
    }
    NagaHeight {
        expressions,
        globals,
        values,
        if_chain,
    }
}

/// The height of naga's tree of the expressions of `arena`: each one more than its tallest
/// operand, an operand `named` (one a function's `let` statements name) a leaf of 1, as
/// naga's writers read its name, computed in the arena's order, where every operand comes
/// before what reads it, so with no recursion.
fn arena_height(arena: &Arena<Expression>, named: impl Fn(Handle<Expression>) -> bool) -> u32 {
    arena_heights(arena, named).into_iter().max().unwrap_or(0)
}

/// The height of the tallest value tree of `arena` ([`NagaHeight::values`]): each expression
/// of a value's kind one more than its tallest operand of such a kind, any other 0; in the
/// arena's order, so with no recursion.
fn value_height(arena: &Arena<Expression>) -> u32 {
    let mut heights: Vec<u32> = Vec::with_capacity(arena.len());
    for (_, expression) in arena.iter() {
        let height = if matches!(
            *expression,
            Expression::Literal(_) | Expression::Constant(_) | Expression::ZeroValue(_)
        ) {
            1
        } else if matches!(
            *expression,
            Expression::Compose { .. } | Expression::Splat { .. }
        ) {
            operands(expression)
                .into_iter()
                .map(|operand| heights.get(operand.index()).copied().unwrap_or(0))
                .max()
                .unwrap_or(0)
                .saturating_add(1)
        } else {
            0
        };
        heights.push(height);
    }
    heights.into_iter().max().unwrap_or(0)
}

/// The height of each expression of `arena`, in its order, as [`arena_height`] counts it.
fn arena_heights(
    arena: &Arena<Expression>,
    named: impl Fn(Handle<Expression>) -> bool,
) -> Vec<u32> {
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
    heights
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
