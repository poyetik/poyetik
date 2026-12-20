//! Building and running the execution plan.
//!
//! A plan is built from a [`Patch`] outside the audio thread, with one known deviation:
//! in the browser, the engine processor builds its plan on the audio thread, once, before
//! it renders (#12 step 30). The patch is validated, its boxes are sorted in a
//! deterministic execution order and every box instance is created (all memory is
//! reserved here). Running the plan then only reads and writes buffers that already
//! exist.

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

use alloc::collections::btree_map::Entry;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::iter;

use crate::delivery::{
    Delivery, EventBudget, EventCable, EventReport, Events, Gathered, HostEvent, delivery_of,
};
use crate::drive::{Change, Drive, EventQuantum, ParamEvent, ParamRef};
use crate::math::{Lanes, add_two, sum_blocks};
use crate::object::signals_before;
use crate::{
    BLOCK_SIZE, Binary64, Block, Capability, Connection, CoreError, Dispatch, DrivenValues,
    ExecutionMode, Inlet, Node, NodeId, ObjectSpec, ParamValues, Patch, PortKind, Sample,
    SampleRate, Spec,
};

/// One box instance in execution order, held as `I` ([`Dispatch`]), with its own input
/// buffers; it writes its outputs straight into its bus slots.
#[derive(Debug)]
struct Running<S: Sample, I, const N: usize> {
    /// The box this instance runs.
    node: NodeId,
    /// The box instance.
    object: I,
    /// Input buffers, one block per inlet, in one buffer on the heap read as its blocks (no
    /// block is built on the stack, whatever the engine block): a connected inlet is
    /// rewritten before every block, an unconnected one stays silent from the build on.
    inputs: Vec<S>,
    /// For each connected inlet, in inlet order, the inlet and how it is fed from the bus
    /// slots of its cables (in the canonical cable order). An unconnected inlet has none: it
    /// stays silent from the build on.
    feeds: Vec<(usize, Feed<usize>)>,
    /// First bus slot of this instance's outputs: its outlets write the `outlets` slots
    /// from there on (consecutive, and written by no other instance), handed to the box as
    /// the last block left them, which the box may not rely on (`Object::process`: it
    /// writes every sample).
    first_slot: usize,
    /// Number of outlets of the box.
    outlets: usize,
    /// Its parameters, as the plan drives them; none for a box without parameters, which
    /// renders every block by its steady body, decided when the plan is built: such a box
    /// pays no check per block, and a box with parameters pays the check of the option
    /// (`spec/benchmarks.md`, "A box's parameters driven each block, and a box without
    /// parameters undriven").
    drive: Option<Drive>,
}

/// The sources of a block, in their summing order: the first, then the others. A block with
/// sources has a first one by construction.
type Sources<K> = (K, Vec<K>);

/// How a block is fed from its sources (bus slots, or the inlets of output boxes), decided
/// when the plan is built so that processing takes no decision: the reduction order of
/// decision 28 of `spec/engine-design.md` returns one term bit for bit and two as their
/// sum, so one source is a plain copy, two are added frame by frame, and only three or more
/// pay for the lanes of the reduction order.
#[derive(Debug)]
enum Feed<K> {
    /// A single source, copied bit for bit (`-0.0` and NaN payloads included).
    Single(K),
    /// Two sources, added frame by frame, the first plus the second: the reduction order of
    /// two terms (lane 0 and lane 1, joined by the last step of the tree), with no scratch.
    Two(K, K),
    /// Three or more sources, summed in the reduction order, in this order, with the plan's
    /// one set of scratch lanes, which only such a sum reaches.
    Several(Vec<K>),
}

impl<K: Copy> Feed<K> {
    /// How `sources`, its first then the rest, in their summing order, feed a block: a block
    /// with a feed has a first source by construction.
    fn new(sources: Sources<K>) -> Self {
        Self::made(sources)
    }

    /// [`Feed::new`]'s body, a function of its own so that mutation testing reaches it:
    /// cargo-mutants never mutates a function named `new`.
    fn made((first, rest): Sources<K>) -> Self {
        match *rest.as_slice() {
            [] => Self::Single(first),
            [second] => Self::Two(first, second),
            [..] => Self::Several(iter::once(first).chain(rest).collect()),
        }
    }

    /// Writes into `out` the block this feed gives, reading each source through `read`
    /// (which finds every source the plan built), with `lanes` as the scratch of a sum of
    /// three or more.
    ///
    /// `read` finds every source the plan built (`source_slot` gives every slot below the
    /// bus length; every channel source is an instance and one of its inlets, from `build`),
    /// so no source is ever missing. Were a plan built wrong, a sum of three or more would
    /// read the missing source as silence in its place (tested), the later terms keeping
    /// their lanes: the sum of the same patch with that cable silent. A single or two-term
    /// feed skips the write instead, leaving `out` as the last block left it: unreachable,
    /// and reviewed, not tested. Each arm takes the form measured the cheaper per block
    /// (`spec/benchmarks.md`, "Measured design choices"): reading as silence
    /// costs single and two-term feeds more than the skip, and saves sums of three or more
    /// instructions against it, for a larger module.
    ///
    /// The lanes reach the sum directly, and the compiler chooses where their addresses are
    /// computed: once per block, before the loop over the boxes (a cost per plan, which every
    /// plan with a box pays each block), or in each sum of three or more (a cost per summing
    /// point). Its choice follows the shape of the whole loop, not of this function: both are
    /// measured on whole patches in `spec/benchmarks.md`, "The lanes' barrier" and "The
    /// lanes' addresses computed where they are summed", and a change of it shows in the
    /// benchmarks.
    fn write<'source, S: Sample + 'source, const N: usize>(
        &self,
        out: &mut Block<S, N>,
        lanes: &mut Lanes<S, N>,
        read: impl Fn(K) -> Option<&'source Block<S, N>>,
    ) {
        match self {
            Self::Single(source) => {
                // `read` finds every source the plan built: the block is always copied, in
                // place (an assignment of the array would go through a temporary on the
                // stack in a debug build, too large for a thread's stack at the largest
                // engine block).
                for (copy, block) in iter::once(out).zip(read(*source)) {
                    copy.copy_from_slice(block);
                }
            }
            Self::Two(first, second) => {
                // `read` finds both sources: the blocks are always added.
                for ((total, one), other) in iter::once(out).zip(read(*first)).zip(read(*second)) {
                    add_two(total, one, other);
                }
            }
            Self::Several(sources) => {
                // A source `read` cannot find is silence in its place.
                sum_blocks(out, lanes, sources.iter().map(|&source| read(source)));
            }
        }
    }
}

