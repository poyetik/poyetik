//! The delivery of events in a plan: each box's queue of the events it receives in a block,
//! ordered by frame then by their path in the depth-first cascade, each frame admitting at most
//! its capacity of box events (`spec/engine-design.md`, decisions 4 and 19, "Event cascades").
//!
//! A box runs over its whole block, so the events it receives are known whole when it runs:
//! they come from the host and from earlier boxes, the graph being forward-only. Its queue is
//! sorted by frame, then by the number of times an event was deferred (more first), then by
//! its path, which this module keeps in an arena whose entries name their cause, so that no
//! key copies its path. A frame counts the box events it delivers box by box in execution
//! order, then in cascade order within a box; past its capacity, an event is deferred to the
//! next frame, delivered first there, or dropped, as the patch says; the events deferred at
//! once past the capacity times the maximum deferral, and an event deferred longer than it,
//! are dropped as an overload. Everything is preallocated when the plan is built, and every
//! overflow is counted, never allocated around.

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

use alloc::collections::TryReserveError;
use alloc::vec::Vec;
use core::cmp::Ordering;

use crate::drive::ParamEvent;
use crate::host::Raw as _;
use crate::{
    Arrival, Binary64, Block, BoxInstance, Cause, DrivenValues, EventQuantum, Object, Sample, Sent,
};

/// The size of one queued event, in bytes, by which a ceiling of memory per frame gives a
/// capacity (decision 4).
///
/// A constant rather than the size of the type, so that the capacity is the same on every
/// target, whatever its pointer width.
pub const QUEUED_EVENT_BYTES: u32 = 32;

/// The default ceiling of memory per frame of the automatic capacity, in bytes (decision 4).
pub const DEFAULT_CEILING_BYTES: u32 = 32 * 1024;

/// The default maximum deferral, in microseconds (decision 4): a design margin below the
/// jitter found to degrade musicians' ratings and timing.
pub const DEFAULT_MAXIMUM_DEFERRAL_MICROSECONDS: u32 = 1_000;

/// The bytes of the common event-memory budget, a host's default ([`EventBudget::COMMON`]).
///
/// A quarter of the 4 GiB a 32-bit WebAssembly memory can address, so that a delivery within
/// it never takes the whole of a module's memory. Whether a patch is past it is the same on
/// every target and at every engine block the patcher offers, for its rate; within it, the
/// target's allocator may still refuse the delivery ([`crate::CoreError::EventMemoryRefused`]),
/// which depends on the machine. Provisional (decision 4, decided 2026-12-15 and 2026-12-17),
/// settled by #24 step 320.
pub const DEFAULT_EVENT_BYTES: u64 = 1 << 30;

/// The largest engine block the patcher and the web engine offer ([`crate::ENGINE_BLOCKS`]),
/// which a delivery's need is judged at when its own block is smaller (decision 2), so that a
/// host's choice among them never changes whether a patch is past its budget.
const LARGEST_OFFERED: usize = match crate::ENGINE_BLOCKS.last() {
    Some(&largest) => largest,
    None => 1,
};

/// What a host lets a plan's delivery of events need before the plan warns of it (decision 4).
///
/// A setting of the host, never of the patch, read by no capacity and no room, so that no
/// budget changes a bit of a render. A delivery past it loads, its warning in the plan's report
/// ([`EventReport::past_budget`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventBudget {
    /// Its bytes.
    bytes: u64,
}

impl EventBudget {
    /// The common budget, [`DEFAULT_EVENT_BYTES`], every host's default.
    pub const COMMON: Self = Self {
        bytes: DEFAULT_EVENT_BYTES,
    };

    /// A budget of `bytes`, any number a host or its user sets: 0 warns of every delivery.
    #[must_use]
    pub const fn of(bytes: u64) -> Self {
        Self { bytes }
    }

    /// Its bytes.
    #[must_use]
    pub const fn bytes(self) -> u64 {
        self.bytes
    }
}

impl Default for EventBudget {
    fn default() -> Self {
        Self::COMMON
    }
}

/// A delivery past its host's budget, as a plan's report keeps it
/// ([`EventReport::past_budget`]): a warning, the plan loading and rendering as it would
/// within any budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct PastBudget {
    /// The bytes the delivery needs at [`PastBudget::block`], counted at the largest size
    /// each of its items takes on any target, so the same on every target.
    pub need: u64,
    /// The budget's bytes.
    pub budget: u64,
    /// The engine block the need is judged at, in frames: the plan's own, or the largest the
    /// patcher and the web engine offer when that is larger, so that a host's choice of block
    /// among them never changes the warning.
    pub block: u32,
}

/// The largest capacity a frame may be set to, in box events (decision 4, decided
/// 2026-12-15): the largest [`EventCapacity::Fixed`]'s `u16` holds, so that no larger one can
/// be written.
///
/// An estimate, to check, settled by #24 step 320: within it, a delivery may still be past the
/// host's budget, and loads with its warning.
pub const MAX_FIXED_CAPACITY: u32 = 65_535;

/// The largest ceiling of the automatic capacity, in bytes (decision 4).
///
/// The largest whose capacity, the ceiling divided by [`QUEUED_EVENT_BYTES`] and rounded down, is
/// within [`MAX_FIXED_CAPACITY`], so that a frame's capacity has one range however it is set;
/// [`Delivery::of`] refuses a ceiling past it ([`crate::CoreError::CeilingPastLimit`]).
pub const MAX_CEILING_BYTES: u32 = MAX_FIXED_CAPACITY
    .saturating_add(1)
    .saturating_mul(QUEUED_EVENT_BYTES)
    .saturating_sub(1);

/// The longest an event may be deferred, in microseconds (decision 4, decided 2026-12-15):
/// [`Delivery::of`] refuses a delivery deferring longer
/// ([`crate::CoreError::DeferralPastLimit`]).
///
/// An estimate, to check, settled by #24 step 320: within it, a delivery may still be past the
/// host's budget, and loads with its warning.
pub const MAX_DEFERRAL_MICROSECONDS: u32 = 1_000_000;

/// How a frame's capacity of box events is set (decision 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EventCapacity {
    /// The patch's worst case, capped by a ceiling of memory per frame, in bytes.
    Auto {
        /// The ceiling, in bytes: the capacity is at most it divided by
        /// [`QUEUED_EVENT_BYTES`], rounded down; [`Delivery::of`] refuses one past
        /// [`MAX_CEILING_BYTES`].
        ceiling: u32,
    },
    /// A capacity the user sets, never changed by the engine: at most
    /// [`MAX_FIXED_CAPACITY`], the largest its type holds, so that no larger one can be
    /// written.
    ///
    /// ```compile_fail,E0308
    /// let most: u32 = 65_536;
    /// let _capacity = audio_core::EventCapacity::Fixed(most);
    /// ```
    Fixed(u16),
}

/// What happens to a box event past its frame's capacity (decision 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EventOverflow {
    /// Deferred to the next frame, delivered first there.
    Defer,
    /// Dropped.
    Drop,
}

/// How a plan delivers its events: a frame's capacity, its overflow, and the longest an event
/// may be deferred (decision 4).
///
/// Each setting is within its range, checked where the delivery is made ([`Delivery::of`]),
/// so that a plan reads it without checking it again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delivery {
    /// A frame's capacity of box events.
    capacity: EventCapacity,
    /// What happens past it.
    overflow: EventOverflow,
    /// The longest an event may be deferred, in microseconds, as frames rounded up at the
    /// plan's rate: at most [`MAX_DEFERRAL_MICROSECONDS`].
    maximum_deferral: u32,
}

impl Default for Delivery {
    /// The patch's worst case capped at [`DEFAULT_CEILING_BYTES`], deferring, at most
    /// [`DEFAULT_MAXIMUM_DEFERRAL_MICROSECONDS`].
    fn default() -> Self {
        Self {
            capacity: EventCapacity::Auto {
                ceiling: DEFAULT_CEILING_BYTES,
            },
            overflow: EventOverflow::Defer,
            maximum_deferral: DEFAULT_MAXIMUM_DEFERRAL_MICROSECONDS,
        }
    }
}

impl Delivery {
    /// The delivery of capacity `capacity`, overflow `overflow` and longest deferral
    /// `maximum_deferral`, in microseconds, each within its range.
    ///
    /// # Errors
    ///
    /// [`crate::CoreError::CeilingPastLimit`] for an automatic capacity's ceiling past
    /// [`MAX_CEILING_BYTES`], then [`crate::CoreError::DeferralPastLimit`] for a deferral
    /// past [`MAX_DEFERRAL_MICROSECONDS`]; a fixed capacity is within its range by its type.
    pub const fn of(
        capacity: EventCapacity,
        overflow: EventOverflow,
        maximum_deferral: u32,
    ) -> Result<Self, crate::CoreError> {
        match capacity {
            EventCapacity::Auto { ceiling } if ceiling > MAX_CEILING_BYTES => {
                return Err(crate::CoreError::CeilingPastLimit(ceiling));
            }
            EventCapacity::Auto { .. } | EventCapacity::Fixed(_) => {}
        }
        if maximum_deferral > MAX_DEFERRAL_MICROSECONDS {
            return Err(crate::CoreError::DeferralPastLimit(maximum_deferral));
        }
        Ok(Self {
            capacity,
            overflow,
            maximum_deferral,
        })
    }

