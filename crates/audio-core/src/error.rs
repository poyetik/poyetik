//! Errors raised while validating a sample rate or a patch, building a plan, or
//! rendering offline.

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::math::Shown;
use crate::{Connection, NodeId, Patch, PortKind, SampleRate};

/// Why a sample rate, a patch, a plan or an output stage was rejected.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum CoreError {
    /// The sample rate is outside the supported range.
    InvalidSampleRate(u32),
    /// Two boxes share the same id.
    DuplicateNode(NodeId),
    /// The same cable is listed twice.
    DuplicateConnection(Connection),
    /// A patch has more boxes than [`Patch::MAX_NODES`].
    TooManyNodes(usize),
    /// A patch has more cables than [`Patch::MAX_CONNECTIONS`].
    TooManyConnections(usize),
    /// An offline render asks for more samples than memory can hold: the frames it asks
    /// for, as asked, on every target.
    RenderTooLong(u64),
    /// A delivery sets a frame's capacity past [`crate::MAX_FIXED_CAPACITY`]: the capacity
    /// set.
    CapacityPastLimit(u32),
    /// A delivery sets an automatic capacity's ceiling past [`crate::MAX_CEILING_BYTES`],
    /// whose capacity would be past [`crate::MAX_FIXED_CAPACITY`]: the ceiling set, in bytes.
    CeilingPastLimit(u32),
    /// A delivery defers events longer than [`crate::MAX_DEFERRAL_MICROSECONDS`]: the
    /// deferral set, in microseconds.
    DeferralPastLimit(u32),
    /// The target refused the memory of a plan's delivery of events, its real limit: its
    /// allocator refused one of the delivery's buffers, or a buffer is past what the target
    /// addresses. The bytes the whole delivery reserves, counted at the largest size each
    /// item takes on any target; a host's budget never refuses ([`crate::EventBudget`]).
    EventMemoryRefused(u64),
    /// A box uses a box type that is not in the registry.
    UnknownObject {
        /// The box.
        node: NodeId,
        /// The unknown box type.
        kind: String,
    },
    /// A cable of events ends on a parameter whose number, after every inlet of its box
    /// (decided 2026-12-13), is past the last a `u16` holds: numbered so, it would collide with
    /// another. A cable from a signal outlet to a parameter is refused before, as joining two
    /// kinds ([`CoreError::KindMismatch`]).
    InletPastLimit {
        /// The cable, ending on the parameter.
        connection: Connection,
    },
    /// A box sets a parameter its box type does not have.
    UnknownParam {
        /// The box.
        node: NodeId,
        /// The unknown parameter.
        name: String,
    },
    /// A cable joins a signal to events: an outlet of one kind to an inlet of the other, a
    /// parameter being an event inlet (decided 2026-12-13).
    KindMismatch {
        /// The cable.
        connection: Connection,
        /// What its outlet carries.
        outlet: PortKind,
        /// What its inlet takes.
        inlet: PortKind,
    },
    /// A parameter value its range does not hold once flushed, or not a number.
    ParamOutOfRange {
        /// The box.
        node: NodeId,
        /// The parameter.
        name: String,
        /// The bits of the rejected value, in binary64.
        value: u64,
        /// The bits of the parameter's lowest accepted value.
        minimum: u64,
        /// The bits of the parameter's highest accepted value.
        maximum: u64,
    },
    /// A connection refers to a box that does not exist.
    UnknownNode(NodeId),
    /// A connection starts from an outlet the box does not have, or numbered past what a `u16`
    /// holds, the patch format's range.
    InvalidOutlet {
        /// The box.
        node: NodeId,
        /// The outlet index.
        outlet: usize,
    },
    /// A connection ends on an inlet the box does not have.
    InvalidInlet {
        /// The box.
        node: NodeId,
        /// The inlet index.
        inlet: usize,
    },
    /// The patch contains a cycle without delay; these boxes are part of it or depend on it.
    Cycle(Vec<NodeId>),
    /// More channels one way than any engine applies ([`crate::MAX_CHANNELS`]).
    TooManyChannels {
        /// Which way.
        direction: crate::Direction,
        /// The channels asked.
        count: u16,
    },
    /// A box of an offline-only box type in a live plan (decision 20).
    OfflineOnly {
        /// The box.
        node: NodeId,
        /// Its box type.
        kind: String,
    },
    /// A box whose box type the plan's instance type cannot create in its engine block in
    /// this build: a box type through its virtual table, in a build naming another engine
    /// block (`crate::NAMED_ENGINE_BLOCK`).
    Unbuilt {
        /// The box.
        node: NodeId,
        /// Its box type.
        kind: String,
        /// The engine block, in frames.
        frames: usize,
    },
    /// An output stage of another channel count than the plan's: each stage keeps the
    /// count it was built for, its limiter's when it has one (decision 12).
    StageChannels {
        /// The plan's output channels.
        plan: usize,
        /// The stage's channels.
        stage: usize,
    },
    /// An output stage that applied a block already, given to a new render: its frames and
    /// its limiter's state belong to another stream.
    UsedStage,
    /// A render past the length its renderer was built for (`crate::Renderer::lasting`):
    /// what it would deliver past it would go unreported.
    PastTheEnd {
        /// The length of the render, in frames.
        length: u64,
    },
}