/// A validated, ready-to-run execution plan computing in `S` (the precision of the render,
/// [`Sample`]), advanced one block at a time by [`Plan::process`].
///
/// To render a number of frames offline, whatever the block boundaries, hand the plan to
/// a [`crate::Renderer`], which owns it: the two ways of advancing time can then never be
/// mixed on one plan.
///
/// `I` is how the plan holds and calls its box instances ([`Dispatch`]), always named, so
/// that no plan takes a slower path by omission: `Box<dyn BoxInstance<S>>` calls each through
/// its virtual table, one indirect call per box per block; the engine's own box types are
/// called directly through `audio_boxes::BuiltIn` (its `EnginePlan`), which leaves the
/// virtual table to the box types loaded at run time (`spec/engine-design.md`, decision
/// 33). A plan without it does not compile:
///
/// ```compile_fail,E0107
/// fn channels(plan: &audio_core::Plan<audio_core::Binary64>) -> usize {
///     plan.channels()
/// }
/// ```
///
/// The same function naming it compiles, so the missing type is the only error above:
///
/// ```
/// use audio_core::{Binary64, BoxInstance, Plan};
///
/// fn channels(plan: &Plan<Binary64, Box<dyn BoxInstance<Binary64>>>) -> usize {
///     plan.channels()
/// }
/// ```
#[derive(Debug)]
pub struct Plan<S: Sample, I, const N: usize = BLOCK_SIZE> {
    /// Box instances in execution order.
    instances: Vec<Running<S, I, N>>,
    /// Every outlet of every box, boxes in id order: what connections read from.
    bus: Vec<S>,
    /// How each engine output channel is fed, one feed per channel, from the instances
    /// whose inputs go to the engine output (boxes with [`Capability::AudioOutput`]):
    /// channel `c` reads the inlets `c` of those that have one, by box id, as
    /// `(instance index, inlet)`.
    channel_feeds: Vec<Feed<(usize, usize)>>,
    /// For each engine output channel, whether its block can hold a subnormal sample in
    /// the plan's precision: whether it is a sum, of several output boxes or of several
    /// cables into the one output box inlet it reads. A channel that is not reads one box
    /// output through one cable, or silence, which never hold one (decision 11: every box
    /// flushes its outputs, the box law that no box outputs a subnormal), so delivery
    /// skips the flush there ([`Plan::channel_is_sum`]).
    channel_sums: Vec<bool>,
    /// The scratch lanes of every sum of three or more blocks (decision 28 of
    /// `spec/engine-design.md`), one set for the whole plan: reserved when it is built, so
    /// that summing never allocates, and reached only by such a sum, so that a plan without
    /// one never touches them while processing.
    lanes: Lanes<S, N>,
    /// The rate it runs at, which converts a ramp's microseconds to frames.
    rate: SampleRate,
    /// The absolute frame of the next block's first frame.
    frame: u64,
    /// The grid its changes and the host's events act on, its patch's ([`Patch::quantum`]).
    quantum: EventQuantum,
    /// The changes applied after the frame they act at, at the first frame still to be
    /// processed.
    late: u64,
    /// The host events it took and refused for want of any box taking events, when it has no
    /// delivery: a plan with one counts them in its delivery's report.
    unrouted: u64,
    /// The driven scratch, as many blocks as the largest parameter count of its boxes
    /// ([`DrivenValues::lend`]), none when no box has a parameter: one for the whole plan,
    /// its instances running one after another on one thread.
    scratch: Option<DrivenValues<N>>,
    /// The delivery of its events, none when no box takes or sends events, which then costs
    /// nothing per block (`spec/engine-design.md`, decisions 4 and 19).
    events: Option<Events>,
}

/// How many of the changes and of the host events given a block took ([`Plan::process_with`]):
/// the caller keeps the rest for a later block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
#[non_exhaustive]
pub struct Taken {
    /// The leading changes taken.
    pub changes: usize,
    /// The leading host events taken.
    pub events: usize,
}

/// A box resolved against the registry.
#[derive(Debug)]
struct Resolved<'patch> {
    /// The box from the patch.
    node: &'patch Node,
    /// Its parameter values, in spec order, with its box type ([`ParamValues::spec`]): a
    /// parameter of format 1 is its binary32 value, exact in binary64.
    params: ParamValues,
    /// First bus slot of its outlets (outlets occupy consecutive slots, boxes in id
    /// order).
    first_slot: usize,
}