    /// A frame's capacity of box events.
    #[must_use]
    pub const fn capacity(self) -> EventCapacity {
        self.capacity
    }

    /// What happens to a box event past its frame's capacity.
    #[must_use]
    pub const fn overflow(self) -> EventOverflow {
        self.overflow
    }

    /// The longest an event may be deferred, in microseconds, at most
    /// [`MAX_DEFERRAL_MICROSECONDS`].
    #[must_use]
    pub const fn maximum_deferral(self) -> u32 {
        self.maximum_deferral
    }

    /// The capacity of a frame for a patch of worst case `worst`.
    #[must_use]
    pub(crate) fn capacity_for(self, worst: u64) -> u32 {
        match self.capacity {
            EventCapacity::Auto { ceiling } => {
                let most = ceiling.checked_div(QUEUED_EVENT_BYTES).unwrap_or(0);
                u32::try_from(worst).map_or(most, |worst| worst.min(most))
            }
            EventCapacity::Fixed(capacity) => u32::from(capacity),
        }
    }

    /// The longest an event may be deferred, in frames at `hz`, rounded up.
    #[must_use]
    pub(crate) fn deferral_frames(self, hz: u32) -> u64 {
        u64::from(self.maximum_deferral)
            .saturating_mul(u64::from(hz))
            .div_ceil(1_000_000)
    }
}

/// What a plan's delivery counted since it was built: what it deferred, dropped, refused, and
/// the capacity it runs at against the patch's worst case (decision 4, "Reported, never silent").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct EventReport {
    /// A frame's capacity of box events.
    pub capacity: u32,
    /// The patch's worst case of box events at a frame: past the capacity, events may be
    /// deferred or dropped, which a load warns of.
    pub worst_case: u64,
    /// The box events deferred to a later frame, each time it was.
    pub deferred: u64,
    /// The box events dropped past a frame's capacity.
    pub dropped: u64,
    /// The events dropped as an overload: deferred past the maximum deferral, past the
    /// capacity times it from a frame, or past the room the plan reserved, a box's sends
    /// included ([`crate::SendError::NoRoom`]).
    ///
    /// Counted one per event lost where it is lost: an event past the deferral or the backlog,
    /// a host event past the room, a send the outbox lost for want of room (its cables not
    /// followed) and a send whose path has no room count one each; a send the pending room
    /// cannot hold counts one per cable it did not go down. Within what the boxes declare, the
    /// rooms never fill, and the count is of events past the deferral or the backlog.
    pub overloaded: u64,
    /// The host events refused: to a box or an inlet that takes no event, past one per event
    /// inlet per frame until the control boundary bounds the host's events (#12 step 17), the
    /// same at every engine block; one the quota accepts past the room a block reserves is an
    /// overload ([`EventReport::overloaded`]), an engine limit, never refused.
    pub refused: u64,
    /// The host events that act before the block that took them, delivered at its first
    /// frame. An event acts at its frame on the patch's grid ([`crate::EventQuantum::acting`]),
    /// or at the frame an event given before it in the same call acts at, when that is later
    /// (the running maximum, so that an unsorted list keeps the host's order): an event given
    /// after one acting within or past the block is never late, whatever its own frame, and
    /// one stamped before the block but acting within it is delayed, not late. So the count
    /// is the same at every engine block for the events given at once. One refused or
    /// overloaded is counted as such alone. The changes applied late are counted by another
    /// rule, each by its own frame on the grid ([`crate::Plan::late`]).
    pub late: u64,
    /// How many times a box was stopped for a block, sending an event its contract forbids:
    /// once per box and block, so that two boxes stopped in one block count two. A send lost
    /// for want of room stops nothing and counts as an overload instead.
    pub stopped: u64,
    /// The first stop since the plan was built, with its box and refusal: the later ones are
    /// counted in [`EventReport::stopped`] alone.
    pub first_stop: Option<FirstStop>,
    /// The delivery past its host's budget, when it is: a load-time warning, the same at every
    /// engine block the patcher offers, which changes nothing of what the plan renders.
    pub past_budget: Option<PastBudget>,
}

/// A box stopped for a block, as a plan's report keeps its first ([`EventReport::first_stop`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct FirstStop {
    /// The box stopped.
    pub node: crate::NodeId,
    /// The first frame of the block it was stopped in, counted from the plan's first.
    pub frame: u64,
    /// The send its contract refused, which stopped it.
    pub refusal: crate::Breach,
}

/// A step of an event's path in the cascade (decision 19): a root opens it, each event sent in
/// turn extends its cause's path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Step {
    /// A host event, by its place among the host's events of its frame.
    Host(u32),
    /// A box's own send, by the box's place in execution order and the own send's place
    /// among the box's own at its frame: after every host cascade of the frame.
    Own(u32, u32),
    /// An event sent for its cause, by the place of its send among its cause's and of its
    /// cable among its outlet's.
    Sent(u32, u32),
}

/// An entry of the arena: its step and its cause's entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Entry {
    /// Its cause's entry, none for a root.
    parent: Option<u32>,
    /// Its step.
    step: Step,
    /// Its depth: 0 for a root.
    depth: u32,
}

/// A buffer preallocated for a room set when the plan is built, which it stores: what it holds
/// never depends on its allocation, which may exceed what was asked (`Vec::with_capacity`), so
/// that an overload depends on the patch alone, on every target (decision 4).
#[derive(Debug)]
pub(crate) struct Bounded<T> {
    /// The items, in the order they were pushed.
    items: Vec<T>,
    /// How many it holds at most.
    room: usize,
}

impl<T> Bounded<T> {
    /// A buffer of room for `room` items.
    ///
    /// # Errors
    ///
    /// The allocator's refusal of the room.
    pub(crate) fn with_room(room: usize) -> Result<Self, TryReserveError> {
        Ok(Self {
            items: room_for(room)?,
            room,
        })
    }

    /// Whether it can take one more item.
    pub(crate) const fn has_room(&self) -> bool {
        self.items.len() < self.room
    }

    /// Pushes the item `make` makes, if it has room for one: `make` runs only then, so that
    /// what it takes (a path) is taken only for an item kept. Whether an item was pushed.
    pub(crate) fn push_with(&mut self, make: impl FnOnce() -> Option<T>) -> bool {
        if !self.has_room() {
            return false;
        }
        make().map(|item| self.items.push(item)).is_some()
    }

    /// Pushes `item` if it has room for one, and otherwise counts it into `overflow`, never
    /// growing past its room: whether it was pushed.
    pub(crate) fn push_or_count(&mut self, item: T, overflow: &mut u64) -> bool {
        if self.has_room() {
            self.items.push(item);
            true
        } else {
            *overflow = overflow.saturating_add(1);
            false
        }
    }

    /// Moves every item of `other` to its end, in order, as many as it has room for, counting
    /// each other into `overflow`; `other` is left empty, its room kept.
    pub(crate) fn append_from(&mut self, other: &mut Self, overflow: &mut u64) {
        for item in other.items.drain(..) {
            let _pushed: bool = self.push_or_count(item, overflow);
        }
    }

    /// Takes every item out, in order, keeping the room.
    pub(crate) fn drain(&mut self) -> alloc::vec::Drain<'_, T> {
        self.items.drain(..)
    }

    /// Forgets every item, keeping the room.
    pub(crate) fn clear(&mut self) {
        self.items.clear();
    }

    /// Its items, in order.
    pub(crate) fn as_slice(&self) -> &[T] {
        &self.items
    }

    /// How many items it holds.
    pub(crate) const fn len(&self) -> usize {
        self.items.len()
    }

    /// The item at `index`, if any.
    pub(crate) fn get(&self, index: usize) -> Option<&T> {
        self.items.get(index)
    }

    /// Keeps the items `keep` keeps, in order.
    pub(crate) fn retain(&mut self, keep: impl FnMut(&T) -> bool) {
        self.items.retain(keep);
    }
}

/// The paths of a block's events, preallocated: an entry per root and per event sent.
#[derive(Debug)]
pub(crate) struct Arena {
    /// The entries, in the order they were made.
    entries: Bounded<Entry>,
}

impl Arena {
    /// An arena of room for `room` entries.
    ///
    /// # Errors
    ///
    /// The allocator's refusal of the room.
    pub(crate) fn with_room(room: usize) -> Result<Self, TryReserveError> {
        Ok(Self {
            entries: Bounded::with_room(room)?,
        })
    }

