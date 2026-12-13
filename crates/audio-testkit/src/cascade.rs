//! A reference for the order of messages (`spec/engine-design.md`, decision 4).
//!
//! A graph of test boxes run one frame at a time, each message delivered by immediate
//! depth-first recursion, the order decision 4 states. The engine, which processes a block box by box,
//! cannot deliver that way (a receiver has not yet computed the frames before a message); the
//! order-equivalence law (#12 step 15) holds its render and each box's messages to this one.
//! [`queued`] delivers as the engine will, and a law holds it to [`reference()`] over random
//! graphs and blocks.
//!
//! A test box keeps the sum of the values it received, which is its sample at each frame once
//! the messages of that frame have reached it. On each message it relays `sends` messages,
//! the `s`-th (from 0) of value `10 · value + 1 + s`, each down its cables in their order;
//! with `emits_every` of `k`, it also sends its sum down its cables at each frame that is a
//! multiple of `k`, once it has computed its sample there. Its values tell which path a
//! message took, so that an order shows in what a box received.

use alloc::vec::Vec;
use core::num::{NonZeroU32, NonZeroU64};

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
#[derive(Debug, Clone, Copy)]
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

/// A message a box received; two are equal when their fields are, the value by its bits.
#[derive(Debug, Clone, Copy)]
pub struct Received {
    /// The frame it acted at.
    pub frame: u64,
    /// The inlet it reached.
    pub inlet: u8,
    /// Its value.
    pub value: f64,
}

/// What the reference rendered: the messages each box received, in order, and its samples.
///
/// Two traces are equal when they hold the same messages and the same samples bit for bit, a
/// zero's sign included, the project's identity rule.
#[derive(Debug, Clone)]
pub struct Trace {
    /// For each box, the messages it received, in the order it received them.
    pub received: Vec<Vec<Received>>,
    /// For each box, its sample at each frame.
    pub samples: Vec<Vec<f64>>,
}

impl PartialEq for Received {
    fn eq(&self, other: &Self) -> bool {
        (self.frame, self.inlet, self.value.to_bits())
            == (other.frame, other.inlet, other.value.to_bits())
    }
}

impl PartialEq for Trace {
    fn eq(&self, other: &Self) -> bool {
        /// A box's samples, by their bits.
        fn bits(samples: &[Vec<f64>]) -> impl Iterator<Item = Vec<u64>> + '_ {
            samples
                .iter()
                .map(|frames| frames.iter().map(|sample| sample.to_bits()).collect())
        }
        self.received == other.received && bits(&self.samples).eq(bits(&other.samples))
    }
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

/// The render of [`reference()`], delivered as the engine will.
///
/// Block by block, box by box in the graph's order, each box handling the messages of each frame before computing it, in the
/// order of their path in the cascade, a key of which each send extends its parent's.
///
/// # Errors
///
/// As [`reference()`], every cable and event checked before rendering, whether a message takes
/// it or not.
pub fn queued(
    boxes: &[TestBox],
    events: &[Event],
    frames: u64,
    block: NonZeroU64,
) -> Result<Trace, CascadeError> {
    if let Some(index) = events.iter().position(|event| event.frame >= frames) {
        return Err(CascadeError::PastTheEnd { index });
    }
    for (from, spec) in boxes.iter().enumerate() {
        for cable in &spec.cables {
            if cable.to <= from {
                return Err(CascadeError::Backward { from, to: cable.to });
            }
        }
    }
    let reached = boxes
        .iter()
        .flat_map(|spec| spec.cables.iter().map(|cable| cable.to));
    if let Some(to) = reached
        .chain(events.iter().map(|event| event.to))
        .find(|&to| to >= boxes.len())
    {
        return Err(CascadeError::NoBox { to });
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
    // The blocks are counted once, so that the loop ends whatever happens inside it.
    for number in 0..frames.div_ceil(block.get()) {
        let start = number.saturating_mul(block.get());
        let end = frames.min(start.saturating_add(block.get()));
        // The host's events of the block, each keyed first (0) by its place among those of its frame.
        let mut pending: Vec<Pending> = events
            .iter()
            .enumerate()
            .filter(|(_, event)| (start..end).contains(&event.frame))
            .map(|(index, event)| {
                let place = events
                    .iter()
                    .take(index)
                    .filter(|earlier| earlier.frame == event.frame)
                    .count();
                Pending {
                    to: event.to,
                    frame: event.frame,
                    key: alloc::vec![0, place],
                    inlet: event.inlet,
                    value: event.value,
                }
            })
            .collect();
        for (at, node) in nodes.iter_mut().enumerate() {
            let (mut mine, rest): (Vec<Pending>, Vec<Pending>) =
                pending.into_iter().partition(|message| message.to == at);
            pending = rest;
            mine.sort_by(|one, other| (one.frame, &one.key).cmp(&(other.frame, &other.key)));
            let mut mine = mine.into_iter().peekable();
            for frame in start..end {
                while let Some(message) = mine.next_if(|message| message.frame == frame) {
                    node.received.push(Received {
                        frame,
                        inlet: message.inlet,
                        value: message.value,
                    });
                    node.sum += message.value;
                    for send_index in 0..node.spec.sends {
                        let value = relayed(message.value, send_index);
                        let mut key = message.key.clone();
                        key.push(usize::from(send_index));
                        pending.extend(sent(node.spec, &key, frame, value));
                    }
                }
                node.samples.push(node.sum);
                if node
                    .spec
                    .emits_every
                    .is_some_and(|every| frame.is_multiple_of(u64::from(every.get())))
                {
                    // Emitted after every cascade of the host's events at that frame (1), in box order.
                    pending.extend(sent(node.spec, &[1, at], frame, node.sum));
                }
            }
        }
    }
    let (received, samples) = nodes
        .into_iter()
        .map(|node| (node.received, node.samples))
        .unzip();
    Ok(Trace { received, samples })
}

/// A message on its way to a later box, as [`queued`] holds it.
struct Pending {
    /// The box it reaches.
    to: usize,
    /// The frame it acts at.
    frame: u64,
    /// Its path in the cascade: its order among the messages of its frame.
    key: Vec<usize>,
    /// The inlet it reaches.
    inlet: u8,
    /// Its value.
    value: f64,
}

/// The messages `value` makes down each cable of `spec`, in their order, the cable's place
/// ending each one's key, after `key`.
fn sent<'cables>(
    spec: &'cables TestBox,
    key: &'cables [usize],
    frame: u64,
    value: f64,
) -> impl Iterator<Item = Pending> + 'cables {
    spec.cables.iter().enumerate().map(move |(place, cable)| {
        let mut path = key.to_vec();
        path.push(place);
        Pending {
            to: cable.to,
            frame,
            key: path,
            inlet: cable.inlet,
            value,
        }
    })
}

/// The value of the `send_index`-th message a test box relays for one of `value`:
/// `10 · value + 1 + send_index`, which tells the path a message took.
fn relayed(value: f64, send_index: u8) -> f64 {
    10.0_f64 * value + 1.0_f64 + f64::from(send_index)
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
        send(nodes, to, spec, relayed(value, send_index), frame)?;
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
