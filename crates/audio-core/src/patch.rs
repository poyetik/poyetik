//! A patch: boxes and the cables between them, as data.

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::{CoreError, EventQuantum};

/// Stable identifier of a box in a patch. Also breaks ties when ordering execution.
///
/// Shown as "box N": messages use the project's word for what users place in a patch
/// (`GLOSSARY.md`), whatever the code calls it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[expect(
    clippy::exhaustive_structs,
    reason = "a box id is one number of the patch format, which a new field would change"
)]
pub struct NodeId(pub u32);

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "box {}", self.0)
    }
}

/// A box placed in a patch.
#[derive(Debug, Clone)]
#[expect(
    clippy::exhaustive_structs,
    reason = "a box of the patch format: a new field is a new format version, which every reader must revisit"
)]
pub struct Node {
    /// Stable identifier.
    pub id: NodeId,
    /// Box type, as named in the registry (for example `osc~`).
    pub kind: String,
    /// Parameter values set by the patch, in binary64; unset parameters use their default.
    /// Patch format version 1 reads binary32 values, which a binary64 holds exactly
    /// (`spec/patch-format.md`).
    pub params: BTreeMap<String, f64>,
}

/// Two boxes are equal only when every field is, a float by its bits, so that two equal boxes
/// render the same bits (a zero's sign included, which a product carries to the samples); a
/// NaN equals itself, and two NaNs of different payloads do not. It compares its floats by
/// their bits (`float_equality_gate` of xtask).
impl PartialEq for Node {
    fn eq(&self, other: &Self) -> bool {
        /// A parameter's name, and its value's bits.
        const fn bits<'a>((name, value): (&'a String, &f64)) -> (&'a str, u64) {
            (name.as_str(), value.to_bits())
        }
        self.id == other.id
            && self.kind == other.kind
            && self
                .params
                .iter()
                .map(bits)
                .eq(other.params.iter().map(bits))
    }
}

/// Where a cable ends: an inlet of its box by its index, or a parameter by its name.
///
/// A parameter is addressed by its name (decided 2026-12-13): a name stays the same parameter
/// across the versions of a box type that keep it, and no typo reads as another inlet.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "an end of a cable of the patch format: a new one is a new format version, which every reader must revisit"
)]
pub enum Inlet {
    /// An inlet, by its index.
    Port(u16),
    /// A parameter, by its name.
    Param(Box<str>),
}

impl fmt::Display for Inlet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Port(index) => write!(f, "inlet {index}"),
            Self::Param(name) => write!(f, "parameter \"{name}\""),
        }
    }
}

/// A cable from an outlet to an inlet or a parameter.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[expect(
    clippy::exhaustive_structs,
    reason = "a cable of the patch format: a new field is a new format version, which every reader must revisit"
)]
pub struct Connection {
    /// Source box.
    pub from: NodeId,
    /// Source outlet index.
    pub outlet: usize,
    /// Destination box.
    pub to: NodeId,
    /// Where it ends on the destination box.
    pub inlet: Inlet,
}

impl fmt::Display for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} outlet {} to {} {}",
            self.from, self.outlet, self.to, self.inlet
        )
    }
}

/// A patch, as data: boxes with unique ids and cables without duplicates, within the
/// size limits. Built only by [`Patch::new`], so these hold for every `Patch`.
///
/// Box types, parameters, ports and cycles are validated against a registry when a
/// [`crate::Plan`] is built from it.
///
/// Two patches are equal only when their boxes and cables are, a box's parameters by their
/// bits ([`Node`]'s equality): two equal patches render the same bits, and two whose values
/// differ only by a zero's sign are unequal.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Patch {
    /// Boxes, by id.
    nodes: BTreeMap<NodeId, Node>,
    /// Cables, in their canonical order (source, outlet, destination, inlet): the order
    /// in which the cables into an inlet are summed.
    connections: BTreeSet<Connection>,
    /// The grid the host's changes and events act on, one frame unless given
    /// ([`Patch::quantized`]).
    quantum: EventQuantum,
}

impl Patch {
    /// Largest number of boxes a patch may have.
    pub const MAX_NODES: usize = 65_536;

    /// Largest number of cables a patch may have.
    pub const MAX_CONNECTIONS: usize = 262_144;

    /// Builds a patch from boxes and cables given in any order.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::TooManyNodes`] or [`CoreError::TooManyConnections`] beyond
    /// the limits, [`CoreError::DuplicateNode`] when two boxes share an id, and
    /// [`CoreError::DuplicateConnection`] when a cable is listed twice.
    pub fn new(nodes: Vec<Node>, connections: Vec<Connection>) -> Result<Self, CoreError> {
        Self::checked(nodes, connections)
    }

    /// [`Patch::new`]'s body, a function of its own so that mutation testing reaches it:
    /// cargo-mutants never mutates a function named `new`.
    ///
    /// # Errors
    ///
    /// As [`Patch::new`].
    fn checked(nodes: Vec<Node>, connections: Vec<Connection>) -> Result<Self, CoreError> {
        if nodes.len() > Self::MAX_NODES {
            return Err(CoreError::TooManyNodes(nodes.len()));
        }
        if connections.len() > Self::MAX_CONNECTIONS {
            return Err(CoreError::TooManyConnections(connections.len()));
        }
        let mut by_id = BTreeMap::new();
        for node in nodes {
            let id = node.id;
            if by_id.insert(id, node).is_some() {
                return Err(CoreError::DuplicateNode(id));
            }
        }
        let mut cables = BTreeSet::new();
        for connection in connections {
            if let Some(listed) = cables.replace(connection) {
                return Err(CoreError::DuplicateConnection(listed));
            }
        }
        Ok(Self {
            nodes: by_id,
            connections: cables,
            quantum: EventQuantum::FRAME,
        })
    }

    /// This patch with the host's changes and events acting on the grid of `quantum` (decision 4 of
    /// `spec/engine-design.md`, "Event quantum"), which a plan built from it applies
    /// ([`crate::Plan::process_changes`], [`crate::Plan::process_with`]); its place in the patch
    /// format is #3 step 8.
    #[must_use]
    pub fn quantized(self, quantum: EventQuantum) -> Self {
        Self { quantum, ..self }
    }

    /// The grid the host's changes and events act on: [`EventQuantum::FRAME`] unless given
    /// ([`Patch::quantized`]).
    #[must_use]
    pub const fn quantum(&self) -> EventQuantum {
        self.quantum
    }

    /// The boxes, by increasing id.
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.nodes.values()
    }

    /// The cables, in their canonical order.
    pub fn connections(&self) -> impl Iterator<Item = &Connection> {
        self.connections.iter()
    }
}