    /// Forgets every entry, keeping the room.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    /// A new entry of `step` under `parent`, none when the arena is full.
    fn push(&mut self, parent: Option<u32>, step: Step) -> Option<u32> {
        let depth = parent
            .and_then(|parent| self.entry(parent))
            .map_or(0, |entry| entry.depth.saturating_add(1));
        let index = u32::try_from(self.entries.len()).ok()?;
        self.entries
            .push_with(|| {
                Some(Entry {
                    parent,
                    step,
                    depth,
                })
            })
            .then_some(index)
    }

    /// The entry `index`.
    fn entry(&self, index: u32) -> Option<Entry> {
        self.entries.get(usize::try_from(index).ok()?).copied()
    }

    /// A root for a host event, by its place.
    pub(crate) fn host(&mut self, place: u32) -> Option<u32> {
        self.push(None, Step::Host(place))
    }

    /// A root for a box's own send.
    pub(crate) fn own(&mut self, place: u32, own_place: u32) -> Option<u32> {
        self.push(None, Step::Own(place, own_place))
    }

    /// An event sent for `cause`, by its send's place and its cable's.
    pub(crate) fn sent(&mut self, cause: u32, send: u32, cable: u32) -> Option<u32> {
        self.push(Some(cause), Step::Sent(send, cable))
    }

    /// The entry `index`, every index the arena made being one of its entries: a lone root
    /// for any other, which no path the arena made reaches.
    fn at(&self, index: u32) -> Entry {
        self.entry(index).unwrap_or(Entry {
            parent: None,
            step: Step::Host(u32::MAX),
            depth: 0,
        })
    }

    /// The order of two paths: by their steps from the root, a path before every path it
    /// opens. Two entries made apart with the same steps are equal, so that a path copied into
    /// another arena keeps its order.
    pub(crate) fn order(&self, first: u32, second: u32) -> Ordering {
        let (one, other) = (self.at(first), self.at(second));
        // Brought to one depth, the shallower path compared with the deeper's ancestor there.
        let (mut left, mut right) = (first, second);
        for _ in other.depth..one.depth {
            left = self
                .entry(left)
                .and_then(|entry| entry.parent)
                .unwrap_or(left);
        }
        for _ in one.depth..other.depth {
            right = self
                .entry(right)
                .and_then(|entry| entry.parent)
                .unwrap_or(right);
        }
        // The topmost step where they differ decides: walked up to their common ancestor.
        let mut decided = Ordering::Equal;
        while left != right {
            let (up, down) = (self.at(left), self.at(right));
            match up.step.cmp(&down.step) {
                Ordering::Equal => {}
                differ @ (Ordering::Less | Ordering::Greater) => decided = differ,
            }
            match (up.parent, down.parent) {
                (Some(above), Some(beside)) => (left, right) = (above, beside),
                _ => break,
            }
        }
        decided.then(one.depth.cmp(&other.depth))
    }

    /// Copies the path of `index` of `from` into this arena, a new entry per step: the copy
    /// keeps its order against every other path ([`Arena::order`]). Its steps are read once,
    /// from the leaf up, into `steps`, then made from the root down, so that a path of `d`
    /// steps costs `d` reads and `d` entries. None when `steps` cannot hold the path, which
    /// then makes nothing, or when this arena is full.
    pub(crate) fn copied(
        &mut self,
        from: &Self,
        index: u32,
        steps: &mut Bounded<Step>,
    ) -> Option<u32> {
        steps.clear();
        let mut at = Some(index);
        while let Some(here) = at {
            let entry = from.entry(here)?;
            if !steps.push_with(|| Some(entry.step)) {
                return None;
            }
            at = entry.parent;
        }
        let mut made = None;
        for level in (0..steps.len()).rev() {
            made = Some(self.push(made, *steps.get(level)?)?);
        }
        made
    }
}

/// An event on its way to a box in a block, as the plan holds it: of fixed-width fields, so
/// that [`QUEUED_EVENT_BYTES`] bounds its size on every target.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Queued {
    /// The absolute frame it acts at.
    pub(crate) frame: u64,
    /// Its value.
    pub(crate) value: Binary64,
    /// Its path, an entry of the block's arena.
    pub(crate) path: u32,
    /// The box it reaches, by its place in execution order.
    pub(crate) to: u32,
    /// The inlet it reaches.
    pub(crate) inlet: u16,
    /// How many times it was deferred: more first, among the events of a frame. A `u32`, so
    /// that the longest deferral in frames never saturates it and its frame less it names its
    /// root's frame.
    pub(crate) deferrals: u32,
    /// Whether the host gave it, which no frame's capacity counts.
    pub(crate) host: bool,
}

/// [`QUEUED_EVENT_BYTES`] as a `usize`, for the assertion below, which no cast may write:
/// the two held equal by a test (`ties_the_queued_size_to_its_constant`).
const QUEUED_EVENT_SIZE: usize = 32;

const _: () = assert!(
    size_of::<Queued>() <= QUEUED_EVENT_SIZE,
    "a queued event fits the size the capacity is computed with"
);

/// The bytes a delivery reserves per item of each of its buffers, the largest of every
/// target's (those of 64-bit pointers), so that what it reserves, and a budget refusing it,
/// depend on the patch alone (decision 4). A queued event's is [`QUEUED_EVENT_BYTES`].
const ITEM_BYTES: ItemBytes = ItemBytes {
    entry: 24,
    arrival: 16,
    param: 24,
    sent: 24,
    cause: 8,
    answer: 2,
    count: 16,
    taken: 16,
    step: 12,
};

/// An arrival's path, by its leaf in the arena, and its deferrals ([`Admitted::causes`]): one
/// name for the field, the reservation's count and its check.
pub(crate) type Lineage = (u32, u32);

/// A frame's box events delivered so far and those deferred from it ([`Flow::counts`]).
pub(crate) type FrameCount = (u64, u64);

/// The answers a box sent for one arrival ([`Flow::answers`]).
pub(crate) type AnswerCount = u16;

/// The frame the last host event an inlet took acts at, if any ([`Flow::taken`]).
pub(crate) type LastHost = Option<u64>;

/// The bytes per item of a delivery's buffers ([`ITEM_BYTES`]).
#[derive(Debug, Clone, Copy)]
struct ItemBytes {
    /// A path's entry ([`Entry`]).
    entry: u64,
    /// An arrival ([`Arrival`]).
    arrival: u64,
    /// An event into a parameter ([`ParamEvent`]).
    param: u64,
    /// A box's send ([`Sent`]).
    sent: u64,
    /// A cause: a path and its deferrals.
    cause: u64,
    /// An answer count.
    answer: u64,
    /// A frame's counts.
    count: u64,
    /// An inlet's last host frame.
    taken: u64,
    /// A step of a carried path being copied ([`Step`]).
    step: u64,
}

const _: () = assert!(
    size_of::<Entry>() <= 24
        && size_of::<Arrival>() <= 16
        && size_of::<ParamEvent>() <= 24
        && size_of::<Sent>() <= 24
        && size_of::<Lineage>() <= 8
        && size_of::<AnswerCount>() <= 2
        && size_of::<FrameCount>() <= 16
        && size_of::<LastHost>() <= 16
        && size_of::<Step>() <= 12,
    "every item fits the bytes the reservation counts for it"
);

/// What a delivery is sized from: the counts of its patch, its rate and its engine block.
#[derive(Debug, Clone, Copy)]
struct Counts {
    /// The host events a frame may bring: one per event inlet.
    inlets: u64,
    /// What every box together sends at most down its cables at a frame ([`Shape::fanned`]).
    fanned: u64,
    /// What the box sending the most sends at most at a frame.
    most_sends: u64,
    /// The most entries of a path ([`Shape::depth`]).
    depth: u64,
    /// The inlets of the boxes that take or send events.
    ports: u64,
    /// The frames of a block.
    frames: u64,
    /// The events carried from one block to the next ([`Limits::backlog`]).
    backlog: u64,
}

/// The room of each of a delivery's buffers, in items, and the bytes they take at
/// [`ITEM_BYTES`] each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sizes {
    /// The events a block holds pending.
    pool: u64,
    /// The events carried from one block to the next.
    backlog: u64,
    /// The entries of each of the two arenas.
    arena: u64,
    /// The sends of a box.
    room: u64,
    /// The bytes every buffer takes together.
    bytes: u64,
}