/// Resolves the box type and parameter values of a box.
///
/// A subnormal parameter, written or default, is a zero of its sign (decisions 5 and 11 of
/// `spec/engine-design.md`): flushed once, before its range is checked, and given to the box
/// so in [`crate::Params`], so that a box is never given one. A parameter of format 1 is its binary32
/// value, exact in binary64, flushed after the document's number is rounded to binary32: a
/// number in [2^-126 - 2^-150, 2^-126) is 2^-126 there in IEEE arithmetic (a host's flush
/// may give a zero of its sign instead, decision 11, #24 step 196), where binary64 parameters will hold
/// it as a zero, which the migration from format 1 answers (#3 step 7).
fn resolve<'patch>(
    node: &'patch Node,
    registry: &[Spec],
    first_slot: usize,
) -> Result<Resolved<'patch>, CoreError> {
    let spec = registry
        .iter()
        .find(|spec| spec.name() == node.kind)
        .ok_or_else(|| CoreError::UnknownObject {
            node: node.id,
            kind: node.kind.clone(),
        })?;
    let mut values: Vec<Binary64> = spec
        .params()
        .iter()
        .map(|param| Binary64::new(param.default_value).as_parameter())
        .collect();
    for (name, &value) in &node.params {
        let (param, slot) = spec
            .params()
            .iter()
            .zip(values.iter_mut())
            .find(|(param, _)| param.name() == name.as_str())
            .ok_or_else(|| CoreError::UnknownParam {
                node: node.id,
                name: name.clone(),
            })?;
        *slot = param
            .checked(Binary64::new(value))
            .ok_or_else(|| CoreError::ParamOutOfRange {
                node: node.id,
                name: name.clone(),
                value: value.to_bits(),
                minimum: param.minimum.to_bits(),
                maximum: param.maximum.to_bits(),
            })?;
    }
    let params = ParamValues::flushed(spec, values);
    Ok(Resolved {
        node,
        params,
        first_slot,
    })
}

/// Checks that a cable joins existing ports of one kind, and returns what it carries: the bus
/// slot a signal cable reads and the block it feeds, or the event inlet an event cable ends
/// on; a parameter is an event inlet of its box (decided 2026-12-13).
///
/// # Errors
///
/// [`CoreError::UnknownNode`], [`CoreError::InvalidOutlet`] and [`CoreError::InvalidInlet`]
/// for a box or a port it lacks, [`CoreError::UnknownParam`] for a parameter its box type
/// lacks, [`CoreError::InletPastLimit`] for a parameter numbered past a `u16`, and
/// [`CoreError::KindMismatch`] for a cable joining a signal to events.
fn source_slot(
    connection: &Connection,
    nodes: &BTreeMap<NodeId, Resolved<'_>>,
) -> Result<Carried, CoreError> {
    let from = nodes
        .get(&connection.from)
        .ok_or(CoreError::UnknownNode(connection.from))?;
    let to = nodes
        .get(&connection.to)
        .ok_or(CoreError::UnknownNode(connection.to))?;
    // An outlet is numbered within a `u16`, the patch format's range, so that the events of
    // one carry its number at one width on every target.
    let (outlet_number, outlet) = u16::try_from(connection.outlet)
        .ok()
        .and_then(|number| {
            from.params
                .spec()
                .outlets()
                .get(usize::from(number))
                .map(|port| (number, port.kind))
        })
        .ok_or(CoreError::InvalidOutlet {
            node: connection.from,
            outlet: connection.outlet,
        })?;
    // The inlet's kind and its number among the box's inlets, a parameter's after every
    // port, by its place among the parameters.
    let (inlet, number) = match &connection.inlet {
        Inlet::Port(index) => (
            to.params
                .spec()
                .inlets()
                .get(usize::from(*index))
                .ok_or_else(|| CoreError::InvalidInlet {
                    node: connection.to,
                    inlet: usize::from(*index),
                })?
                .kind,
            *index,
        ),
        Inlet::Param(name) => {
            let place = to
                .params
                .spec()
                .params()
                .iter()
                .position(|param| param.name() == &**name)
                .ok_or_else(|| CoreError::UnknownParam {
                    node: connection.to,
                    name: String::from(&**name),
                })?;
            // A parameter takes events: a signal cabled to one joins two kinds, the cause named
            // before its number is read.
            if outlet != PortKind::Event {
                return Err(CoreError::KindMismatch {
                    connection: connection.clone(),
                    outlet,
                    inlet: PortKind::Event,
                });
            }
            // Numbered past what a `u16` holds, it would collide with another number.
            let number = to
                .params
                .spec()
                .inlets()
                .len()
                .checked_add(place)
                .and_then(|number| u16::try_from(number).ok())
                .ok_or_else(|| CoreError::InletPastLimit {
                    connection: connection.clone(),
                })?;
            (PortKind::Event, number)
        }
    };
    match (outlet, inlet, &connection.inlet) {
        // In bounds: the outlet exists, so the slot is below the bus length.
        // An event port has no block (decision 25): a signal outlet's slot is its place among
        // its box's signal outlets, a signal inlet's block its place among the signal inlets.
        (PortKind::Signal, PortKind::Signal, Inlet::Port(index)) => Ok(Carried::Signal {
            slot: from.first_slot.saturating_add(signals_before(
                from.params.spec().outlets(),
                connection.outlet,
            )),
            inlet: signals_before(to.params.spec().inlets(), usize::from(*index)),
        }),
        (PortKind::Event, PortKind::Event, _) => Ok(Carried::Events {
            outlet: outlet_number,
            inlet: number,
        }),
        (outlet, inlet, _) => Err(CoreError::KindMismatch {
            connection: connection.clone(),
            outlet,
            inlet,
        }),
    }
}

/// The slots summed into each connected signal inlet, by box and signal inlet.
type Inlets = BTreeMap<(NodeId, usize), Sources<usize>>;

/// The slots summed into each connected signal inlet, in the canonical cable order (the first,
/// then the others), and the cables of events, in that order too.
///
/// # Errors
///
/// As [`source_slot`], for the first cable it refuses.
fn routed(
    connections: &[&Connection],
    nodes: &BTreeMap<NodeId, Resolved<'_>>,
) -> Result<(Inlets, Vec<EventCable>), CoreError> {
    let mut sources: Inlets = BTreeMap::new();
    let mut event_cables: Vec<EventCable> = Vec::new();
    for connection in connections {
        match source_slot(connection, nodes)? {
            Carried::Signal { slot, inlet } => match sources.entry((connection.to, inlet)) {
                Entry::Vacant(entry) => drop(entry.insert((slot, Vec::new()))),
                Entry::Occupied(mut entry) => entry.get_mut().1.push(slot),
            },
            Carried::Events { outlet, inlet } => {
                event_cables.push((connection.from, outlet, connection.to, inlet));
            }
        }
    }
    Ok((sources, event_cables))
}

