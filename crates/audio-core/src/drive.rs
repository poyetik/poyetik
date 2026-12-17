//! A box's parameters as its plan drives them: the changes the plan is given, each at its
//! frame, ramped by its parameter's kind (decision 5 of `spec/engine-design.md`,
//! "Smoothing"), written frame by frame into the plan's driven scratch.
//!
//! Every frame of a ramp is computed from its index ([`Ramp::value`]), never from the frame
//! before, so that a ramp's frames are the same however its blocks fall.

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

use alloc::vec::Vec;
use core::num::NonZeroU64;

use crate::host::Raw as _;
use crate::{
    Binary64, Block, Curve, MAX_RAMP_MICROSECONDS, NodeId, ParamKind, ParamSpec, ParamValues, Ramp,
    SampleRate, ramp_frames,
};

/// A parameter of a box of a plan ([`crate::Plan::param`]): what a [`Change`] sets.
///
/// Only a plan makes one, for one of its boxes, by the box's id and the parameter's name,
/// outside the audio thread, so that applying a change looks nothing up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParamRef {
    /// The box.
    pub(crate) node: NodeId,
    /// Its place in the plan's execution order.
    pub(crate) instance: usize,
    /// The parameter's place among the box type's parameters.
    pub(crate) param: usize,
}

/// The grid on which a patch applies the host's changes and events (decision 4 of
/// `spec/engine-design.md`, "Event quantum"): `N` frames, 1 by default, every change and host
/// event at its exact frame.
///
/// With `N > 1`, a change or a host event stamped at frame `t` acts at the first multiple of
/// `N` at or after it, `N · ⌈t / N⌉` ([`EventQuantum::acting`]), the multiples counted from
/// frame 0 of the render, never from an engine block's or a host buffer's boundary, so that
/// a render stays the same whatever its blocks and buffers. Its effect is delayed, not late:
/// a change or a host event is late only when that grid frame was processed before it was
/// given ([`crate::Plan::late`] counts the changes, [`crate::EventReport::late`] the host's
/// events). A patch holds one ([`crate::Patch::quantized`]); each subpatch's own comes with
/// subpatches (#12 step 26).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EventQuantum(NonZeroU64);

impl EventQuantum {
    /// One frame, the default: every change at its exact frame, sample-accurate.
    pub const FRAME: Self = Self(NonZeroU64::MIN);

    /// A grid of `frames` frames; none for 0, which is no grid.
    #[must_use]
    pub const fn of(frames: u64) -> Option<Self> {
        match NonZeroU64::new(frames) {
            Some(frames) => Some(Self(frames)),
            None => None,
        }
    }

    /// Its frames, at least 1.
    #[must_use]
    pub const fn frames(self) -> u64 {
        self.0.get()
    }

    /// The frame a change stamped at `frame` acts at: the first multiple of the quantum at
    /// or after it, `frame` itself when on the grid, in exact integer arithmetic; the last
    /// frame, `u64::MAX`, when that multiple is beyond it, a frame no render reaches.
    #[must_use]
    pub fn acting(self, frame: u64) -> u64 {
        match frame % self.0 {
            0 => frame,
            past => frame.saturating_add(self.0.get().abs_diff(past)),
        }
    }
}

impl Default for EventQuantum {
    /// [`EventQuantum::FRAME`].
    fn default() -> Self {
        Self::FRAME
    }
}

/// A value given to a parameter at an absolute frame (decisions 4 and 5 of
/// `spec/engine-design.md`): a message, which a plan applies at its frame
/// ([`crate::Plan::process_changes`]).
#[derive(Debug, Clone, Copy)]
pub struct Change {
    /// The absolute frame it acts at, counted from the start of the render.
    pub(crate) frame: u64,
    /// The parameter it sets.
    pub(crate) param: ParamRef,
    /// The value.
    pub(crate) value: f64,
    /// The duration of its ramp, in microseconds, or none for its parameter's.
    pub(crate) ramp: Option<u64>,
}