/// A delivery setting with a range: its name, its unit and the most it may be.
type Range = (&'static str, &'static str, u32);

/// A frame's capacity, in box events, at most [`crate::MAX_FIXED_CAPACITY`].
const CAPACITY_RANGE: Range = (
    "a frame's capacity",
    "box events",
    crate::MAX_FIXED_CAPACITY,
);

/// An automatic capacity's ceiling, in bytes, at most [`crate::MAX_CEILING_BYTES`].
const CEILING_RANGE: Range = (
    "an automatic capacity's ceiling",
    "bytes",
    crate::MAX_CEILING_BYTES,
);

/// The longest deferral, in microseconds, at most [`crate::MAX_DEFERRAL_MICROSECONDS`].
const DEFERRAL_RANGE: Range = (
    "a deferral",
    "microseconds",
    crate::MAX_DEFERRAL_MICROSECONDS,
);

/// Writes that the allocator refused the `bytes` of a plan's delivery of events.
fn refused_memory(formatter: &mut fmt::Formatter<'_>, bytes: u64) -> fmt::Result {
    write!(
        formatter,
        "the memory refused the {bytes} bytes of the delivery of events"
    )
}

/// Writes that the delivery setting of `range` is set to `value`, past it.
fn past(formatter: &mut fmt::Formatter<'_>, (what, unit, most): Range, value: u32) -> fmt::Result {
    write!(
        formatter,
        "{what} of {value} {unit} is past its range, at most {most}"
    )
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSampleRate(hz) => write!(
                f,
                "invalid sample rate: {hz} Hz (supported: {} to {} Hz)",
                SampleRate::MIN,
                SampleRate::MAX
            ),
            Self::DuplicateNode(node) => write!(f, "{node} is declared twice"),
            Self::DuplicateConnection(connection) => {
                write!(f, "the cable from {connection} is listed twice")
            }
            Self::TooManyNodes(count) => {
                write!(f, "too many boxes: {count} (at most {})", Patch::MAX_NODES)
            }
            Self::TooManyConnections(count) => write!(
                f,
                "too many cables: {count} (at most {})",
                Patch::MAX_CONNECTIONS
            ),
            Self::RenderTooLong(frames) => {
                write!(f, "cannot render {frames} frames: too long for memory")
            }
            Self::CapacityPastLimit(capacity) => past(f, CAPACITY_RANGE, *capacity),
            Self::CeilingPastLimit(ceiling) => past(f, CEILING_RANGE, *ceiling),
            Self::DeferralPastLimit(deferral) => past(f, DEFERRAL_RANGE, *deferral),
            Self::EventMemoryRefused(bytes) => refused_memory(f, *bytes),
            Self::UnknownObject { node, kind } => write!(f, "{node}: unknown box type \"{kind}\""),
            Self::InletPastLimit { connection } => write!(
                f,
                "the cable from {connection} ends on a number past {}, the last of an event inlet",
                u16::MAX
            ),
            Self::UnknownParam { node, name } => write!(f, "{node}: unknown parameter \"{name}\""),
            Self::KindMismatch {
                connection,
                outlet,
                inlet,
            } => write!(
                f,
                "the cable from {connection} joins an outlet of kind {outlet} to an inlet of kind {inlet}"
            ),
            Self::ParamOutOfRange {
                node,
                name,
                value,
                minimum,
                maximum,
            } => write!(
                f,
                "{node}: parameter \"{name}\": {} is not within [{}, {}]",
                Shown(*value),
                Shown(*minimum),
                Shown(*maximum)
            ),
            Self::UnknownNode(node) => {
                write!(f, "a cable refers to {node}, which does not exist")
            }
            Self::InvalidOutlet { node, outlet } => write!(f, "{node}: no outlet {outlet}"),
            Self::InvalidInlet { node, inlet } => write!(f, "{node}: no inlet {inlet}"),
            Self::TooManyChannels { direction, count } => write!(
                f,
                "too many {direction} channels: {count} (at most {})",
                crate::MAX_CHANNELS
            ),
            Self::OfflineOnly { node, kind } => write!(
                f,
                "{node}: \"{kind}\" runs offline only, not in a live plan"
            ),
            Self::Unbuilt { node, kind, frames } => write!(
                f,
                "{node}: \"{kind}\" is not built for engine blocks of {frames} frame(s)"
            ),
            Self::StageChannels { plan, stage } => write!(
                f,
                "the output stage has {stage} channels, the plan has {plan}"
            ),
            Self::PastTheEnd { length } => write!(
                f,
                "cannot render past the end of a render of {length} frames"
            ),
            Self::UsedStage => write!(
                f,
                "the output stage applied a block already: a render starts with a new one"
            ),
            Self::Cycle(nodes) => {
                write!(f, "cycle without delay: boxes in it or after it: ")?;
                for (index, node) in nodes.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{node}")?;
                }
                Ok(())
            }
        }
    }
}

impl core::error::Error for CoreError {}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;
