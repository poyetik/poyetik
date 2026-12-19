//! The oracles of the fuzz targets (`tooling/wgsl/fuzz/`), here so that this crate's coverage
//! and mutation testing measure them: each target decodes its input and makes one call. Not an
//! interface for any other caller, which is why it is hidden from the documentation.

use core::fmt;

use crate::depth::{UNLINKED_IFS, links_within};
pub use crate::height::Past;
use crate::{Breadth, Depth, Invalid};

#[cfg(test)]
#[path = "fuzzing_tests.rs"]
mod tests;

/// The largest depth tried: small, so that the limits refuse many inputs and the scan that
/// enforces them is fuzzed as much as naga.
const DEPTHS: u32 = 64;

/// The largest breadth tried, as small for the same reason.
const BREADTHS: u32 = 4_096;

/// What the `validate` target held of an input: what it could check of it.
///
/// The crate's tests tell an input that checked nothing from one that held all, the seeds
/// written for the target and `valid.wgsl` held to [`Held::Measured`] (every other tracked
/// shader is a seed too, the renderer's refused within the small limits derived from their
/// bytes); a fuzz run reads only whether an input broke the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Held {
    /// Not UTF-8: no source to read.
    NotText,
    /// No limit derived from it (a largest of 0, or a value no limit takes): reached only
    /// through the tests of the oracle's core, since [`validate_holds`] tries fixed, nonzero
    /// largest limits.
    Unlimited,
    /// A source naga's measure refused within the limits derived from it.
    Refused,
    /// A source accepted within those limits, then at the defaults, and its tree held to the
    /// scan's counts of it.
    Measured,
}

/// What a source broke of what the `validate` target holds.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Broken {
    /// Accepted within limits smaller than the defaults, refused at the defaults, as given.
    RefusedAtDefaults(Invalid),
    /// naga's tree of a source accepted within a depth, past the bound the scan's counts of
    /// the source give it.
    Taller(Past),
    /// naga's longest chain of `if` of a source accepted within a depth, past the bound its
    /// `else` blocks give within that depth (`chain_bound`).
    Longer {
        /// naga's longest chain.
        if_chain: u32,
        /// The source's bound within the depth.
        bound: u32,
    },
}

impl fmt::Display for Broken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RefusedAtDefaults(invalid) => write!(
                formatter,
                "accepted within smaller limits, refused at the defaults: {invalid}"
            ),
            Self::Taller(past) => write!(formatter, "{past}"),
            Self::Longer { if_chain, bound } => write!(
                formatter,
                "a chain of {if_chain} if past the {bound} its depth allows"
            ),
        }
    }
}

/// What the `validate` target holds of `data`, read as a source.
///
/// `validate` over it never panics or aborts; within limits at most the defaults, derived from its
/// length and its bytes so that every input is also tried within smaller ones, a source accepted is
/// accepted at the defaults, and naga's own tree of it is held to the scan's counts of it (the
/// decided contract of the fourth deep review of the WGSL proof suite): each of its arenas within
/// the bound those counts give, a name a `let` gives read as a leaf, as naga's writers read it, its
/// chains of `if` along their `else` branches within the bound its `else` blocks give
/// (`chain_bound`). One run of naga within the limits, the one that measures, so that a source is
/// read twice in all.
///
/// # Errors
///
/// Returns what the source broke ([`Broken`]); an input that is not UTF-8, or a source refused
/// within the limits, holds, and says so ([`Held`]).
pub fn validate_holds(data: &[u8]) -> Result<Held, Broken> {
    holds_with(
        data,
        (DEPTHS, BREADTHS),
        crate::validate,
        |source, depth, breadth| {
            crate::height::naga_held_within(source, depth, breadth)
                .map(|(height, held)| (held, height.if_chain()))
        },
    )
}

/// [`validate_holds`] with the largest depth and breadth tried, `largest`, `validate` at the
/// defaults and naga's measure within limits (whether its tree is held to the scan's counts, and
/// its longest chain of `if`) given,
/// so that a test reaches each verdict: no limit is derived where a largest is 0 or the value
/// derived is not one.
pub(crate) fn holds_with(
    data: &[u8],
    largest: (u32, u32),
    validate: impl Fn(&str) -> Result<(), Invalid>,
    measure: impl Fn(&str, Depth, Breadth) -> Result<(Result<(), Past>, u32), Invalid>,
) -> Result<Held, Broken> {
    let Ok(source) = core::str::from_utf8(data) else {
        return Ok(Held::NotText);
    };
    let at_defaults = validate(source);
    let length = u32::try_from(data.len()).unwrap_or(u32::MAX);
    let sum = data
        .iter()
        .fold(0_u32, |sum, &byte| sum.wrapping_add(u32::from(byte)));
    let (Some(depth), Some(breadth)) = (
        limit(length, largest.0).and_then(Depth::at_most),
        limit(sum, largest.1).and_then(Breadth::at_most),
    ) else {
        return Ok(Held::Unlimited);
    };
    let Ok((held, if_chain)) = measure(source, depth, breadth) else {
        return Ok(Held::Refused);
    };
    if let Err(invalid) = at_defaults {
        return Err(Broken::RefusedAtDefaults(invalid));
    }
    held.map_err(Broken::Taller)?;
    let bound = chain_bound(source, depth);
    if if_chain > bound {
        return Err(Broken::Longer { if_chain, bound });
    }
    Ok(Held::Measured)
}

/// A limit from 1 to `largest` derived from `value`; none where `largest` is 0.
const fn limit(value: u32, largest: u32) -> Option<u32> {
    match value.checked_rem(largest) {
        Some(rest) => rest.checked_add(1),
        None => None,
    }
}

/// The longest chain of `if` along `else` branches naga's tree of `source` may hold within `depth`:
/// the depth's links of `else if`, the first `if`, and one `if` in each `else` block the source may
/// open ([`else_blocks`]), at most one for each brace naga nests but the body's, so never past the
/// depth's links and [`UNLINKED_IFS`] (finding C4b-07 of the fourth deep review of the WGSL proof
/// suite: the depth's bound alone has a slack the oracle cannot fail on at the depths it tries).
pub(crate) fn chain_bound(source: &str, depth: Depth) -> u32 {
    let blocks = else_blocks(source).min(UNLINKED_IFS.saturating_sub(1));
    links_within(depth.levels())
        .saturating_add(1)
        .saturating_add(blocks)
}

/// The `else` blocks `source` may open: every `else` not followed, past ASCII blanks, by the
/// word `if`, which opens a link instead. Read from the text alone, apart from the scan, so
/// that it only ever counts more than naga reads (an `else` in a comment or inside a word, one
/// before `if` past a comment or a blank that is not ASCII), which only loosens the bound.
pub(crate) fn else_blocks(source: &str) -> u32 {
    let mut blocks = 0_u32;
    for (at, _) in source.match_indices("else") {
        let after = source.get(at.saturating_add(4)..).unwrap_or_default();
        let next = after.trim_start_matches(|character: char| character.is_ascii_whitespace());
        let link = next.strip_prefix("if").is_some_and(|rest| {
            !rest
                .chars()
                .next()
                .is_some_and(|character| character.is_alphanumeric() || character == '_')
        });
        if !link {
            blocks = blocks.saturating_add(1);
        }
    }
    blocks
}