/// Two changes are equal only when every field is, a float by its bits, so that two equal
/// changes render the same bits (a zero's sign included, which a product carries to the
/// samples); a NaN equals itself, and two NaNs of different payloads do not. It compares its
/// floats by their bits (`float_equality_gate` of xtask).
impl PartialEq for Change {
    fn eq(&self, other: &Self) -> bool {
        let key = |change: &Self| {
            (
                change.frame,
                change.param,
                change.value.to_bits(),
                change.ramp,
            )
        };
        key(self) == key(other)
    }
}

impl Change {
    /// `value` for the parameter `param` at the absolute frame `frame`, counted from the
    /// start of the render, ramping over `ramp` microseconds, or (`None`) its parameter's
    /// own ramp; only a continuous parameter ramps, a ramp beyond
    /// [`MAX_RAMP_MICROSECONDS`] being that one. The value is taken at the parameter's
    /// boundary (decision 5, "Input domain"): one that is not finite is ignored, the
    /// parameter going on as if it had never come (a running ramp running on to its
    /// target), a finite one outside the range is clamped to it, and one below 2^-126 in
    /// magnitude is a zero of its sign. It is an `f64`, a host's number, where an event's
    /// value is a [`crate::Binary64`] ([`crate::HostEvent::at`]), a payload delivered as
    /// given.
    #[must_use]
    pub const fn at(frame: u64, param: ParamRef, value: f64, ramp: Option<u64>) -> Self {
        Self {
            frame,
            param,
            value,
            ramp,
        }
    }

    /// The absolute frame it acts at: what a caller's pending queue sorts by.
    #[must_use]
    pub const fn frame(&self) -> u64 {
        self.frame
    }
}

/// One parameter of a box, between two frames.
#[derive(Debug, Clone, Copy)]
struct Param {
    /// The value of the last frame written: the value at the frame before the next one.
    last: Binary64,
    /// The value it holds once its ramp, if any, ends.
    target: Binary64,
    /// The ramp it runs, if any, and the absolute frame of its first frame.
    ramp: Option<(Ramp, u64)>,
}

impl Param {
    /// The value at the absolute frame `frame`, of the parameter `spec`: its ramp's frame
    /// there, until the ramp's last frame, which ends it, or its target.
    fn at(&mut self, frame: u64, spec: &ParamSpec) -> Binary64 {
        match self.ramp {
            Some((ramp, from)) => {
                let index = frame.saturating_sub(from).saturating_add(1);
                if index >= ramp.frames() {
                    self.ramp = None;
                    self.target
                } else {
                    spec.clamped(ramp.value(index))
                }
            }
            None => self.target,
        }
    }

    /// Writes `frames`, the first at the absolute frame `first`, and returns the value of
    /// the last one, or `last` when there is none.
    fn write(
        &mut self,
        frames: &mut [Binary64],
        first: u64,
        spec: &ParamSpec,
        last: Binary64,
    ) -> Binary64 {
        let mut written = last;
        for (sample, frame) in frames.iter_mut().zip(first..) {
            written = self.at(frame, spec);
            *sample = written;
        }
        written
    }

    /// Takes `value` at the absolute frame `frame`, the parameter `spec` being `before` at
    /// the frame before: a continuous parameter ramps over `ramp` microseconds, or its own
    /// ramp, along its curve; a ramp of one frame or less, a stepped and a trigger
    /// parameter take the value at that frame. A value that is not finite is not taken, and
    /// a running ramp runs on to its target (`spec/engine-design.md`, decision 5).
    fn take(
        &mut self,
        value: f64,
        ramp: Option<u64>,
        frame: u64,
        before: Binary64,
        spec: &ParamSpec,
        rate: SampleRate,
    ) {
        if !value.is_finite() {
            return;
        }
        let target = spec.clamped(value);
        self.target = target;
        self.ramp = match spec.kind() {
            ParamKind::Continuous { curve, ramp: own } => {
                // At most the longest ramp, which no rate refuses: `ramp_frames` and the ramp
                // itself (whose ends are in range, the range held by the kind rule) are
                // never refused, so that every one ramps.
                ramp_frames(ramp.unwrap_or(own).min(MAX_RAMP_MICROSECONDS), rate)
                    .ok()
                    .filter(|&frames| frames >= 2)
                    .and_then(|frames| {
                        match curve {
                            Curve::Linear => Ramp::linear(before.raw(), target.raw(), frames),
                            Curve::Exponential { floor } => {
                                Ramp::exponential(before.raw(), target.raw(), frames, floor)
                            }
                        }
                        .ok()
                    })
                    .map(|ramp| (ramp, frame))
            }
            ParamKind::Stepped | ParamKind::Trigger => None,
        };
    }
}

