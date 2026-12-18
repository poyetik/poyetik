//! A reference for the order of events (`spec/engine-design.md`, decision 4).
//!
//! A graph of test boxes run one frame at a time, each event delivered by immediate
//! depth-first recursion, the order decision 4 states. The engine, which processes a block box by box,
//! cannot deliver that way (a receiver has not yet computed the frames before an event); the
//! order-equivalence law (#12 step 15) holds its render and each box's events to this one.
//! [`queued`] delivers as the engine will, and a law holds it to [`reference()`] over random
//! graphs and blocks.
//! [`limited`] delivers so under a frame's capacity of box events (decision 592), which
//! defers or drops those past it, counted box by box in the graph's order: a law holds it
//! alike at every block, and equal to [`reference()`] when no frame reaches it.
//!
//! A test box keeps the sum of the values it received, which is its sample at each frame once
//! the events of that frame have reached it. On each event it relays `sends` events,
//! the `s`-th (from 0) of value `10 · value + 1 + s`, each down its cables in their order;
//! with `sends_every` of `k`, it also sends its sum down its cables at each frame that is a
//! multiple of `k`, once it has computed its sample there. Its values tell which path a
//! event took, so that an order shows in what a box received.
//!
//! A test box also has a parameter, its level, reached as the inlet [`LEVEL`] after its two
//! event ports, as a cable of events reaches a parameter (decision 4, "Events into a
//! parameter"): an event there is received, admitted and counted as any of its frame, and
//! sets the level from its frame on, but the box neither sums nor relays it.

use alloc::vec::Vec;
use core::num::{NonZeroU32, NonZeroU64};

/// The inlet of a test box's level, after its two event ports (0 and 1): an event reaching it
/// is received and counted as any other, and neither summed nor relayed.
pub const LEVEL: u8 = 2;

/// A cable from a test box's one outlet to a later box's inlet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cable {
    /// The box it reaches, by its place in the graph, after the box it leaves.
    pub to: usize,
    /// The inlet it reaches.
    pub inlet: u8,
}

/// A test box of the reference: what it relays and sends, and its outlet's cables in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestBox {
    /// How many events it sends for each one it receives.
    pub sends: u8,
    /// Every how many frames it sends its sum, if it does.
    pub sends_every: Option<NonZeroU32>,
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

/// An event a box received; two are equal when their fields are, the value by its bits.
#[derive(Debug, Clone, Copy)]
pub struct Received {
    /// The frame it acted at.
    pub frame: u64,
    /// The inlet it reached.
    pub inlet: u8,
    /// Its value.
    pub value: f64,
}

/// What the reference rendered: the events each box received, in order, and its samples.
///
/// Two traces are equal when they hold the same events and the same samples bit for bit, a
/// zero's sign included, the project's identity rule.
#[derive(Debug, Clone)]
pub struct Trace {
    /// For each box, the events it received, in the order it received them, those of its
    /// level ([`LEVEL`]) included.
    pub received: Vec<Vec<Received>>,
    /// For each box, its sample at each frame.
    pub samples: Vec<Vec<f64>>,
    /// How many box events a frame's capacity deferred to the next frame, each deferral counted.
    pub deferred: u64,
    /// How many box events a frame's capacity dropped.
    pub dropped: u64,
    /// How many box events were still deferred when the render ended, never delivered.
    pub unrendered: u64,
    /// How many box events a deferral would have taken past its limits, lost: deferred more
    /// often than the longest deferral, or past the backlog of the frame they leave.
    pub overloaded: u64,
    /// How many host events an inlet refused, having taken one at their frame or a later one
    /// ([`Limit::one_per_inlet`]).
    pub refused: u64,
}

/// What a frame's capacity does with a box event past it (decision 592).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overflow {
    /// Deferred to the next frame, where it is delivered before that frame's host events,
    /// in cascade order, and counted against its capacity.
    Defer,
    /// Dropped, and counted.
    Drop,
}

