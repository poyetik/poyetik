//! The oracles of the fuzz targets (`tooling/wgsl/fuzz/`), here so that this crate's coverage
//! and mutation testing measure them: each target decodes its input and makes one call. Not an
//! interface for any other caller, which is why it is hidden from the documentation.

use core::fmt;

use crate::{Breadth, Depth, Invalid};

#[cfg(test)]
#[path = "fuzzing_tests.rs"]
mod tests;

/// The largest depth tried: small, so that the limits refuse many inputs and the scan that
/// enforces them is fuzzed as much as naga.
const DEPTHS: u32 = 64;

/// The largest breadth tried, as small for the same reason.
const BREADTHS: u32 = 4_096;

/// What a source broke of what the `validate` target holds.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Broken {
    /// Accepted within limits smaller than the defaults, refused at the defaults, as given.
    RefusedAtDefaults(Invalid),
    /// naga's tallest expression of a source accepted within a depth, past the depth and one.
    Taller {
        /// naga's tallest expression.
        expressions: u32,
        /// The levels of the depth.
        levels: u32,
    },
    /// naga's longest chain of `if` of a source accepted within a depth, past
    /// [`Depth::branches`].
    Longer {
        /// naga's longest chain.
        branches: u32,
        /// The depth's bound.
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
            Self::Taller {
                expressions,
                levels,
            } => write!(
                formatter,
                "naga's tallest expression, {expressions}, past a depth of {levels} and one"
            ),
            Self::Longer { branches, bound } => write!(
                formatter,
                "a chain of {branches} if past the {bound} its depth allows"
            ),
        }
    }
}

/// What the `validate` target holds of `data`, read as a source.
///
/// `validate` over it never panics or aborts; within limits at most the defaults, derived from its
/// length and its bytes so that every input is also tried within smaller ones, a source accepted is
/// accepted at the defaults, and naga's own tree of it is no taller than the depth promises
/// (findings M05 and D16-n4 of the fourth deep review of the WGSL trains' catch-up): its tallest
/// expression at most the depth and one, a name a `let` gives read as a leaf, as naga's writers
/// read it, its chains of `if` along their `else` branches at most [`Depth::branches`]. One run of
/// naga within the limits, the one that measures, so that a source is read twice in all.
///
/// # Errors
///
/// Returns what the source broke ([`Broken`]); an input that is not UTF-8, or a source refused
/// within the limits, holds.
pub fn validate_holds(data: &[u8]) -> Result<(), Broken> {
    holds_with(
        data,
        (DEPTHS, BREADTHS),
        crate::validate,
        |source, depth, breadth| {
            crate::naga_height_within(source, depth, breadth)
                .map(|height| (height.expressions(), height.branches()))
        },
    )
}

/// [`validate_holds`] with the largest depth and breadth tried, `largest`, `validate` at the
/// defaults and naga's measure within limits (its tallest expression and longest chain) given,
/// so that a test reaches each verdict: no limit is derived where a largest is 0 or the value
/// derived is not one.
pub(crate) fn holds_with(
    data: &[u8],
    largest: (u32, u32),
    validate: impl Fn(&str) -> Result<(), Invalid>,
    measure: impl Fn(&str, Depth, Breadth) -> Result<(u32, u32), Invalid>,
) -> Result<(), Broken> {
    let Ok(source) = core::str::from_utf8(data) else {
        return Ok(());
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
        return Ok(());
    };
    let Ok((expressions, branches)) = measure(source, depth, breadth) else {
        return Ok(());
    };
    if let Err(invalid) = at_defaults {
        return Err(Broken::RefusedAtDefaults(invalid));
    }
    let levels = depth.levels();
    if expressions > levels.saturating_add(1) {
        return Err(Broken::Taller {
            expressions,
            levels,
        });
    }
    let bound = depth.branches();
    if branches > bound {
        return Err(Broken::Longer { branches, bound });
    }
    Ok(())
}

/// A limit from 1 to `largest` derived from `value`; none where `largest` is 0.
const fn limit(value: u32, largest: u32) -> Option<u32> {
    match value.checked_rem(largest) {
        Some(rest) => rest.checked_add(1),
        None => None,
    }
}