/// The parameters of one box of a plan, as the plan drives them.
#[derive(Debug)]
pub(crate) struct Drive {
    /// Each parameter, in order.
    params: Vec<Param>,
    /// The value of each parameter at the last frame written: what the box is given
    /// ([`crate::BoxInstance::receive`]) before a block whose values hold.
    values: ParamValues,
    /// Whether a change for the box is among the block's.
    touched: bool,
    /// Whether a ramp runs into the next block.
    live: bool,
    /// Whether the box holds `values`: false once they are filled, until it is given them.
    told: bool,
}

impl Drive {
    /// The parameters of a box created with `values`, which it holds; none for a box
    /// without parameters, which nothing drives.
    pub(crate) fn of(values: ParamValues) -> Option<Self> {
        if values.values().is_empty() {
            return None;
        }
        let params = values
            .values()
            .iter()
            .map(|&value| Param {
                last: value,
                target: value,
                ramp: None,
            })
            .collect();
        Some(Self {
            params,
            values,
            touched: false,
            live: false,
            told: true,
        })
    }

    /// The values the box was created with or has been given last, with its box type.
    pub(crate) const fn values(&self) -> &ParamValues {
        &self.values
    }

    /// Marks the box as changed in the block, when it has a parameter `param`.
    pub(crate) const fn touch(&mut self, param: usize) {
        if param < self.params.len() {
            self.touched = true;
        }
    }

    /// Marks as changed in the block each parameter that one of `events` changes, as
    /// [`Drive::touch`] does. Inlined into the block, which pays only its test of `events`.
    #[inline]
    pub(crate) fn touch_by(&mut self, events: &[ParamEvent]) {
        for event in events {
            self.touch(usize::from(event.place));
        }
    }

    /// Whether every value holds through the block: no change for the box among the
    /// block's, and no ramp running.
    pub(crate) const fn holds(&self) -> bool {
        !self.touched && !self.live
    }

    /// The values to give the box before a block whose values hold, once after each driven
    /// block, else none: the box holds them already.
    pub(crate) const fn untold(&mut self) -> Option<&ParamValues> {
        if self.told {
            None
        } else {
            self.told = true;
            Some(&self.values)
        }
    }