/// The most box events a frame delivers, and what becomes of those past it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    /// The box events a frame delivers at most, counted box by box in the graph's order,
    /// then in cascade order within a box: a box's arrivals are known whole when it runs,
    /// so that the count is the same at every block.
    pub capacity: u64,
    /// What becomes of the box events past it.
    pub overflow: Overflow,
    /// The most times a box event may be deferred, a frame each time: one deferred once more
    /// is overloaded, lost and counted (decision 4).
    pub deferral: u64,
    /// The most box events deferred from one frame, every box of the graph together: one more
    /// is overloaded, lost and counted, whatever block the frame falls in (decision 4: the
    /// capacity times the longest deferral, never a function of the engine block).
    pub backlog: u64,
    /// Whether an inlet takes at most one host event a frame, as the engine's does until the
    /// control boundary bounds the host's events (#12 step 17): a host event into an inlet
    /// that took one, earlier in the host's order, at its frame or a later one is refused and
    /// counted, the same at every block.
    pub one_per_inlet: bool,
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
        self.received == other.received
            && bits(&self.samples).eq(bits(&other.samples))
            && (
                self.deferred,
                self.dropped,
                self.unrendered,
                self.overloaded,
                self.refused,
            ) == (
                other.deferred,
                other.dropped,
                other.unrendered,
                other.overloaded,
                other.refused,
            )
    }
}

/// Why the reference refuses a graph or its events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CascadeError {
    /// A cable an event took reaches its own box or an earlier one: an event flows forward
    /// only (decision 4).
    Backward {
        /// The box the cable leaves.
        from: usize,
        /// The box it reaches.
        to: usize,
    },
    /// A cable a box event took, or a host event, reaches a box the graph lacks.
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

/// The render of `boxes` over `frames` frames, given `events` in the host's order, each
/// delivered depth first.
///
/// Each event acts at its frame or at the latest frame of an event given before it (`acted`),
/// as the engine acts them.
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
    let events = acted(events);
    let mut nodes = fresh(boxes);
    for frame in 0..frames {
        for event in events.iter().filter(|event| event.frame == frame) {
            deliver(&mut nodes, None, event.to, event.inlet, event.value, frame)?;
        }
        let mut at = 0;
        while let Some(node) = nodes.get_mut(at) {
            node.samples.push(node.sum);
            let (spec, sum) = (node.spec, node.sum);
            if spec
                .sends_every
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
    Ok(Trace {
        received,
        samples,
        deferred: 0,
        dropped: 0,
        unrendered: 0,
        overloaded: 0,
        refused: 0,
    })
}

/// The render of [`reference()`], delivered as the engine will, every event delivered.
///
/// # Errors
///
/// As [`limited`].
pub fn queued(
    boxes: &[TestBox],
    events: &[Event],
    frames: u64,
    block: NonZeroU64,
) -> Result<Trace, CascadeError> {
    limited(boxes, events, frames, block, None)
}

/// The head of the key of an event deferred within the block: first among its frame's
/// events, as decision 4 delivers them.
const DEFERRED: usize = 0;

/// The head of the key of a host's event: after those deferred, before every box's own
/// sends.
const HOST: usize = 1;

/// The head of the key of a box's own send: after every cascade of the host's events at
/// its frame.
const OWN_SENT: usize = 2;

/// A mistake a law of the event delivery must refuse, kept so that each law shows it still
/// would (`CLAUDE.md`, "A law comes with the cheat it catches").
///
/// [`cheated`] renders as [`limited`] does, but for the one mistake named. The laws'
/// counterexamples, never a reference: no law compares the engine with a cheated render as
/// an expected one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cheat {
    /// A box's events ordered by their frame alone, in the order they reached it, where
    /// decision 4 orders a frame's by their path in the cascade.
    ByFrameAlone,
    /// A box's own sends delivered before the host's events of their frame, where
    /// decision 4 delivers them after every cascade of the host's.
    OwnBeforeHost,
    /// A frame's capacity counted once for its whole block, where decision 4 counts it per
    /// frame, so that what a frame admits depends on the engine block.
    CapacityPerBlock,
    /// An event deferred past its frame's capacity to the next block's first frame, where
    /// decision 4 defers it to the next frame, whatever block that falls in.
    DeferToNextBlock,
    /// An event deferred to a frame delivered after that frame's others, where decision 4
    /// delivers it first.
    DeferredLast,
    /// The host's events counted against a frame's capacity, which counts box events alone.
    HostCounted,
    /// Two paths in the cascade ordered by their deepest difference, where decision 4 orders
    /// them by their first.
    DeepestDifference,
    /// The events deferred from a frame counted with every other frame's of its block, where
    /// decision 4 bounds each frame's backlog, whatever block the frame falls in.
    BacklogPerBlock,
}

/// The render of [`limited`] but for the mistake `cheat`, the counterexample a law keeps.
///
/// # Errors
///
/// As [`limited`].
pub fn cheated(
    boxes: &[TestBox],
    events: &[Event],
    frames: u64,
    block: NonZeroU64,
    limit: Option<Limit>,
    cheat: Cheat,
) -> Result<Trace, CascadeError> {
    run(boxes, events, frames, block, (limit, Some(cheat)))
}