/// The sizes of a delivery of `counts`, in saturating `u64`: the largest count stands for
/// every larger one. No pointer-wide type enters it, so that its sizes and bytes are the same
/// on every target; each room becomes a `usize` only when it is reserved.
fn sizes(counts: Counts) -> Sizes {
    let Counts {
        inlets,
        fanned,
        most_sends,
        depth,
        ports,
        frames,
        backlog,
    } = counts;
    let pool = inlets
        .saturating_add(fanned)
        .saturating_mul(frames)
        .saturating_add(backlog);
    // Every entry of a block's arena is one of four kinds, each bounded: the root of an own
    // send down at least one cable (a send no cable carries makes none), at most `fanned` a
    // frame; the root of a host event accepted (a refused one makes none), at most `inlets`
    // a frame; an entry of a send down a cable, one per pending event, at most `pool`; and a
    // carried path copied in, at most `depth` entries for each of the `backlog` carried. The
    // first two together are at most `pool`, so the arena's room holds every entry a block
    // makes, and none is lost within the declarations.
    let arena = pool
        .saturating_mul(2)
        .saturating_add(backlog.saturating_mul(depth));
    let room = most_sends.saturating_mul(frames);
    let items = ITEM_BYTES;
    let queued = u64::from(QUEUED_EVENT_BYTES);
    // Per event of a block: pending, the box's own, its arrival, cause, event into a
    // parameter and answer count.
    let per_event = queued
        .saturating_mul(2)
        .saturating_add(items.arrival)
        .saturating_add(items.cause)
        .saturating_add(items.param)
        .saturating_add(items.answer);
    let bytes = arena
        .saturating_mul(2)
        .saturating_mul(items.entry)
        .saturating_add(pool.saturating_mul(per_event))
        // Carried, deferred within the block, and its swap.
        .saturating_add(backlog.saturating_mul(3).saturating_mul(queued))
        .saturating_add(frames.saturating_mul(items.count))
        .saturating_add(room.saturating_mul(items.sent))
        .saturating_add(ports.saturating_mul(items.taken))
        .saturating_add(depth.saturating_mul(items.step));
    Sizes {
        pool,
        backlog,
        arena,
        room,
        bytes,
    }
}

/// An empty vector of room for `room` items, reserved exactly.
///
/// # Errors
///
/// The allocator's refusal of the room.
fn room_for<T>(room: usize) -> Result<Vec<T>, TryReserveError> {
    let mut items = Vec::new();
    items.try_reserve_exact(room)?;
    Ok(items)
}

/// A vector of `count` copies of `value`, reserved exactly.
///
/// # Errors
///
/// The allocator's refusal of the room.
fn filled<T: Clone>(count: usize, value: T) -> Result<Vec<T>, TryReserveError> {
    let mut items = room_for(count)?;
    items.resize(count, value);
    Ok(items)
}

/// The warning of a delivery needing `need` bytes at an engine block of `block` frames under
/// `budget`: none at the budget or within it.
const fn past(need: u64, budget: EventBudget, block: u32) -> Option<PastBudget> {
    if need > budget.bytes {
        Some(PastBudget {
            need,
            budget: budget.bytes,
            block,
        })
    } else {
        None
    }
}

/// What stands before each reservation of a delivery, the seam of its allocator's refusal:
/// a plan's grants every one, a test's may refuse any, as an allocator would.
pub(crate) type Grant<'grant> = dyn FnMut() -> Result<(), TryReserveError> + 'grant;

/// A reservation made by `reserve` once `grant` grants it.
///
/// # Errors
///
/// The grant's refusal, or the allocator's.
fn granted<T>(
    grant: &mut Grant<'_>,
    reserve: impl FnOnce() -> Result<T, TryReserveError>,
) -> Result<T, TryReserveError> {
    grant()?;
    reserve()
}

/// The error of a delivery of `bytes` the allocator refused.
const fn refused(bytes: u64) -> impl Fn(TryReserveError) -> crate::CoreError {
    move |_| crate::CoreError::EventMemoryRefused(bytes)
}

/// What the boxes of a delivery send at most at a frame, and how long a path grows
/// ([`Events::shape`]).
#[derive(Debug)]
struct Shape {
    /// What each box sends at most at a frame, 0 for a box without events.
    sends: Vec<u64>,
    /// What every box together sends at most down its cables at a frame.
    fanned: u64,
    /// The most entries of a path.
    depth: u64,
}

/// The order of two queued events: by frame, then deferred more often first, then by path.
///
/// Total over the events a box receives in a block (decision 4): an answer acts at its cause's
/// frame ([`crate::Breach::AwayFromCause`]), so a frame less an event's deferrals is its
/// root's frame, where each root is unique (a host event's place among its frame's, a box's own
/// own send's box and place) and each send extends its cause's path by a distinct step. No two
/// distinct events compare equal, so no sort's tie-break decides them: held by
/// `orders_every_box_event_of_a_frame_strictly_at_every_block` over the queue of the last box
/// with events of drawn patches, a sink, a tally or a hold in turn, at every rate of the test
/// matrix in binary64, at the patcher's engine blocks; the queues before it are not observed.
pub(crate) fn order(arena: &Arena, one: &Queued, other: &Queued) -> Ordering {
    one.frame
        .cmp(&other.frame)
        .then(other.deferrals.cmp(&one.deferrals))
        .then_with(|| arena.order(one.path, other.path))
}

/// What a box's admission gives it for a block: its arrivals and, for each, its path and its
/// deferrals, so that what it sends extends them.
#[derive(Debug)]
pub(crate) struct Admitted {
    /// The events it receives, in delivery order.
    pub(crate) arrivals: Vec<Arrival>,
    /// The path and deferrals of each, at the same place.
    pub(crate) causes: Vec<Lineage>,
}

/// The events a box's admission defers, each buffer by its name, so that no two of the three
/// can be given to it swapped: each holds at most the backlog, the events deferred from one
/// frame.
#[derive(Debug)]
pub(crate) struct Deferrals {
    /// The events deferred within a block to the frame being admitted.
    pub(crate) later: Bounded<Queued>,
    /// The events deferred from the frame being admitted, swapped with `later` after it.
    pub(crate) next: Bounded<Queued>,
    /// The events deferred past the last block, into this one.
    pub(crate) carried: Bounded<Queued>,
}

/// The limits a box's admission applies: a frame's capacity, the overflow, the longest
/// deferral and the most events deferred from a frame, every box's together.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// A frame's capacity of box events.
    pub(crate) capacity: u64,
    /// What happens past it.
    pub(crate) overflow: EventOverflow,
    /// The longest an event may be deferred, in frames.
    pub(crate) deferral: u64,
    /// The most events deferred from a frame, every box's together.
    pub(crate) backlog: u64,
}

/// Admits the events `mine` of one box, sorted ([`order`]), over the frames `start..end` of a
/// block, counting each frame's box events in `counts` (one per frame, shared by the boxes in
/// execution order: the box events it delivered, and those deferred from it); the admitted go into
/// `admitted`, the deferred past the block into `buffers`' `carried`, and its `later` and `next`
/// are the scratch of the events deferred within it. Every deferral, drop and overload is counted
/// into `report`.
///
/// The backlog bounds the events deferred from each frame, every box's together, so that an
/// overload depends on the frame alone, never on where a block ends (decision 4): `next`,
/// `later` and `carried`, each holding the events deferred from one frame, never pass it.
#[expect(
    clippy::too_many_arguments,
    reason = "the buffers are the plan's, preallocated, lent for one box's admission"
)]
pub(crate) fn admit(
    arena: &Arena,
    mine: &[Queued],
    (start, end): (u64, u64),
    counts: &mut [(u64, u64)],
    limits: Limits,
    admitted: &mut Admitted,
    buffers: &mut Deferrals,
    report: &mut EventReport,
) {
    let Deferrals {
        later,
        next,
        carried,
    } = buffers;
    admitted.arrivals.clear();
    admitted.causes.clear();
    later.clear();
    // A box given no event in the block has nothing to admit or defer: its frames are not
    // walked, so that an idle box costs no turn per frame.
    if mine.is_empty() {
        return;
    }
    let mut mine = mine.iter().copied().peekable();
    for (frame, (count, held)) in (start..end).zip(counts.iter_mut()) {
        next.clear();
        let mut deferred = later.as_slice().iter().copied().peekable();
        // The events deferred to this frame merged, in order, with the box's own of it.
        loop {
            let event = match (deferred.peek(), mine.peek()) {
                (Some(one), Some(other))
                    if other.frame == frame && order(arena, one, other) == Ordering::Greater =>
                {
                    mine.next()
                }
                (Some(_), _) => deferred.next(),
                (None, Some(other)) if other.frame == frame => mine.next(),
                (None, _) => None,
            };
            let Some(event) = event else { break };
            if event.host || *count < limits.capacity {
                if !event.host {
                    *count = count.saturating_add(1);
                }
                let offset = u32::try_from(frame.saturating_sub(start)).unwrap_or(u32::MAX);
                admitted
                    .arrivals
                    .push(Arrival::at(offset, event.inlet, event.value));
                admitted.causes.push((event.path, event.deferrals));
                continue;
            }
            match limits.overflow {
                EventOverflow::Drop => report.dropped = report.dropped.saturating_add(1),
                EventOverflow::Defer => {
                    let deferrals = event.deferrals.saturating_add(1);
                    if u64::from(deferrals) > limits.deferral || *held >= limits.backlog {
                        report.overloaded = report.overloaded.saturating_add(1);
                    } else if next.push_or_count(
                        Queued {
                            frame: frame.saturating_add(1),
                            deferrals,
                            ..event
                        },
                        &mut report.overloaded,
                    ) {
                        *held = held.saturating_add(1);
                        report.deferred = report.deferred.saturating_add(1);
                    }
                }
            }
        }
        core::mem::swap(later, next);
    }
    // Deferred past the block's last frame: to the next block's first, every box's within
    // the backlog of that frame.
    carried.append_from(later, &mut report.overloaded);
}