    /// Writes into `blocks`, one per parameter, the values of the block whose first
    /// absolute frame is `start`, applying `changes` that set a parameter of the box `node`
    /// at the place `instance` of the plan, each at the frame it acts at on the grid of
    /// `quantum` ([`EventQuantum::acting`]; one acting before `start` at
    /// the block's first, one acting before a change given earlier in `changes` at that
    /// change's frame), in the order given, then `events`, the box events into its
    /// parameters, each a parameter's place, its absolute frame and its value, acting at its
    /// exact frame in the order given, in decision 4's order at one frame: those deferred
    /// into it before the host's changes of that frame, the others after them (decision 4,
    /// "Events into a parameter"): several at one frame, the last finite one wins its value
    /// (one that is not finite is ignored), each starting from the value at the frame before,
    /// a box event taking the parameter's own ramp. Returns whether every value holds through
    /// the block, every block constant, so that the box may be given them
    /// ([`Drive::untold`]) and render the block by its steady body, equal to its driven body
    /// by the driven laws.
    pub(crate) fn fill<const N: usize>(
        &mut self,
        blocks: &mut [Block<Binary64, N>],
        (changes, events): (&[Change], &[ParamEvent]),
        (node, instance): (NodeId, usize),
        (start, quantum): (u64, EventQuantum),
        rate: SampleRate,
    ) -> bool {
        let specs = self.values.spec().params();
        let mut holds = true;
        let mut live = false;
        for (place, ((block, param), spec)) in blocks
            .iter_mut()
            .zip(&mut self.params)
            .zip(specs)
            .enumerate()
        {
            let mine = ParamRef {
                node,
                instance,
                param: place,
            };
            let mut written = 0_usize;
            let mut last = param.last;
            let mut step = |(acting, value, ramp): (u64, f64, Option<u64>)| {
                let at = offset(acting, start, N).max(written);
                last = param.write(
                    block.get_mut(written..at).unwrap_or_default(),
                    frame_at(start, written),
                    spec,
                    last,
                );
                written = at;
                param.take(value, ramp, frame_at(start, at), last, spec, rate);
            };
            let hosts = changes.iter().filter(|change| change.param == mine);
            if events.is_empty() {
                // No box event: the host's changes alone, at no cost of the merge.
                for change in hosts {
                    step((quantum.acting(change.frame), change.value, change.ramp));
                }
            } else {
                // By frame, in decision 4's order at one frame: the box events deferred into
                // it, then the host's changes, then its other box events. Each box event
                // before a host change's frame, or deferred into it, is taken before it, the
                // rest after the last.
                let mut boxes = events
                    .iter()
                    .filter(|event| usize::from(event.place) == place)
                    .map(|event| (event.frame, event.deferred, event.value.raw()))
                    .peekable();
                for change in hosts {
                    let acting = quantum.acting(change.frame);
                    while let Some(event) = boxes.next_if(|&(frame, deferred, _)| {
                        frame < acting || (frame == acting && deferred)
                    }) {
                        step((event.0, event.2, None));
                    }
                    step((acting, change.value, change.ramp));
                }
                boxes.for_each(|(frame, _, value)| step((frame, value, None)));
            }
            last = param.write(
                block.get_mut(written..).unwrap_or_default(),
                frame_at(start, written),
                spec,
                last,
            );
            param.last = last;
            live |= param.ramp.is_some();
            holds &= block
                .iter()
                .all(|value| value.raw().to_bits() == last.raw().to_bits());
        }
        for (value, param) in self.values.values_mut().iter_mut().zip(&self.params) {
            *value = param.last;
        }
        self.touched = false;
        self.live = live;
        // The box holds other values than these: given them before its next steady block,
        // this one's when every value holds through it, else the next one's.
        self.told = false;
        holds
    }
}

/// A box event into a parameter of its box (decision 4, "Events into a parameter"): the
/// parameter's place among the box's parameters, whether it was deferred into its frame, the
/// event's absolute frame and its value.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ParamEvent {
    /// The parameter's place among its box's, within the `u16` that numbers an inlet.
    pub(crate) place: u16,
    /// Whether it was deferred into its frame, so that it acts before the host's changes of
    /// that frame (decision 4, "Order of events within one frame").
    pub(crate) deferred: bool,
    /// The absolute frame the event acts at, its own.
    pub(crate) frame: u64,
    /// Its value, taken at the parameter's boundary as a host change's.
    pub(crate) value: Binary64,
}

/// Equal by bits, as [`crate::Arrival`].
impl PartialEq for ParamEvent {
    fn eq(&self, other: &Self) -> bool {
        let key = |event: &Self| {
            (
                event.place,
                event.deferred,
                event.frame,
                event.value.raw().to_bits(),
            )
        };
        key(self) == key(other)
    }
}

/// The place in a block of `N` frames whose first absolute frame is `start` of the absolute
/// frame `frame`: 0 for one before the block, at most `N`.
fn offset(frame: u64, start: u64, frames: usize) -> usize {
    usize::try_from(frame.saturating_sub(start)).map_or(frames, |place| place.min(frames))
}

/// The absolute frame at the place `place` of a block whose first frame is `start`.
fn frame_at(start: u64, place: usize) -> u64 {
    u64::try_from(place).map_or(u64::MAX, |place| start.saturating_add(place))
}