/// The render of [`reference()`], delivered as the engine will, each frame delivering at most
/// the box events `limit` allows, if any limit.
///
/// Block by block, box by box in the graph's order, each box handling the events of each frame before computing it, in the
/// order of their path in the cascade, a key of which each send extends its parent's.
///
/// # Errors
///
/// As [`reference()`], every cable and event checked before rendering, whether a box event takes
/// it or not.
pub fn limited(
    boxes: &[TestBox],
    events: &[Event],
    frames: u64,
    block: NonZeroU64,
    limit: Option<Limit>,
) -> Result<Trace, CascadeError> {
    run(boxes, events, frames, block, (limit, None))
}

/// The order of two pending events of a box: by frame, then by their path in the cascade,
/// unless `cheat` orders them otherwise.
fn ordered(cheat: Option<Cheat>, one: &Pending, other: &Pending) -> core::cmp::Ordering {
    match cheat {
        Some(Cheat::ByFrameAlone) => one.frame.cmp(&other.frame),
        Some(Cheat::DeepestDifference) => one
            .frame
            .cmp(&other.frame)
            .then_with(|| one.key.iter().rev().cmp(other.key.iter().rev())),
        _ => (one.frame, &one.key).cmp(&(other.frame, &other.key)),
    }
}

/// The head of an own send's key: [`OWN_SENT`], or, cheating, [`DEFERRED`], before the host's.
fn own_sent(cheat: Option<Cheat>) -> usize {
    if cheat == Some(Cheat::OwnBeforeHost) {
        DEFERRED
    } else {
        OWN_SENT
    }
}

/// The head of a deferred event's key: [`DEFERRED`], or, cheating, after its frame's every
/// other event.
fn deferred_head(cheat: Option<Cheat>) -> usize {
    if cheat == Some(Cheat::DeferredLast) {
        OWN_SENT.saturating_add(1)
    } else {
        DEFERRED
    }
}

/// The frame whose backlog an event deferred from `frame` counts against: its own, or,
/// cheating, its block's first, `start`.
fn backlog_of(cheat: Option<Cheat>, frame: u64, start: u64) -> u64 {
    if cheat == Some(Cheat::BacklogPerBlock) {
        start
    } else {
        frame
    }
}

