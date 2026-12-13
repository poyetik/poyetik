//! A reference for the order of messages (`spec/engine-design.md`, decision 4).
//!
//! A graph of test boxes run one frame at a time, each message delivered by immediate
//! depth-first recursion, the order decision 4 states. The engine, which processes a block box by box,
//! cannot deliver that way (a receiver has not yet computed the frames before a message); the
//! order-equivalence law (#12 step 15) holds its render and each box's messages to this one.
//!
//! A test box keeps the sum of the values it received, which is its sample at each frame once
//! the messages of that frame have reached it. On each message it relays `sends` messages,
//! the `s`-th (from 0) of value `10 · value + 1 + s`, each down its cables in their order;
//! with `emits_every` of `k`, it also sends its sum down its cables at each frame that is a
//! multiple of `k`, once it has computed its sample there. Its values tell which path a
//! message took, so that an order shows in what a box received.

use alloc::vec::Vec;
use core::num::NonZeroU32;

/// A cable from a test box's one outlet to a later box's inlet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cable {
    /// The box it reaches, by its place in the graph, after the box it leaves.
    pub to: usize,
    /// The inlet it reaches.
    pub inlet: u8,
}

/// A test box of the reference: what it relays and emits, and its outlet's cables in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestBox {
    /// How many messages it sends for each one it receives.
    pub sends: u8,
    /// Every how many frames it sends its sum, if it does.
    pub emits_every: Option<NonZeroU32>,
    /// Its outlet's cables, in the order it delivers them.
    pub cables: Vec<Cable>,
}

/// An event the host gives a box, at a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Event {
    /// The frame it acts at.
    pub frame: u64,
    /// The box it reaches, by its place in the graph.
    pub to: usize,
    /// The inlet it reaches.
    pub inlet: u8,
    /// Its value.
    pub value: f64,
}

/// A message a box received.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Received {
    /// The frame it acted at.
    pub frame: u64,
    /// The inlet it reached.
    pub inlet: u8,
    /// Its value.
    pub value: f64,
}

/// What the reference rendered: the messages each box received, in order, and its samples.
#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    /// For each box, the messages it received, in the order it received them.
    pub received: Vec<Vec<Received>>,
    /// For each box, its sample at each frame.
    pub samples: Vec<Vec<f64>>,
}

/// Why the reference refuses a graph or its events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CascadeError {
    /// A cable a message took reaches its own box or an earlier one: a message flows forward
    /// only (decision 4).
    Backward {
        /// The box the cable leaves.
        from: usize,
        /// The box it reaches.
        to: usize,
    },
    /// A cable a message took, or an event, reaches a box the graph lacks.
    NoBox {
        /// The box it names.
        to: usize,
    },
    /// An event acts at or past the frame the render ends at: it would never act.
    PastTheEnd {
        /// The event, by its place in the list.
        index: usize,
    },
}

/// The render of `boxes` over `frames` frames, given `events` (in the host's order within a
/// frame, in any order across frames), each message delivered depth first.
///
/// # Errors
///
/// [`CascadeError::PastTheEnd`] for an event at or past `frames`, checked first; then, as
/// delivery reaches it, [`CascadeError::NoBox`] for a cable or an event to a missing box and
/// [`CascadeError::Backward`] for a cable to its own box or an earlier one.
pub fn reference(boxes: &[TestBox], events: &[Event], frames: u64) -> Result<Trace, CascadeError> {
    if let Some(index) = events.iter().position(|event| event.frame >= frames) {
        return Err(CascadeError::PastTheEnd { index });
    }
    let mut nodes: Vec<Node<'_>> = boxes
        .iter()
        .map(|spec| Node {
            spec,
            sum: 0.0,
            received: Vec::new(),
            samples: Vec::new(),
        })
        .collect();
    for frame in 0..frames {
        for event in events.iter().filter(|event| event.frame == frame) {
            deliver(&mut nodes, None, event.to, event.inlet, event.value, frame)?;
        }
        let mut at = 0;
        while let Some(node) = nodes.get_mut(at) {
            node.samples.push(node.sum);
            let (spec, sum) = (node.spec, node.sum);
            if spec
                .emits_every
                .is_some_and(|every| frame.is_multiple_of(u64::from(every.get())))
            {
                send(&mut nodes, at, spec, sum, frame)?;
            }
            at = at.saturating_add(1);
        }
    }
    let (received, samples) = nodes
        .into_iter()
        .map(|node| (node.received, node.samples))
        .unzip();
    Ok(Trace { received, samples })
}

/// A box of the graph as the reference runs it.
struct Node<'graph> {
    /// What it is.
    spec: &'graph TestBox,
    /// The sum of the values it received so far.
    sum: f64,
    /// The messages it received, in order.
    received: Vec<Received>,
    /// Its samples so far.
    samples: Vec<f64>,
}

/// Delivers `value` to inlet `inlet` of box `to` at `frame`, from box `from` (the host when
/// `None`), then, at once, every message that causes, depth first.
fn deliver(
    nodes: &mut [Node<'_>],
    from: Option<usize>,
    to: usize,
    inlet: u8,
    value: f64,
    frame: u64,
) -> Result<(), CascadeError> {
    if let Some(from) = from
        && to <= from
    {
        return Err(CascadeError::Backward { from, to });
    }
    let node = nodes.get_mut(to).ok_or(CascadeError::NoBox { to })?;
    node.received.push(Received {
        frame,
        inlet,
        value,
    });
    node.sum += value;
    let spec = node.spec;
    for send_index in 0..spec.sends {
        send(
            nodes,
            to,
            spec,
            10.0 * value + 1.0 + f64::from(send_index),
            frame,
        )?;
    }
    Ok(())
}

/// Sends `value` from box `from`, whose description is `spec`, down each of its cables in
/// their order, each message's cascade finished before the next cable.
fn send(
    nodes: &mut [Node<'_>],
    from: usize,
    spec: &TestBox,
    value: f64,
    frame: u64,
) -> Result<(), CascadeError> {
    for cable in &spec.cables {
        deliver(nodes, Some(from), cable.to, cable.inlet, value, frame)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "cascade_tests.rs"]
mod tests;