/// The sources of each output channel of `outputs`, (box id, instance index, inlet count)
/// sorted by box id, as (instance index, inlet): each output box gives its inlets 0, 1, … in
/// order, so channel `c` is opened by the first box with a `c`-th inlet.
fn channels_of(outputs: &[(NodeId, usize, usize)]) -> Vec<Sources<(usize, usize)>> {
    let mut channels: Vec<Sources<(usize, usize)>> = Vec::new();
    for &(_, index, inlets) in outputs {
        for inlet in 0..inlets {
            match channels.get_mut(inlet) {
                Some((_, rest)) => rest.push((index, inlet)),
                None => channels.push(((index, inlet), Vec::new())),
            }
        }
    }
    channels
}

/// Each box type of `order`, in that order, for the delivery of events: none for a plan of no
/// event port, which then pays nothing for them. Every id of the order is a resolved box.
fn event_specs(order: &[NodeId], nodes: &BTreeMap<NodeId, Resolved<'_>>) -> Vec<Spec> {
    if !nodes.values().any(has_event_ports) {
        return Vec::new();
    }
    order
        .iter()
        .filter_map(|id| nodes.get(id))
        .map(|resolved| Spec::clone(resolved.params.spec()))
        .collect()
}

/// Whether the box `resolved` has an event port, which the delivery of events takes or sends
/// through.
fn has_event_ports(resolved: &Resolved<'_>) -> bool {
    let spec = resolved.params.spec();
    spec.inlets()
        .iter()
        .chain(spec.outlets())
        .any(|port| port.kind == PortKind::Event)
}

/// What a cable carries, as the plan reads it: a signal from a bus slot into a signal inlet's
/// block (its place among the box's signal inlets), or events into an event inlet (its port).
#[derive(Debug, Clone, Copy)]
enum Carried {
    /// A signal.
    Signal {
        /// The bus slot it reads.
        slot: usize,
        /// The block it feeds: its place among the box's signal inlets.
        inlet: usize,
    },
    /// Events.
    Events {
        /// The outlet they leave by.
        outlet: u16,
        /// The inlet they reach, a parameter's number after every inlet of its box.
        inlet: u16,
    },
}

/// Sorts boxes so that every box runs after the boxes feeding it (Kahn's algorithm,
/// O((N + E) log N)).
///
/// Deterministic: among the boxes ready to run, the smallest id always runs first.
/// Every cable joins two of `ids` (checked before by [`source_slot`]).
fn execution_order(
    ids: &BTreeSet<NodeId>,
    connections: &[&Connection],
) -> Result<Vec<NodeId>, CoreError> {
    // For each box, how many of its incoming cables come from boxes not placed yet.
    let mut waiting: BTreeMap<NodeId, usize> = ids.iter().map(|&id| (id, 0)).collect();
    let mut dependents: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
    for connection in connections {
        let count = waiting.entry(connection.to).or_default();
        *count = count.saturating_add(1);
        dependents
            .entry(connection.from)
            .or_default()
            .push(connection.to);
    }
    let mut ready: BTreeSet<NodeId> = waiting
        .iter()
        .filter(|&(_, &count)| count == 0)
        .map(|(&id, _)| id)
        .collect();
    let mut order = Vec::with_capacity(ids.len());
    // One box is placed per round, so `ids.len()` rounds always suffice: the bound is
    // the invariant, and it keeps a bug from looping forever.
    for _ in 0..ids.len() {
        let Some(id) = ready.pop_first() else {
            break;
        };
        order.push(id);
        for &next in dependents.get(&id).into_iter().flatten() {
            let count = waiting.entry(next).or_default();
            *count = count.saturating_sub(1);
            if *count == 0 {
                let _: bool = ready.insert(next);
            }
        }
    }
    if order.len() == ids.len() {
        Ok(order)
    } else {
        let placed: BTreeSet<NodeId> = order.into_iter().collect();
        Err(CoreError::Cycle(ids.difference(&placed).copied().collect()))
    }
}

impl<S: Sample, I: Dispatch<S, N>, const N: usize> Plan<S, I, N> {
    /// Validates `patch` against `registry` and builds its execution plan, computing in
    /// `S`.
    ///
    /// The plan runs in `mode` (decision 20): a live plan holds live-capable boxes only. Its
    /// events are delivered as [`Delivery::default`] sets, judged against
    /// [`EventBudget::COMMON`], as [`Plan::build_with`] does with them.
    ///
    /// # Errors
    ///
    /// Returns a [`CoreError`] describing the first problem found: unknown box type or
    /// parameter, out-of-range parameter, invalid connection (a cable of events into a
    /// parameter numbered past a `u16` among them, [`CoreError::InletPastLimit`]) or cycle,
    /// an offline-only box
    /// in a live plan ([`CoreError::OfflineOnly`]), a box its instance type cannot create
    /// ([`CoreError::Unbuilt`]), or memory for the delivery of events its target refuses
    /// ([`CoreError::EventMemoryRefused`]). A delivery past the host's budget is no error: the
    /// plan loads with a warning ([`crate::EventReport::past_budget`]).
    ///
    /// Compiles for an engine block `N` of 1 to [`crate::MAX_ENGINE_BLOCK`] frames only
    /// (decision 2), neither 0 nor one more:
    ///
    /// ```compile_fail,E0080
    /// use audio_core::{Binary64, ExecutionMode, BoxInstance, Patch, Plan, SampleRate};
    /// let empty = Patch::new(vec![], vec![]).expect("an empty patch");
    /// let rate = SampleRate::new(48_000).expect("a valid rate");
    /// type Virtual = Box<dyn BoxInstance<Binary64, 0>>;
    /// let _ = Plan::<Binary64, Virtual, 0>::build(&empty, &[], rate, ExecutionMode::Offline);
    /// ```
    ///
    /// ```compile_fail,E0080
    /// use audio_core::{Binary64, ExecutionMode, BoxInstance, Patch, Plan, SampleRate};
    /// let empty = Patch::new(vec![], vec![]).expect("an empty patch");
    /// let rate = SampleRate::new(48_000).expect("a valid rate");
    /// type Virtual = Box<dyn BoxInstance<Binary64, 1_048_577>>;
    /// let _ = Plan::<Binary64, Virtual, 1_048_577>::build(&empty, &[], rate, ExecutionMode::Offline);
    /// ```
    pub fn build(
        patch: &Patch,
        registry: &[Spec],
        rate: SampleRate,
        mode: ExecutionMode,
    ) -> Result<Self, CoreError> {
        Self::build_with(
            patch,
            registry,
            rate,
            mode,
            Delivery::default(),
            EventBudget::COMMON,
        )
    }