/// [`limited`], or [`cheated`] with `cheat`.
fn run(
    boxes: &[TestBox],
    events: &[Event],
    frames: u64,
    block: NonZeroU64,
    (limit, cheat): (Option<Limit>, Option<Cheat>),
) -> Result<Trace, CascadeError> {
    checked(boxes, events, frames)?;
    let acted = acted(events);
    let taken = taken(&acted, limit.is_some_and(|limit| limit.one_per_inlet));
    let refused = u64::try_from(taken.iter().filter(|&&kept| !kept).count()).unwrap_or(u64::MAX);
    let mut nodes = fresh(boxes);
    let (mut deferred, mut dropped, mut unrendered, mut overloaded) = (0_u64, 0_u64, 0_u64, 0_u64);
    // The box events deferred from each frame so far, every box together.
    let mut held: alloc::collections::BTreeMap<u64, u64> = alloc::collections::BTreeMap::new();
    // The box events deferred past a block's last frame, to the next block's first.
    let mut carried: Vec<Pending> = Vec::new();
    // The blocks are counted once, so that the loop ends whatever happens inside it.
    for number in 0..frames.div_ceil(block.get()) {
        let start = number.saturating_mul(block.get());
        let end = frames.min(start.saturating_add(block.get()));
        // The box events each frame of the block delivered so far, box by box; or, cheating,
        // the block's together.
        let mut counts: Vec<u64> = (start..end).map(|_| 0).collect();
        let mut block_count = 0_u64;
        let mut pending: Vec<Pending> = hosted(&acted, &taken, start..end)
            .chain(core::mem::take(&mut carried))
            .collect();
        for (at, node) in nodes.iter_mut().enumerate() {
            let (mut mine, rest): (Vec<Pending>, Vec<Pending>) =
                pending.into_iter().partition(|message| message.to == at);
            pending = rest;
            mine.sort_by(|one, other| ordered(cheat, one, other));
            let mut mine = mine.into_iter().peekable();
            for (frame, count) in (start..end).zip(counts.iter_mut()) {
                // The events deferred to this frame come first (key 0), in cascade order.
                let mut later: Vec<Pending> = Vec::new();
                while let Some(message) = mine.next_if(|message| message.frame == frame) {
                    let count = if cheat == Some(Cheat::CapacityPerBlock) {
                        &mut block_count
                    } else {
                        &mut *count
                    };
                    let backlog = held.entry(backlog_of(cheat, frame, start)).or_default();
                    let Some(message) = admitted(
                        (message, cheat),
                        limit,
                        (count, backlog),
                        &mut later,
                        (&mut deferred, &mut dropped, &mut overloaded),
                    ) else {
                        continue;
                    };
                    node.received.push(Received {
                        frame,
                        inlet: message.inlet,
                        value: message.value,
                    });
                    if message.inlet == LEVEL {
                        continue;
                    }
                    node.sum += message.value;
                    for send_index in 0..node.spec.sends {
                        let value = relayed(message.value, send_index);
                        let mut key = message.key.clone();
                        key.push(usize::from(send_index));
                        pending.extend(sent(node.spec, (&key, message.deferrals), frame, value));
                    }
                }
                node.samples.push(node.sum);
                if node
                    .spec
                    .sends_every
                    .is_some_and(|every| frame.is_multiple_of(u64::from(every.get())))
                {
                    // Sent after every cascade of the host's events at that frame, in box order.
                    pending.extend(sent(
                        node.spec,
                        (&[own_sent(cheat), at], 0),
                        frame,
                        node.sum,
                    ));
                }
                // Deferred within the block: before every event of the next frame; past it,
                // to the next block's; past the render, never delivered.
                if frame.saturating_add(1) < end && cheat != Some(Cheat::DeferToNextBlock) {
                    // Merged in cascade order with what earlier boxes' deferred events sent
                    // to the same frame, whose keys open with 0 too.
                    let following: Vec<Pending> = mine.collect();
                    later.extend(following);
                    later.sort_by(|one, other| ordered(cheat, one, other));
                    mine = later.into_iter().peekable();
                } else if frame.saturating_add(1) < frames {
                    // To the next block's first frame: the next frame at the block's last, or,
                    // cheating, wherever in the block it was deferred from.
                    carried.extend(later.into_iter().map(|message| Pending {
                        frame: end,
                        ..message
                    }));
                } else {
                    unrendered =
                        unrendered.saturating_add(u64::try_from(later.len()).unwrap_or(u64::MAX));
                }
            }
        }
    }
    let (received, samples) = nodes
        .into_iter()
        .map(|node| (node.received, node.samples))
        .unzip();
    Ok(Trace {
        received,
        samples,
        deferred,
        dropped,
        unrendered,
        overloaded,
        refused,
    })
}

/// The host's events of `events` taken (`taken`) at the frames of `block`, each keyed first
/// (1) by its place among those of its frame, those refused included.
fn hosted<'events>(
    events: &'events [Event],
    taken: &'events [bool],
    block: core::ops::Range<u64>,
) -> impl Iterator<Item = Pending> + 'events {
    events
        .iter()
        .enumerate()
        .filter(move |&(index, event)| {
            taken.get(index).copied().unwrap_or(false) && block.contains(&event.frame)
        })
        .map(|(index, event)| {
            let place = events
                .iter()
                .take(index)
                .filter(|earlier| earlier.frame == event.frame)
                .count();
            Pending {
                to: event.to,
                frame: event.frame,
                key: alloc::vec![HOST, place],
                deferrals: 0,
                host: true,
                inlet: event.inlet,
                value: event.value,
            }
        })
}

/// `events` at the frames they act at: one given after a later one at that one's frame, as the
/// engine acts them (`audio_core::Plan::process_with`), so that a frame's events keep the
/// host's order.
fn acted(events: &[Event]) -> Vec<Event> {
    let mut latest = 0_u64;
    events
        .iter()
        .map(|&event| {
            latest = latest.max(event.frame);
            Event {
                frame: latest,
                ..event
            }
        })
        .collect()
}

/// Whether each of `events` is taken: every one, or, with `one_per_inlet`, those after no
/// earlier one, in the host's order, into the same inlet at their frame or a later one.
fn taken(events: &[Event], one_per_inlet: bool) -> Vec<bool> {
    let mut last: alloc::collections::BTreeMap<(usize, u8), u64> =
        alloc::collections::BTreeMap::new();
    events
        .iter()
        .map(|event| {
            if !one_per_inlet {
                return true;
            }
            let fresh = last
                .get(&(event.to, event.inlet))
                .is_none_or(|&frame| frame < event.frame);
            if fresh {
                let _earlier = last.insert((event.to, event.inlet), event.frame);
            }
            fresh
        })
        .collect()
}