/// The cause in `arena` of an event a box sent, with its deferrals: the path of the arrival it
/// answers, or, for one of the box's own, a new root of the box at `place` in execution order
/// and the own send's place `own` among its own at its frame. Each cable of its outlet then
/// extends it ([`Arena::sent`]). None when the arena is full, or for an arrival it lacks.
pub(crate) fn cause_of(
    arena: &mut Arena,
    sent: &Sent,
    causes: &[(u32, u32)],
    (place, own): (u32, u32),
) -> Option<(u32, u32)> {
    match sent.cause {
        Cause::Received(index) => causes.get(crate::inbox::place(index)).copied(),
        Cause::Own => Some((arena.own(place, own)?, 0)),
    }
}

/// An event the host gives a box of a plan, at an absolute frame (decision 4: the host's
/// events of a frame come first, in the order given).
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct HostEvent {
    /// The absolute frame it is stamped at, counted from the start of the render: it acts at
    /// that frame on the patch's grid, or later, at the frame an event given before it in the
    /// same call acts at ([`EventReport::late`]).
    pub frame: u64,
    /// The box it reaches.
    pub node: crate::NodeId,
    /// The event inlet it reaches.
    pub inlet: u16,
    /// Its value.
    pub value: Binary64,
}

/// Equal by bits, as [`crate::Arrival`].
impl PartialEq for HostEvent {
    fn eq(&self, other: &Self) -> bool {
        let key = |event: &Self| {
            (
                event.frame,
                event.node,
                event.inlet,
                event.value.raw().to_bits(),
            )
        };
        key(self) == key(other)
    }
}

impl HostEvent {
    /// The event of value `value` reaching inlet `inlet` of `node` at frame `frame`.
    ///
    /// Its value is a [`Binary64`], an event's payload, where [`crate::Change::at`] takes an
    /// `f64`, a host's number: a change's value is filtered at its parameter's boundary, while
    /// an event's reaches an event inlet as given, bit for bit, neither flushed, clamped nor
    /// refused (`spec/engine-design.md`, decision 4, "Values reach event inlets raw"); only
    /// one reaching a parameter passes that parameter's boundary, as a change does.
    #[must_use]
    pub const fn at(frame: u64, node: crate::NodeId, inlet: u16, value: Binary64) -> Self {
        Self {
            frame,
            node,
            inlet,
            value,
        }
    }
}

/// A cable of events: from a box's outlet into a box's inlet.
pub(crate) type EventCable = (crate::NodeId, u16, crate::NodeId, u16);

/// A box of a plan that takes or sends events, as its delivery holds it.
#[derive(Debug)]
pub(crate) struct EventBox {
    /// Its id in the patch, which a report names it by.
    pub(crate) node: crate::NodeId,
    /// Its box type, whose ports its outbox checks.
    pub(crate) spec: crate::Spec,
    /// What it declares it sends.
    pub(crate) declared: crate::Declared,
    /// For each of its outlets, the cables of events leaving it, in their order, each as the
    /// box it reaches (by its place in execution order) and the inlet: none for a signal
    /// outlet.
    pub(crate) routes: Vec<Vec<(u32, u16)>>,
    /// The place of its first inlet among those of every box of the plan that takes or sends
    /// events, in execution order: where the frame of the last host event each took is kept.
    pub(crate) first: usize,
}

impl EventBox {
    /// The box `node` of type `spec`, its cables and first inlet yet to be set.
    fn of(spec: &crate::Spec, node: crate::NodeId) -> Self {
        Self {
            node,
            spec: crate::Spec::clone(spec),
            declared: crate::Declared::of(spec),
            routes: spec.outlets().iter().map(|_| Vec::new()).collect(),
            first: 0,
        }
    }
}

/// A plan's delivery of events: its limits, its report, and the buffers of a block, all
/// preallocated when the plan is built.
#[derive(Debug)]
pub(crate) struct Events {
    /// The boxes of the plan in execution order: those that take or send events.
    pub(crate) boxes: Vec<Option<EventBox>>,
    /// Everything else, which a gathered box changes while it reads its own entry of
    /// `boxes`: a borrow of each apart, so that the box is found once, where it is gathered.
    pub(crate) flow: Flow,
}

/// A plan's delivery of events but its boxes: its limits, its report, and the buffers of a
/// block, all preallocated when the plan is built.
#[derive(Debug)]
pub(crate) struct Flow {
    /// Its limits.
    pub(crate) limits: Limits,
    /// What it counted.
    pub(crate) report: EventReport,
    /// The block's arena of paths.
    pub(crate) arena: Arena,
    /// The last block's, from which the events deferred past it are copied.
    pub(crate) spare: Arena,
    /// The block's events not yet delivered.
    pub(crate) pending: Bounded<Queued>,
    /// The scratch of a box's events, its deferrals and its admission.
    pub(crate) mine: Vec<Queued>,
    /// The events deferred within a block and past it, each buffer by its name.
    pub(crate) deferrals: Deferrals,
    /// A box's arrivals and their causes, its event inlets' alone.
    pub(crate) admitted: Admitted,
    /// A box's events into its parameters, split from its arrivals (decision 4, "Events into
    /// a parameter").
    pub(crate) params: Vec<ParamEvent>,
    /// The room of the sends of the box gathered last, which its [`Gathered`] runs with.
    pub(crate) granted: usize,
    /// For each frame of the block, the box events it delivered so far, box by box, and those
    /// deferred from it.
    pub(crate) counts: Vec<FrameCount>,
    /// The room of a box's sends.
    pub(crate) room: Vec<Sent>,
    /// The count of a box's answers per arrival, one per arrival of the box gathered last.
    pub(crate) answers: Vec<AnswerCount>,
    /// Each box and its place in execution order, sorted by box id.
    pub(crate) places: Vec<(crate::NodeId, u32)>,
    /// For each inlet of the boxes that take or send events, from each box's
    /// [`EventBox::first`], the frame the last host event it took acts at: an inlet takes at
    /// most one host event per frame (decision 4's worst case until #12 step 17), kept across
    /// blocks so that a refusal depends on the frames alone.
    pub(crate) taken: Vec<LastHost>,
    /// The steps of a carried path, read from its leaf up as it is copied: as many as the
    /// plan's longest path has entries.
    pub(crate) steps: Bounded<Step>,
    /// The bytes its buffers reserve, at [`ITEM_BYTES`] each ([`sizes`]).
    pub(crate) reserved: u64,
}

impl Events {
    /// The delivery of a plan of `boxes`, each frame of a block of `frames` frames admitting
    /// `limits`, room being made for `inlets` host events per frame, its need judged against
    /// `budget` at the larger of `frames` and [`LARGEST_OFFERED`]: past it, the report warns.
    ///
    /// # Errors
    ///
    /// [`crate::CoreError::EventMemoryRefused`] when the allocator refuses one of its buffers,
    /// or a room past what the target addresses: the target's real limit, which may depend on
    /// the machine and the engine block. A budget never refuses. `grant` stands before each
    /// reservation, and its refusal is told the same way.
    pub(crate) fn of(
        mut boxes: Vec<Option<EventBox>>,
        limits: Limits,
        (frames, inlets): (usize, u64),
        budget: EventBudget,
        grant: &mut Grant<'_>,
    ) -> Result<Self, crate::CoreError> {
        let mut ports = 0_usize;
        for event_box in boxes.iter_mut().flatten() {
            event_box.first = ports;
            ports = ports.saturating_add(event_box.spec.inlets().len());
        }
        let wide = |count: usize| u64::try_from(count).unwrap_or(u64::MAX);
        let Shape {
            sends,
            fanned,
            depth,
        } = Self::shape(&boxes, limits.capacity);
        let counts = Counts {
            inlets,
            fanned,
            most_sends: sends.iter().copied().max().unwrap_or(0),
            depth,
            ports: wide(ports),
            frames: wide(frames),
            backlog: limits.backlog,
        };
        let judged = frames.max(LARGEST_OFFERED);
        let need = sizes(Counts {
            frames: wide(judged),
            ..counts
        })
        .bytes;
        let Sizes {
            pool,
            backlog,
            arena,
            room,
            bytes: reserved,
        } = sizes(counts);
        // A room past what the target addresses is asked as the most it can, which its
        // allocator refuses ([`crate::CoreError::EventMemoryRefused`]): never a smaller room.
        let size = |count: u64| usize::try_from(count).unwrap_or(usize::MAX);
        let (pool, backlog, arena, room, depth) = (
            size(pool),
            size(backlog),
            size(arena),
            size(room),
            size(depth),
        );
        let refusal = refused(reserved);
        Ok(Self {
            boxes,
            flow: Flow {
                limits,
                report: EventReport {
                    past_budget: past(need, budget, u32::try_from(judged).unwrap_or(u32::MAX)),
                    ..EventReport::default()
                },
                arena: granted(grant, || Arena::with_room(arena)).map_err(&refusal)?,
                spare: granted(grant, || Arena::with_room(arena)).map_err(&refusal)?,
                pending: granted(grant, || Bounded::with_room(pool)).map_err(&refusal)?,
                // Five buffers are bounded by the pool through a chain, never by a check:
                // `mine` is filled only from `pending`, a `Bounded` of room `pool`; `admit`
                // clears `later` before its loop, so the arrivals and their causes come only
                // from `mine`, each event admitted once; the events into parameters are split
                // from the arrivals; and the answers' counts are resized to the arrivals where
                // a box is gathered, within the room `filled` gives them here. Held by
                // `fills_the_pool_bounded_buffers_to_the_pool_exactly_without_the_heap`. The
                // buffers bounded by the backlog's counters, which no chain holds, are
                // `Bounded`: a counting push costs a few instructions per event, and these take
                // every event, so a type would cost them most (spec/benchmarks.md, "The
                // delivery's buffers held to their rooms").
                mine: granted(grant, || room_for(pool)).map_err(&refusal)?,
                deferrals: Deferrals {
                    later: granted(grant, || Bounded::with_room(backlog)).map_err(&refusal)?,
                    next: granted(grant, || Bounded::with_room(backlog)).map_err(&refusal)?,
                    carried: granted(grant, || Bounded::with_room(backlog)).map_err(&refusal)?,
                },
                admitted: Admitted {
                    arrivals: granted(grant, || room_for(pool)).map_err(&refusal)?,
                    causes: granted(grant, || room_for(pool)).map_err(&refusal)?,
                },
                params: granted(grant, || room_for(pool)).map_err(&refusal)?,
                granted: 0,
                counts: granted(grant, || filled(frames, (0, 0))).map_err(&refusal)?,
                room: granted(grant, || filled(room, Sent::UNWRITTEN)).map_err(&refusal)?,
                answers: granted(grant, || filled(pool, 0)).map_err(&refusal)?,
                places: Vec::new(),
                taken: granted(grant, || filled(ports, None)).map_err(&refusal)?,
                steps: granted(grant, || Bounded::with_room(depth)).map_err(&refusal)?,
                reserved,
            },
        })
    }