    /// Builds the plan as [`Plan::build`] does, delivering its events as `delivery` sets: a
    /// frame's capacity of box events, what happens past it, and the longest deferral
    /// (`spec/engine-design.md`, decision 4); the host's `budget` judges what the delivery
    /// needs, a plan past it loading with a warning ([`crate::EventReport::past_budget`]),
    /// never another render.
    ///
    /// # Errors
    ///
    /// As [`Plan::build`]: the delivery is within its ranges by its type ([`Delivery::of`]).
    pub fn build_with(
        patch: &Patch,
        registry: &[Spec],
        rate: SampleRate,
        mode: ExecutionMode,
        delivery: Delivery,
        budget: EventBudget,
    ) -> Result<Self, CoreError> {
        Self::build_granting(patch, registry, rate, mode, (delivery, budget), &mut || {
            Ok(())
        })
    }

    /// Builds the plan as [`Plan::build_with`] does, `grant` standing before each of its
    /// delivery's reservations: [`Plan::build_with`] grants every one, and a test refuses
    /// any, through the path that ships.
    ///
    /// # Errors
    ///
    /// As [`Plan::build`], a reservation `grant` refuses told as the allocator's refusal
    /// ([`CoreError::EventMemoryRefused`]).
    pub(crate) fn build_granting(
        patch: &Patch,
        registry: &[Spec],
        rate: SampleRate,
        mode: ExecutionMode,
        (delivery, budget): (Delivery, EventBudget),
        grant: &mut crate::delivery::Grant<'_>,
    ) -> Result<Self, CoreError> {
        crate::block::engine_block::<N>();
        let mut nodes = BTreeMap::new();
        let mut bus_len = 0_usize;
        for node in patch.nodes() {
            let resolved = resolve(node, registry, bus_len)?;
            bus_len = bus_len.saturating_add(resolved.params.spec().signal_outlets());
            // Ids are unique in a `Patch`: nothing is replaced.
            drop(nodes.insert(node.id, resolved));
        }
        let connections: Vec<&Connection> = patch.connections().collect();
        let (mut sources, event_cables) = routed(&connections, &nodes)?;
        let ids: BTreeSet<NodeId> = nodes.keys().copied().collect();
        let order = execution_order(&ids, &connections)?;

        // The output boxes (boxes with `AudioOutput`), as (box id, instance index, inlet
        // count).
        let mut outputs: Vec<(NodeId, usize, usize)> = Vec::new();
        let mut instances: Vec<Running<S, I, N>> = Vec::with_capacity(order.len());
        let specs = event_specs(&order, &nodes);
        // Every id of the order is a resolved box: `remove` always finds it.
        for resolved in order.iter().filter_map(|id| nodes.remove(id)) {
            let id = resolved.node.id;
            let inlets = resolved.params.spec().signal_inlets();
            if resolved
                .params
                .spec()
                .capabilities()
                .contains(&Capability::AudioOutput)
            {
                outputs.push((id, instances.len(), inlets));
            }
            let spec = resolved.params.spec();
            if !spec.mode().runs_in(mode) {
                return Err(CoreError::OfflineOnly {
                    node: id,
                    kind: String::from(spec.name()),
                });
            }
            let created = I::create(rate, &resolved.params);
            created_or_unbuilt(created.is_some(), id, spec, N)?;
            // Created, as just checked: the push always runs. The option extended with rather
            // than a `match` or a `let ... else`, so that this generic function holds no
            // branch on it, which each instance type would have to take both ways to be
            // covered per instantiation (#24 step 87): the refusal is the branch of
            // `created_or_unbuilt`, which is not generic, proven once for every instance type.
            // Its mapping runs once, so that it takes the box's values, never a copy.
            let outlets = resolved.params.spec().signal_outlets();
            instances.extend(created.map(|object| {
                Running {
                    node: id,
                    object,
                    inputs: vec![S::ZERO; inlets.saturating_mul(N)],
                    feeds: (0..inlets)
                        .filter_map(|inlet| {
                            sources
                                .remove(&(id, inlet))
                                .map(|sources| (inlet, Feed::new(sources)))
                        })
                        .collect(),
                    first_slot: resolved.first_slot,
                    outlets,
                    drive: Drive::of(resolved.params),
                }
            }));
        }
        // By box id (like buses, decision 6): the order a channel sums the output boxes in,
        // whatever the cables that set the execution order.
        outputs.sort_unstable_by_key(|&(id, _, _)| id);
        // The sources of each channel, in order, as (instance index, inlet): a channel is
        // opened by its first source, so it has one, and there are as many as the widest
        // output box has inlets (each output box gives its inlets 0, 1, … in order, so
        // channel `c` is the `c`-th opened).
        let channels = channels_of(&outputs);
        // A channel is a sum when it reads several output boxes, or one output box inlet fed
        // by several cables; one cable, or none (silence), is not.
        let channel_sums = channels
            .iter()
            .map(|((index, inlet), rest)| {
                !rest.is_empty()
                    || instances.get(*index).is_some_and(|instance| {
                        instance
                            .feeds
                            .iter()
                            .any(|(fed, feed)| fed == inlet && !matches!(feed, Feed::Single(_)))
                    })
            })
            .collect();
        let scratch = instances
            .iter()
            .filter_map(|instance| instance.drive.as_ref())
            .map(|drive| drive.values().spec())
            .max_by_key(|spec| spec.params().len())
            .map(|spec| DrivenValues::scratch(spec, spec.params().len()));
        let events = delivery_of(
            &specs,
            &order,
            &event_cables,
            (delivery, budget),
            (rate.hz(), N),
            grant,
        )?;
        Ok(Self {
            instances,
            bus: vec![S::ZERO; bus_len.saturating_mul(N)],
            channel_feeds: channels.into_iter().map(Feed::new).collect(),
            channel_sums,
            lanes: Lanes::new(),
            rate,
            frame: 0,
            quantum: patch.quantum(),
            late: 0,
            unrouted: 0,
            scratch,
            events,
        })
    }