/// Refuses, before anything renders, an event at or past `frames`, then a cable to its own
/// box or an earlier one, then a cable or an event to a box the graph lacks, whether a box
/// event would take it or not.
fn checked(boxes: &[TestBox], events: &[Event], frames: u64) -> Result<(), CascadeError> {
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
    Ok(())
}

/// `message` if its frame delivers it: a host event always, a box event while the frame's
/// `count` of box events is below `limit`'s capacity, counting it; past it, deferred into
/// `later` at the next frame, its key opened by 0, or dropped, each counted in `overflowed`
/// (deferred, dropped, overloaded). A deferral past the limit's longest, or past the
/// backlog of the frame (`held`, the events every box deferred from it so far), overloads.
fn admitted(
    (message, cheat): (Pending, Option<Cheat>),
    limit: Option<Limit>,
    (count, held): (&mut u64, &mut u64),
    later: &mut Vec<Pending>,
    overflowed: (&mut u64, &mut u64, &mut u64),
) -> Option<Pending> {
    if message.host && cheat != Some(Cheat::HostCounted) {
        return Some(message);
    }
    if let Some(limit) = limit
        && *count >= limit.capacity
    {
        let (deferred, dropped, overloaded) = overflowed;
        match limit.overflow {
            Overflow::Defer => {
                // The times it was deferred, this one included.
                let times = message.deferrals.saturating_add(1);
                if times > limit.deferral || *held >= limit.backlog {
                    *overloaded = overloaded.saturating_add(1);
                    return None;
                }
                *held = held.saturating_add(1);
                *deferred = deferred.saturating_add(1);
                let mut key = alloc::vec![deferred_head(cheat)];
                key.extend(message.key);
                later.push(Pending {
                    frame: message.frame.saturating_add(1),
                    key,
                    deferrals: times,
                    ..message
                });
            }
            Overflow::Drop => *dropped = dropped.saturating_add(1),
        }
        return None;
    }
    *count = count.saturating_add(1);
    Some(message)
}

/// An event on its way to a later box, as [`queued`] holds it.
struct Pending {
    /// The box it reaches.
    to: usize,
    /// The frame it acts at.
    frame: u64,
    /// Its path in the cascade: its order among the events of its frame, opened by 0 for an
    /// event deferred to it, 1 for a host event and 2 for a box's own send.
    key: Vec<usize>,
    /// The times it, or the event it answers, was deferred, counted apart from its path, so
    /// that a cheat on the order changes the order alone.
    deferrals: u64,
    /// Whether the host gave it, which no frame's capacity counts.
    host: bool,
    /// The inlet it reaches.
    inlet: u8,
    /// Its value.
    value: f64,
}

/// The events `value` makes down each cable of `spec`, in their order, the cable's place
/// ending each one's key, after `key`, each carrying `deferrals`, those of its cause.
fn sent<'cables>(
    spec: &'cables TestBox,
    (key, deferrals): (&'cables [usize], u64),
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
            deferrals,
            host: false,
            inlet: cable.inlet,
            value,
        }
    })
}

/// The value of the `send_index`-th event a test box relays for one of `value`:
/// `10 · value + 1 + send_index`, which tells the path an event took.
#[must_use]
pub fn relayed(value: f64, send_index: u8) -> f64 {
    10.0_f64 * value + 1.0_f64 + f64::from(send_index)
}

/// A box of the graph as the reference runs it.
struct Node<'graph> {
    /// What it is.
    spec: &'graph TestBox,
    /// The sum of the values it received so far.
    sum: f64,
    /// The events it received, in order.
    received: Vec<Received>,
    /// Its samples so far.
    samples: Vec<f64>,
}

/// The boxes of the graph `boxes`, before they render.
fn fresh(boxes: &[TestBox]) -> Vec<Node<'_>> {
    boxes
        .iter()
        .map(|spec| Node {
            spec,
            sum: 0.0,
            received: Vec::new(),
            samples: Vec::new(),
        })
        .collect()
}

/// Delivers `value` to inlet `inlet` of box `to` at `frame`, from box `from` (the host when
/// `None`), then, at once, every event that causes, depth first.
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
    if inlet == LEVEL {
        return Ok(());
    }
    node.sum += value;
    let spec = node.spec;
    for send_index in 0..spec.sends {
        send(nodes, to, spec, relayed(value, send_index), frame)?;
    }
    Ok(())
}

/// Sends `value` from box `from`, whose description is `spec`, down each of its cables in
/// their order, each event's cascade finished before the next cable.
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