    /// What `boxes` send at most at a frame, each and down their cables together, and the
    /// most entries of a path, from a frame's capacity `capacity`.
    ///
    /// A box hears at most one host event a frame into each of its event inlets, and box
    /// events only when a cable of events reaches one of them; never the events into its
    /// parameters, which it does not answer. The box events a frame admits are at most its
    /// capacity, every box's together (decision 4's counting), so a box alone hears at most
    /// the capacity, and all of them together send for it at most what the one sending the
    /// most for an event down its cables would. Each sends its own too, all held until the
    /// boxes they reach run. Every cable reaches a later box (a plan refuses a cycle), so one
    /// pass in plan order knows what a box hears before it reads the box. A path holds a root
    /// and an entry per cable it crosses: at most the longest chain of cables, each answered
    /// at an event inlet but the last, plus one.
    fn shape(boxes: &[Option<EventBox>], capacity: u64) -> Shape {
        let mut reached = alloc::vec![false; boxes.len()];
        let mut chain = alloc::vec![0_usize; boxes.len()];
        let mut longest = 0_usize;
        let mut sends = Vec::with_capacity(boxes.len());
        // Down the cables: what the boxes send for the host's events and their own, and the
        // most a box reached by a cable sends for one event.
        let mut fanned = 0_u64;
        let mut widest = 0_u64;
        for (place, slot) in boxes.iter().enumerate() {
            let Some(event_box) = slot else {
                sends.push(0);
                continue;
            };
            let mut cables = 0_u64;
            for outlet in &event_box.routes {
                cables = cables.saturating_add(u64::try_from(outlet.len()).unwrap_or(u64::MAX));
            }
            let per_event = u64::from(event_box.declared.per_event);
            let per_frame = u64::from(event_box.declared.per_frame);
            let event_inlets = event_box
                .spec
                .inlets()
                .iter()
                .filter(|port| port.kind == crate::PortKind::Event)
                .count();
            let event_inlets = u64::try_from(event_inlets).unwrap_or(u64::MAX);
            let hears_boxes = reached.get(place).copied().unwrap_or(false);
            let from_boxes = if hears_boxes { capacity } else { 0 };
            let heard = from_boxes.saturating_add(event_inlets);
            sends.push(per_event.saturating_mul(heard).saturating_add(per_frame));
            let own = per_event
                .saturating_mul(event_inlets)
                .saturating_add(per_frame);
            fanned = fanned.saturating_add(own.saturating_mul(cables));
            if hears_boxes {
                widest = widest.max(per_event.saturating_mul(cables));
            }
            let crossed = chain.get(place).copied().unwrap_or(0).saturating_add(1);
            for &(to, inlet) in event_box.routes.iter().flatten() {
                longest = longest.max(crossed);
                let to = usize::try_from(to).unwrap_or(usize::MAX);
                let ports = boxes
                    .get(to)
                    .and_then(Option::as_ref)
                    .map_or(0, |target| target.spec.inlets().len());
                if reach(ports, inlet) == crate::Reach::Inlet {
                    for fed in Option::into_iter(reached.get_mut(to)) {
                        *fed = true;
                    }
                    for length in Option::into_iter(chain.get_mut(to)) {
                        *length = (*length).max(crossed);
                    }
                }
            }
        }
        Shape {
            sends,
            fanned: fanned.saturating_add(widest.saturating_mul(capacity)),
            depth: u64::try_from(longest).unwrap_or(u64::MAX).saturating_add(1),
        }
    }

    /// The place in execution order of the box `node`, if it takes or sends events.
    fn place_of(&self, node: crate::NodeId) -> Option<u32> {
        let found = self
            .flow
            .places
            .binary_search_by_key(&node, |&(id, _)| id)
            .ok()?;
        self.flow.places.get(found).map(|&(_, place)| place)
    }

    /// Opens the block starting at `start`: the events deferred past the last block copied into
    /// a fresh arena, then `events` of the host, every one acting before the block's end, each
    /// to its box, at the frame it acts at on the grid of `quantum` ([`EventQuantum::acting`]),
    /// or at `start` and counted late when it acts before it. An event to a box or an inlet
    /// that takes none, or to an inlet that took one at its frame or a later one, is refused,
    /// and counted; one the quota accepts past the room is an overload, an engine limit. Out of
    /// line, so that a plan without events pays only the check that it has none.
    #[inline(never)]
    pub(crate) fn open(&mut self, (start, quantum): (u64, EventQuantum), events: &[HostEvent]) {
        core::mem::swap(&mut self.flow.arena, &mut self.flow.spare);
        self.flow.arena.clear();
        self.flow.pending.clear();
        self.flow.counts.fill((0, 0));
        let (arena, spare, steps) = (&mut self.flow.arena, &self.flow.spare, &mut self.flow.steps);
        for event in self.flow.deferrals.carried.drain() {
            // The pending room first, so that an event it cannot hold makes no path.
            if !self.flow.pending.push_with(|| {
                let path = arena.copied(spare, event.path, steps)?;
                Some(Queued { path, ..event })
            }) {
                self.flow.report.overloaded = self.flow.report.overloaded.saturating_add(1);
            }
        }
        let (mut frame, mut place, mut latest) = (start, 0_u32, 0_u64);
        for event in events {
            // Every event acts before the block's end, as the plan gives them. One acting before an
            // event given earlier acts at the latest frame of those given before it, one running
            // maximum over the list: the frames never go back, so that a place among a frame's
            // events is exact; it is late only when that frame is before the block's.
            latest = latest.max(quantum.acting(event.frame));
            let acting = latest.max(start);
            let late = latest < start;
            if acting == frame {
                place = place.saturating_add(1);
            } else {
                (frame, place) = (acting, 1);
            }
            let to = self.place_of(event.node);
            let event_box = to.and_then(|to| self.boxes.get(usize::try_from(to).ok()?)?.as_ref());
            let takes = event_box
                .and_then(|event_box| event_box.spec.inlets().get(usize::from(event.inlet)))
                .is_some_and(|port| port.kind == crate::PortKind::Event);
            let port = event_box
                .and_then(|event_box| event_box.first.checked_add(usize::from(event.inlet)));
            let inlet = event.inlet;
            let last = port.and_then(|port| self.flow.taken.get_mut(port));
            // Its path made only once it is accepted, so that a refused event takes no room.
            match (to, last) {
                // An inlet's first host event at its frame, frames taken in order.
                (Some(to), Some(last)) if takes && last.is_none_or(|last| last < acting) => {
                    // Its inlet's frame taken even if the arena or the pending room is full, an
                    // engine limit, so that what the quota refuses never depends on the room.
                    *last = Some(acting);
                    let paths = &mut self.flow.arena;
                    if !self.flow.pending.push_with(|| {
                        Some(Queued {
                            frame: acting,
                            value: event.value,
                            path: paths.host(place.saturating_sub(1))?,
                            to,
                            inlet,
                            deferrals: 0,
                            host: true,
                        })
                    }) {
                        self.flow.report.overloaded = self.flow.report.overloaded.saturating_add(1);
                    } else if late {
                        // Late only when delivered: a refused or overloaded event is counted
                        // as such alone.
                        self.flow.report.late = self.flow.report.late.saturating_add(1);
                    }
                }
                _ => self.flow.report.refused = self.flow.report.refused.saturating_add(1),
            }
        }
    }