    /// Number of engine output channels: the largest inlet count among the boxes with
    /// [`Capability::AudioOutput`], or zero when there is none.
    #[must_use]
    pub const fn channels(&self) -> usize {
        self.channel_feeds.len()
    }

    /// Whether output channel `channel` can hold a subnormal sample in the plan's
    /// precision, decided when the plan is built: `true` when it is a sum, of several output
    /// boxes or of several cables into the output box inlet it reads, which the plan does
    /// not flush (decision 11 of `spec/engine-design.md`); `false` when it reads one box
    /// output through one cable, flushed by its box (the box law that no box outputs a
    /// subnormal), or silence, and for a channel beyond [`Plan::channels`], which is
    /// silence. Delivery flushes a channel only where this is `true`, or where it rounds
    /// to binary32 ([`crate::host::Delivered`]): skipping the flush elsewhere changes no
    /// bit.
    #[must_use]
    pub fn channel_is_sum(&self, channel: usize) -> bool {
        self.channel_sums.get(channel).copied().unwrap_or(false)
    }

    /// Flushes, in place, the channels of `out` that are sums ([`Plan::channel_is_sum`]):
    /// a block [`Plan::process`] wrote, given to a host in the plan's own precision
    /// without a copy, as [`crate::host::Delivered::deliver`] gives each of its samples (a
    /// subnormal becomes a zero of its sign, decision 11 of `spec/engine-design.md`); the
    /// other channels are left as they are, where the flush would change no bit. A block
    /// beyond the plan's channels is silence, left as it is.
    pub fn flush_sums(&self, out: &mut [Block<S, N>]) {
        for (channel, block) in out.iter_mut().enumerate() {
            if self.channel_is_sum(channel) {
                for sample in block.iter_mut() {
                    *sample = sample.flush();
                }
            }
        }
    }

    /// The parameter `name` of the box `node`, to be set by a [`Change`]: none when the plan
    /// has no such box, or its box type no such parameter. Made outside the audio thread, so
    /// that applying a change looks nothing up.
    #[must_use]
    pub fn param(&self, node: NodeId, name: &str) -> Option<ParamRef> {
        self.instances
            .iter()
            .enumerate()
            .find(|(_, instance)| instance.node == node)
            .and_then(|(instance, running)| {
                running
                    .drive
                    .as_ref()?
                    .values()
                    .spec()
                    .params()
                    .iter()
                    .position(|param| param.name() == name)
                    .map(|param| ParamRef {
                        node,
                        instance,
                        param,
                    })
            })
    }

    /// The absolute frame of the next block's first frame: the frames rendered since the
    /// plan was built.
    #[must_use]
    pub const fn frame(&self) -> u64 {
        self.frame
    }

    /// How many changes were applied after the frame they act at on its patch's grid
    /// ([`EventQuantum::acting`]), each at the first frame still to be processed (decision 4
    /// of `spec/engine-design.md`, "Late events"): a change stamped before a block but acting
    /// within it or later is delayed, not late. Each change is counted by its own frame on the
    /// grid, even one applied at a later change's frame; the host events delivered late are
    /// counted by another rule, the running maximum ([`EventReport::late`]).
    #[must_use]
    pub const fn late(&self) -> u64 {
        self.late
    }

    /// The boxes in execution order.
    pub fn execution_order(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.instances.iter().map(|instance| instance.node)
    }

    /// Runs every box once, then writes one block per output channel into `out`.
    ///
    /// Channels beyond `out.len()` are dropped; extra blocks in `out` receive silence.
    /// The cables into an inlet, and the output boxes on a channel, are summed by the
    /// reduction order of decision 28 of `spec/engine-design.md` (cables in their canonical
    /// order, output boxes by box id): a single one passes its samples bit for
    /// bit (`-0.0` and NaN payloads included).
    /// Does not use the heap. The samples are written as the boxes computed them: never
    /// clipped to ±1, scaled or sanitized, so that every target renders the same bits. The
    /// output stage (non-finite samples replaced, the limiter) comes after the plan:
    /// [`crate::OutputStage`], which the renderer and the engine run on what it wrote
    /// (`spec/engine-design.md`, decision 12).
    ///
    /// The ramps under way go on, as [`Plan::process_changes`] given no change.
    pub fn process(&mut self, out: &mut [Block<S, N>]) {
        self.render(out, &[], &[]);
    }