    /// Gathers and admits the events of the box at `index` in execution order for the block
    /// of `frames` frames from `start`, and splits its events into its parameters
    /// ([`Gathered::params`]) from those of its event inlets, which its event bodies alone
    /// see: the box gathered, which alone can run it ([`Gathered::process`]), or none for a
    /// box that takes and sends no event, which runs its own bodies. Out of line, as
    /// [`Gathered::process`].
    #[inline(never)]
    pub(crate) fn gather_block(
        &mut self,
        index: usize,
        start: u64,
        frames: usize,
    ) -> Option<Gathered<'_>> {
        let place = u32::try_from(index).unwrap_or(u32::MAX);
        let Self { boxes, flow } = self;
        // Found once, here: the gathered box carries it to its run and its routing.
        let event_box = boxes.get(index)?.as_ref()?;
        flow.granted = flow.gather(
            event_box,
            place,
            (start, Self::end_of(start, frames)),
            frames,
        );
        let ports = event_box.spec.inlets().len();
        let Admitted { arrivals, causes } = &mut flow.admitted;
        flow.params.clear();
        for (arrival, &(_, deferrals)) in arrivals
            .iter()
            .zip(causes.iter())
            .filter(|(arrival, _)| reach(ports, arrival.inlet()) == crate::Reach::Parameter)
        {
            flow.params.push(ParamEvent {
                place: arrival
                    .inlet()
                    .saturating_sub(u16::try_from(ports).unwrap_or(u16::MAX)),
                deferred: deferrals > 0,
                frame: start.saturating_add(u64::from(arrival.offset())),
                value: arrival.value(),
            });
        }
        let mut ported = arrivals
            .iter()
            .map(|arrival| reach(ports, arrival.inlet()) == crate::Reach::Inlet);
        causes.retain(|_| ported.next().unwrap_or(true));
        arrivals.retain(|arrival| reach(ports, arrival.inlet()) == crate::Reach::Inlet);
        // One count of answers per arrival, within the pool's room as the arrivals are.
        flow.answers.clear();
        flow.answers.resize(arrivals.len(), 0);
        Some(Gathered {
            event_box,
            flow,
            place,
        })
    }

    /// The frame `frames` frames after `start`, the last one at most: a block's end.
    fn end_of(start: u64, frames: usize) -> u64 {
        u64::try_from(frames).map_or(u64::MAX, |frames| start.saturating_add(frames))
    }
}

/// The box events of the worst case `total`, which counts the host's `inlets` events of a
/// frame: the host's removed, unless it saturated, the largest count then standing for every
/// larger one, the box events' alone among them.
const fn box_events(total: u64, inlets: u64) -> u64 {
    if total == u64::MAX {
        total
    } else {
        total.saturating_sub(inlets)
    }
}

/// What the events into `inlet` of a box of `ports` ports reach: a parameter when numbered
/// after every port, the one classification the worst case and a box's admission share, so that
/// the two never count apart (decision 4, "Events into a parameter").
pub(crate) fn reach(ports: usize, inlet: u16) -> crate::Reach {
    if usize::from(inlet) < ports {
        crate::Reach::Inlet
    } else {
        crate::Reach::Parameter
    }
}

/// The delivery of a plan whose boxes, in execution order, are of `specs` with ids `order`,
/// joined by the cables of events `cables` (from a box's outlet into a box's inlet, in the
/// canonical cable order), each frame of a block of `frames` frames at `hz` admitting what
/// `delivery` sets; none when no box takes or sends events, which then costs nothing.
///
/// The capacity is taken from the worst case of the boxes' declarations (decision 4,
/// [`crate::worst_case`]), each event inlet counted as receiving one host event per frame
/// until the control boundary's quota bounds the host's (#12 step 17).
///
/// Its need is judged against the host's `budget` ([`Events::of`]).
///
/// # Errors
///
/// What [`Events::of`] refuses: memory the allocator refuses, or past what the target
/// addresses, `grant` standing before each reservation.
pub(crate) fn delivery_of(
    specs: &[crate::Spec],
    order: &[crate::NodeId],
    cables: &[EventCable],
    (delivery, budget): (Delivery, EventBudget),
    (hz, frames): (u32, usize),
    grant: &mut Grant<'_>,
) -> Result<Option<Events>, crate::CoreError> {
    let Some(Shaped {
        boxes,
        places,
        limits,
        inlets,
        capacity,
        worst,
    }) = shaped(specs, order, cables, delivery, hz)
    else {
        return Ok(None);
    };
    let mut events = Events::of(boxes, limits, (frames, inlets), budget, grant)?;
    events.flow.report.capacity = capacity;
    events.flow.report.worst_case = worst;
    events.flow.places = places;
    Ok(Some(events))
}

/// What a delivery is built from, before its buffers ([`shaped`]).
#[derive(Debug)]
pub(crate) struct Shaped {
    /// The boxes that take or send events, at their places in execution order.
    pub(crate) boxes: Vec<Option<EventBox>>,
    /// Each box and its place in execution order, sorted by box id.
    pub(crate) places: Vec<(crate::NodeId, u32)>,
    /// The limits each frame admits.
    pub(crate) limits: Limits,
    /// The host events a frame may bring, one per event inlet.
    pub(crate) inlets: u64,
    /// A frame's capacity of box events.
    pub(crate) capacity: u32,
    /// The patch's worst case of box events at a frame.
    pub(crate) worst: u64,
}

/// The boxes, places and limits of the delivery [`delivery_of`] builds from the same
/// arguments, its tables apart from its buffers; none when no box takes or sends events.
pub(crate) fn shaped(
    specs: &[crate::Spec],
    order: &[crate::NodeId],
    cables: &[EventCable],
    delivery: Delivery,
    hz: u32,
) -> Option<Shaped> {
    let eventful = |spec: &crate::Spec| {
        spec.inlets()
            .iter()
            .chain(spec.outlets())
            .any(|port| port.kind == crate::PortKind::Event)
    };
    // The plan gives no box type when it has no event port: no delivery, nothing paid.
    if specs.is_empty() {
        return None;
    }
    let mut places: Vec<(crate::NodeId, u32)> = order.iter().copied().zip(0_u32..).collect();
    places.sort_unstable();
    let place_of = |node: crate::NodeId| {
        places
            .binary_search_by_key(&node, |&(id, _)| id)
            .ok()
            .and_then(|found| places.get(found))
            .map(|&(_, place)| place)
    };
    let mut boxes: Vec<Option<EventBox>> = specs
        .iter()
        .zip(order)
        .map(|(spec, &node)| eventful(spec).then(|| EventBox::of(spec, node)))
        .collect();
    // A box whose parameter a cable of events feeds takes events, its own ports whatever
    // they are.
    for &(_, _, to, _) in cables {
        let place = place_of(to).and_then(|place| usize::try_from(place).ok());
        for (slot, spec) in
            Option::into_iter(place.and_then(|place| boxes.get_mut(place).zip(specs.get(place))))
        {
            let _taking = slot.get_or_insert_with(|| EventBox::of(spec, to));
        }
    }
    // The host as a box before every other, sending one event per frame into each event
    // inlet: its own events then removed from the total, which counts box events alone.
    let mut declarations = alloc::vec![crate::Declared {
        per_event: 0,
        per_frame: 1,
    }];
    let mut joined: Vec<(usize, usize, crate::Reach)> = Vec::new();
    for (&(_, outlet, _, inlet), (from_place, to_place)) in cables
        .iter()
        .filter_map(|cable| Some((cable, (place_of(cable.0)?, place_of(cable.2)?))))
    {
        let route = boxes
            .get_mut(usize::try_from(from_place).unwrap_or(usize::MAX))
            .and_then(Option::as_mut)
            .and_then(|event_box| event_box.routes.get_mut(usize::from(outlet)));
        for outlet_cables in Option::into_iter(route) {
            outlet_cables.push((to_place, inlet));
        }
        // A box's place in the worst case's list, after the host's.
        let after_host = |place: u32| {
            usize::try_from(place)
                .unwrap_or(usize::MAX)
                .saturating_add(1)
        };
        let ports = boxes
            .get(usize::try_from(to_place).unwrap_or(usize::MAX))
            .and_then(Option::as_ref)
            .map_or(0, |event_box| event_box.spec.inlets().len());
        joined.push((
            after_host(from_place),
            after_host(to_place),
            reach(ports, inlet),
        ));
    }
    let mut inlets = 0_u64;
    for (place, slot) in boxes.iter().enumerate() {
        let declared = slot.as_ref().map_or(
            crate::Declared {
                per_event: 0,
                per_frame: 0,
            },
            |event_box| event_box.declared,
        );
        declarations.push(declared);
        let taking = slot.as_ref().map_or(0, |event_box| {
            event_box
                .spec
                .inlets()
                .iter()
                .filter(|port| port.kind == crate::PortKind::Event)
                .count()
        });
        for _ in 0..taking {
            joined.push((0, place.saturating_add(1), crate::Reach::Inlet));
        }
        inlets = inlets.saturating_add(u64::try_from(taking).unwrap_or(u64::MAX));
    }
    let worst = box_events(crate::worst_case(&declarations, &joined), inlets);
    let (capacity, limits) = limits_of(delivery, worst, hz);
    Some(Shaped {
        boxes,
        places,
        limits,
        inlets,
        capacity,
        worst,
    })
}

/// A frame's capacity of box events under `delivery`, for a patch whose worst case is
/// `worst`, and the limits it gives at `hz`.
fn limits_of(delivery: Delivery, worst: u64, hz: u32) -> (u32, Limits) {
    let capacity = delivery.capacity_for(worst);
    let deferral = delivery.deferral_frames(hz);
    (
        capacity,
        Limits {
            capacity: u64::from(capacity),
            overflow: delivery.overflow,
            deferral,
            backlog: u64::from(capacity).saturating_mul(deferral),
        },
    )
}

impl Flow {
    /// Gathers the events of `event_box`, at `place`, for the block `start..end` of `frames`
    /// frames and admits them: the room of its sends.
    fn gather(
        &mut self,
        event_box: &EventBox,
        place: u32,
        (start, end): (u64, u64),
        frames: usize,
    ) -> usize {
        self.mine.clear();
        let mine = &mut self.mine;
        self.pending.retain(|event| {
            let ours = event.to == place;
            if ours {
                mine.push(*event);
            }
            !ours
        });
        let arena = &self.arena;
        self.mine
            .sort_unstable_by(|one, other| order(arena, one, other));
        admit(
            &self.arena,
            &self.mine,
            (start, end),
            &mut self.counts,
            self.limits,
            &mut self.admitted,
            &mut self.deferrals,
            &mut self.report,
        );
        // Within the room the plan reserved, from the same declarations.
        let wanted = usize::from(event_box.declared.per_event)
            .saturating_mul(self.admitted.arrivals.len())
            .saturating_add(usize::from(event_box.declared.per_frame).saturating_mul(frames));
        wanted.min(self.room.len())
    }

    /// Routes what `event_box`, at `place`, sent in the block starting at `start`, its `ledger`
    /// saying which send its outbox refused, if one did, how many it kept and how many it lost
    /// for want of room, each counted as an overload: each kept one down every cable of its
    /// outlet, to the box it reaches, under its cause's path. The counts are read by name from
    /// the ledger itself, so that no two of them can be passed swapped.
    fn route(&mut self, event_box: &EventBox, place: u32, start: u64, ledger: &crate::Ledger) {
        let (refused, kept, lost) = (ledger.refused(), ledger.kept(), ledger.lost());
        // The box's cables by outlet.
        let outlets = event_box.routes.as_slice();
        if let Some(refusal) = refused {
            self.report.stopped = self.report.stopped.saturating_add(1);
            let _first: &mut FirstStop = self.report.first_stop.get_or_insert(FirstStop {
                node: event_box.node,
                frame: start,
                refusal,
            });
        }
        self.report.overloaded = self
            .report
            .overloaded
            .saturating_add(u64::try_from(lost).unwrap_or(u64::MAX));
        // Each answer's place among its cause's, counted afresh for the block's arrivals
        // alone, the only causes an answer names (the outbox refuses any other), so that the
        // work follows the events, never the room reserved for them; each own send's
        // among the box's own at its frame.
        self.answers.fill(0);
        let (mut frame, mut own) = (u64::MAX, 0_u32);
        for sent in self.room.get(..kept).unwrap_or_default() {
            let absolute = start.saturating_add(u64::from(sent.offset));
            let (own_place, send) = match sent.cause {
                Cause::Own => {
                    let own_place = if absolute == frame { own } else { 0 };
                    (frame, own) = (absolute, own_place.saturating_add(1));
                    (own_place, 0)
                }
                Cause::Received(index) => {
                    let send =
                        self.answers
                            .get_mut(crate::inbox::place(index))
                            .map_or(0, |count| {
                                let send = *count;
                                *count = count.saturating_add(1);
                                send
                            });
                    (0, u32::from(send))
                }
            };
            // A send no cable carries makes no path and is lost to no one: nothing counted.
            let routes = outlets
                .get(usize::from(sent.outlet))
                .map_or(&[][..], Vec::as_slice);
            if routes.is_empty() {
                continue;
            }
            let Some((cause, deferrals)) = cause_of(
                &mut self.arena,
                sent,
                &self.admitted.causes,
                (place, own_place),
            ) else {
                self.report.overloaded = self.report.overloaded.saturating_add(1);
                continue;
            };
            for (cable, &(to, inlet)) in (0_u32..).zip(routes) {
                // The pending room first, so that a send it cannot hold makes no path.
                let arena = &mut self.arena;
                if !self.pending.push_with(|| {
                    Some(Queued {
                        frame: absolute,
                        value: sent.value,
                        path: arena.sent(cause, send, cable)?,
                        to,
                        inlet,
                        deferrals,
                        host: false,
                    })
                }) {
                    self.report.overloaded = self.report.overloaded.saturating_add(1);
                }
            }
        }
    }
}

/// A box's events gathered and admitted for its block ([`Events::gather_block`]), until it
/// runs: the only way to run a box through the delivery, consumed by its run, so that a box
/// runs only once gathered, and only with its own events, its own room and its own place.
/// Neither `Clone` nor `Copy`, its fields private: no other module can make one. Three
/// scalars, which a call passes in registers.
#[derive(Debug)]
pub(crate) struct Gathered<'events> {
    /// The box, found where it was gathered.
    event_box: &'events EventBox,
    /// The rest of the delivery that gathered the box, held until it runs.
    flow: &'events mut Flow,
    /// The box's place in execution order.
    place: u32,
}

impl Gathered<'_> {
    /// The box's events into its parameters, split from its arrivals: each its parameter's
    /// place, its absolute frame and its value, in delivery order.
    pub(crate) fn params(&self) -> &[ParamEvent] {
        &self.flow.params
    }

    /// Runs the box over the block from `start`: its events given to `body` with an outbox of
    /// the room gathered for its sends, and what it sent queued to the boxes its cables
    /// reach.
    pub(crate) fn run<const N: usize>(
        self,
        start: u64,
        body: impl FnOnce(&[Arrival], &mut crate::Outbox<'_, N>),
    ) {
        // No branch here, where each body is an instantiation of its own: the gathering and
        // the routing, which hold them, are not generic.
        let Self {
            event_box,
            flow,
            place,
        } = self;
        let ledger = {
            let room = flow.room.get_mut(..flow.granted).unwrap_or_default();
            // What the box sent is read from the ledger the plan lent, never from the outbox
            // its body may have replaced.
            let mut ledger = crate::Ledger::default();
            let mut outbox = crate::Outbox::lent(
                event_box.spec.outlets(),
                event_box.declared,
                &flow.admitted.arrivals,
                room,
                &mut flow.answers,
                &mut ledger,
            );
            body(&flow.admitted.arrivals, &mut outbox);
            ledger
        };
        flow.route(event_box, place, start, &ledger);
    }

    /// Runs the box `object` gathered for the block of `N` frames from `start` by its event
    /// body ([`Object::process_events`]), on `inputs` into `outputs`. Out of line and given
    /// scalars and slices only, which a call passes in registers: so that the block of a plan
    /// pays no stack frame for a call it may never make.
    #[inline(never)]
    pub(crate) fn process<S: Sample, O: Object<S, N>, const N: usize>(
        self,
        start: u64,
        object: &mut O,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
    ) {
        self.run::<N>(start, |arrivals, outbox| {
            object.process_events(inputs, outputs, arrivals, outbox);
        });
    }

    /// Runs the box `object` gathered for the block of `N` frames from `start` by its driven
    /// event body ([`BoxInstance::run_driven_events`]) with `values`, as
    /// [`Gathered::process`] does.
    #[inline(never)]
    pub(crate) fn run_driven<S: Sample, O: BoxInstance<S, N>, const N: usize>(
        self,
        start: u64,
        object: &mut O,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &DrivenValues<N>,
    ) {
        self.run::<N>(start, |arrivals, outbox| {
            // Values of the box's own type, as many as its parameters: taken (held by
            // `plan::param_tests::hands_each_box_only_values_it_takes_at_every_rate`).
            let _taken: bool = object.run_driven_events(inputs, outputs, values, arrivals, outbox);
        });
    }
}

#[cfg(test)]
#[path = "delivery_tests.rs"]
mod tests;