    /// Runs every box once, as [`Plan::process`] does, applying the leading changes of
    /// `changes` acting before the block's end, each at the frame it acts at on its patch's
    /// grid ([`Patch::quantum`], [`EventQuantum::acting`]: its own frame, by default), and
    /// returns how many it took: the caller keeps the rest for a later block (its pending
    /// queue, sorted by frame, decision 19 of `spec/engine-design.md`). A change acting before
    /// the block's first frame is applied at it and counted late ([`Plan::late`]); one
    /// acting before a change of its own parameter given earlier, at that change's frame,
    /// a change of another parameter never moving it; several of one parameter
    /// at one frame, in the order given, the last finite one winning (one that is not finite
    /// is ignored). A change of a parameter no box of the plan has at its place
    /// ([`Plan::param`] of another plan) is taken and changes nothing.
    ///
    /// A box whose values hold through the block renders it by its steady body
    /// ([`crate::Object::process`]), given its last values first after a driven block; a box
    /// with a change in the block or a ramp running renders it by its driven body
    /// ([`crate::BoxInstance::run_driven`]), or, when every value it is driven by then holds
    /// through the block (a change at its first frame without a ramp), is given them and
    /// renders it by its steady body, which the driven laws make equal. Does not use the
    /// heap.
    pub fn process_changes(&mut self, out: &mut [Block<S, N>], changes: &[Change]) -> usize {
        let end = frame_after(self.frame, N);
        // The first change acting at the end or later, rather than counting the leading ones
        // (`take_while`): the same index, in fewer instructions per block, for a slightly
        // larger module (`spec/benchmarks.md`, "The changes of a block found by their first after it").
        let taken = changes
            .iter()
            .position(|change| self.quantum.acting(change.frame) >= end)
            .unwrap_or(changes.len());
        let changes = changes.get(..taken).unwrap_or_default();
        self.render(out, changes, &[]);
        taken
    }

    /// Runs every box once, as [`Plan::process_changes`] does with `changes`, delivering the
    /// leading host events of `events` acting before the block's end, and returns how many of each
    /// it took ([`Taken`]): the caller keeps the rest for a later block. A host event acting before
    /// one given earlier acts at the latest frame of those given before it, one running maximum
    /// over the whole list, where a change follows only its own parameter's, so that an unsorted
    /// list is delivered in the order given, and what follows an event past the block's end waits
    /// with it.
    ///
    /// A host event reaches an event inlet of a box at the frame it acts at on its patch's grid, as
    /// a change does, the host's events of a frame first among those that arise at it, after the
    /// events deferred into it, in the order given; one acting before the block's first frame is
    /// delivered at it and counted late; one to a box or an inlet that takes no event is refused
    /// and counted ([`Plan::event_report`]), and so is one to an inlet that took one at its frame
    /// or a later one: an event inlet takes at most one host event per frame, the same at every
    /// engine block, until the control boundary bounds the host's events (#12 step 17). Every box
    /// event is delivered in decision 4's order through each box's queue, a frame admitting at most
    /// its capacity (decisions 4 and 19). Does not use the heap.
    pub fn process_with(
        &mut self,
        out: &mut [Block<S, N>],
        changes: &[Change],
        events: &[HostEvent],
    ) -> Taken {
        let end = frame_after(self.frame, N);
        let taken = changes
            .iter()
            .position(|change| self.quantum.acting(change.frame) >= end)
            .unwrap_or(changes.len());
        // As the changes are split above (`process_changes`, whose split this repeats, held
        // equal by `takes_and_renders_the_same_changes_with_host_events_or_without`): the
        // first host event acting at the end or later. What follows it acts at its frame or
        // later (the delivery's running maximum), so it waits with it.
        let given = events
            .iter()
            .position(|event| self.quantum.acting(event.frame) >= end)
            .unwrap_or(events.len());
        self.render(
            out,
            changes.get(..taken).unwrap_or_default(),
            events.get(..given).unwrap_or_default(),
        );
        if self.events.is_none() {
            // No box takes an event: each taken is refused, counted as a delivery counts one
            // to an inlet that takes none.
            self.unrouted = self
                .unrouted
                .saturating_add(u64::try_from(given).unwrap_or(u64::MAX));
        }
        Taken {
            changes: taken,
            events: given,
        }
    }

    /// The bytes the plan's delivery of events reserves, counted at the largest size each of
    /// its items takes on any target, so the same on every target: 0 for a plan without
    /// events. They are its buffers', equal to what the heap keeps for them on a 64-bit target
    /// and at most that on a 32-bit one; the per-box tables of the plan's structure are apart.
    #[must_use]
    pub fn event_bytes(&self) -> u64 {
        self.events
            .as_ref()
            .map_or(0, |events| events.flow.reserved)
    }

    /// What the delivery of events counted since the plan was built, with the capacity it runs
    /// at and the patch's worst case: for a plan without events, all zero but the host events
    /// it refused, every one it took.
    #[must_use]
    pub fn event_report(&self) -> EventReport {
        self.events.as_ref().map_or_else(
            || EventReport {
                refused: self.unrouted,
                ..EventReport::default()
            },
            |events| events.flow.report,
        )
    }

    /// Renders the next block applying `changes` and delivering `events`, every one acting
    /// before its end.
    fn render(&mut self, out: &mut [Block<S, N>], changes: &[Change], events: &[HostEvent]) {
        let start = self.frame;
        // A call every plan makes, events or not, the opening in its closure: a generic
        // function's lines count by its best instantiation (#24 step 87).
        self.events
            .iter_mut()
            .for_each(|delivery| delivery.open((start, self.quantum), events));
        for change in changes {
            if self.quantum.acting(change.frame) < start {
                self.late = self.late.saturating_add(1);
            }
            for instance in Option::into_iter(self.instances.get_mut(change.param.instance)) {
                if instance.node == change.param.node {
                    for drive in Option::into_iter(instance.drive.as_mut()) {
                        drive.touch(change.param.param);
                    }
                }
            }
        }
        for (index, instance) in self.instances.iter_mut().enumerate() {
            let bus: &[Block<S, N>] = self.bus.as_chunks::<N>().0;
            let inputs = instance.inputs.as_chunks_mut::<N>().0;
            for (inlet, feed) in &instance.feeds {
                // Every fed inlet exists, and every slot is below the bus length
                // (`source_slot`): each is found. Unreachable, and reviewed: a missing
                // inlet would keep its last block, as `Feed::write` says of its sources.
                for input in inputs.iter_mut().skip(*inlet).take(1) {
                    feed.write(input, &mut self.lanes, |slot| bus.get(slot));
                }
            }
            // The box's slots are in the bus (`build` gives every box its outlets' slots,
            // boxes in id order, and sizes the bus for all of them): they are always found,
            // so the box always runs. Unreachable, and reviewed: a plan built without them
            // would skip the box, leaving its slots as the last block left them.
            for slots in Option::into_iter(
                self.bus
                    .as_chunks_mut::<N>()
                    .0
                    .get_mut(instance.first_slot..)
                    .and_then(|rest| rest.get_mut(..instance.outlets)),
            ) {
                let given = instance.inputs.as_chunks::<N>().0;
                // A box that takes or sends events runs its event bodies, through the
                // delivery, which gathers no other: that one runs its own bodies, paying one
                // lookup of its place in a plan with a delivery, and nothing in one without.
                let gathered = gathered(self.events.as_mut(), index, start, N);
                let params = params_of(gathered.as_ref());
                let Some(drive) = instance.drive.as_mut() else {
                    // A box without parameters: its steady body, unchecked.
                    processed(gathered, start, &mut instance.object, given, slots);
                    continue;
                };
                drive.touch_by(params);
                // A box with a change or a ramp has a parameter: the plan holds a scratch.
                let driven = match self.scratch.as_mut() {
                    Some(scratch) if !drive.holds() => {
                        let blocks = scratch.lend(drive.values().spec());
                        let node = (instance.node, index);
                        let set = (changes, params);
                        if drive.fill(blocks, set, node, (start, self.quantum), self.rate) {
                            None
                        } else {
                            Some(scratch)
                        }
                    }
                    _ => None,
                };
                if let Some(scratch) = driven {
                    // Values of the box's own type, as many as its parameters: taken.
                    driven_by(
                        gathered,
                        start,
                        &mut instance.object,
                        (given, slots),
                        scratch,
                    );
                } else {
                    for values in Option::into_iter(drive.untold()) {
                        // Values of the box's own type: taken (held by
                        // `plan::param_tests::hands_each_box_only_values_it_takes_at_every_rate`).
                        let _taken: bool = instance.object.receive(values);
                    }
                    processed(gathered, start, &mut instance.object, given, slots);
                }
            }
        }
        self.frame = frame_after(start, N);
        let mut feeds = self.channel_feeds.iter();
        for channel in out.iter_mut() {
            match feeds.next() {
                // Every source is an instance and one of its inlets (`build`): each is read.
                Some(feed) => {
                    feed.write(channel, &mut self.lanes, |(index, inlet)| {
                        self.instances
                            .get(index)
                            .and_then(|instance| instance.inputs.as_chunks::<N>().0.get(inlet))
                    });
                }
                // A channel beyond `channels` has no source: silence.
                None => channel.fill(S::ZERO),
            }
        }
    }
}

/// The box at `index` in execution order gathered for the block of `frames` frames from
/// `start` through `delivery` when it takes or sends events ([`Events::gather_block`]), which
/// alone runs it through the delivery, else none. Not generic, so that its coverage is the
/// event tests' (#24 step 87). Inlined into the block, where its test of `delivery` is the
/// one the block makes.
#[inline]
fn gathered(
    delivery: Option<&mut Events>,
    index: usize,
    start: u64,
    frames: usize,
) -> Option<Gathered<'_>> {
    delivery.and_then(|queue| queue.gather_block(index, start, frames))
}

/// The events into the parameters of the box `gathered`, none for a box not gathered. Not
/// generic, as [`gathered`].
#[inline]
fn params_of<'events>(gathered: Option<&'events Gathered<'_>>) -> &'events [ParamEvent] {
    gathered.map_or(&[], Gathered::params)
}

/// Runs `object` for the block from `start`: through the delivery by its event body when it
/// was `gathered`, it alone, else by its own body. Inlined into the block, which it changes
/// in nothing, and a function of its own so that its coverage is the event tests' (#24 step
/// 87).
#[inline]
fn processed<S: Sample, I: Dispatch<S, N>, const N: usize>(
    gathered: Option<Gathered<'_>>,
    start: u64,
    object: &mut I,
    given: &[Block<S, N>],
    slots: &mut [Block<S, N>],
) {
    match gathered {
        Some(gathered) => gathered.process(start, object, given, slots),
        None => object.process(given, slots),
    }
}

/// Runs `object` as [`processed`] does, by its driven bodies with `values`.
#[inline]
fn driven_by<S: Sample, I: Dispatch<S, N>, const N: usize>(
    gathered: Option<Gathered<'_>>,
    start: u64,
    object: &mut I,
    (given, slots): (&[Block<S, N>], &mut [Block<S, N>]),
    values: &DrivenValues<N>,
) {
    match gathered {
        Some(gathered) => gathered.run_driven(start, object, given, slots, values),
        None => {
            // Values of the box's own type, as many as its parameters: taken (held by
            // `plan::param_tests::hands_each_box_only_values_it_takes_at_every_rate`).
            let _taken: bool = object.run_driven(given, slots, values);
        }
    }
}

/// The absolute frame `frames` frames after `frame`, the last one at most.
fn frame_after(frame: u64, frames: usize) -> u64 {
    u64::try_from(frames).map_or(u64::MAX, |frames| frame.saturating_add(frames))
}

/// Refuses a box its plan's instance type did not create (`created` false) in blocks of
/// `frames` frames: once for every instance type, so that the refusal is proven once.
///
/// Inlined into every plan's build, where a call cost 20 instructions more per box loaded
/// (`spec/benchmarks.md`, "The refusal of an uncreated box inlined"); its coverage stays
/// its own, being no generic function.
#[inline]
fn created_or_unbuilt(
    created: bool,
    node: NodeId,
    spec: &ObjectSpec,
    frames: usize,
) -> Result<(), CoreError> {
    if created {
        Ok(())
    } else {
        Err(CoreError::Unbuilt {
            node,
            kind: String::from(spec.name()),
            frames,
        })
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "plan_change_tests.rs"]
mod change_tests;

#[cfg(test)]
#[path = "plan_event_tests.rs"]
mod event_tests;

#[cfg(test)]
#[path = "plan_param_tests.rs"]
mod param_tests;
