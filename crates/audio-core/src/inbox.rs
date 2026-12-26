//! A box's events in a block: those it received, and the outbox its sends go through
//! (`spec/engine-design.md`, decision 25, "Events in a box's bodies").

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

use core::fmt;

use crate::host::Raw as _;
use crate::{Binary64, Declared, PortKind, PortSpec};

/// An event a box received in a block: at a frame of the block, on one of its inlets. Two are
/// equal when every field is, the value by its bits, as [`crate::Change`]'s are
/// (`float_equality_gate` of xtask).
#[derive(Debug, Clone, Copy)]
pub struct Arrival {
    /// Its frame, counted from the block's first, within [`crate::MAX_ENGINE_BLOCK`] on every
    /// target.
    offset: u32,
    /// The inlet it reached.
    inlet: u16,
    /// Its value.
    value: Binary64,
}

/// Equal by bits: a zero's sign and a NaN's payload count, as a box may carry them to its
/// samples.
impl PartialEq for Arrival {
    fn eq(&self, other: &Self) -> bool {
        let key = |arrival: &Self| (arrival.offset, arrival.inlet, arrival.value.raw().to_bits());
        key(self) == key(other)
    }
}

impl Arrival {
    /// The event of value `value` reaching inlet `inlet` at frame `offset` of its block.
    #[must_use]
    pub const fn at(offset: u32, inlet: u16, value: Binary64) -> Self {
        Self {
            offset,
            inlet,
            value,
        }
    }

    /// Its frame, counted from the block's first.
    #[must_use]
    pub const fn offset(self) -> u32 {
        self.offset
    }

    /// The inlet it reached.
    #[must_use]
    pub const fn inlet(self) -> u16 {
        self.inlet
    }

    /// Its value.
    #[must_use]
    pub const fn value(self) -> Binary64 {
        self.value
    }
}

/// Why a box sends an event, which places it in the cascade (decision 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Cause {
    /// For the event it received at this place of its block's arrivals.
    Received(u32),
    /// Of its own.
    Own,
}

/// An event a box sent in a block, as its outbox keeps it.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct Sent {
    /// Its frame, counted from the block's first.
    pub offset: u32,
    /// The event outlet it leaves by, among the box's outlets.
    pub outlet: u16,
    /// Its value.
    pub value: Binary64,
    /// Why it was sent.
    pub cause: Cause,
}

/// Equal by bits, as [`Arrival`].
impl PartialEq for Sent {
    fn eq(&self, other: &Self) -> bool {
        let key = |sent: &Self| {
            (
                sent.offset,
                sent.outlet,
                sent.value.raw().to_bits(),
                sent.cause,
            )
        };
        key(self) == key(other)
    }
}

impl Sent {
    /// A place of an outbox's room not yet written, never read as a send.
    pub const UNWRITTEN: Self = Self {
        offset: 0,
        outlet: 0,
        value: Binary64::new(0.0),
        cause: Cause::Own,
    };
}

/// How a send breaks the box contract (`spec/engine-design.md`, decision 25): the box is
/// stopped for the block, and the plan reports it.
///
/// The order of its variants is the order an outbox checks a send in: the first one a send
/// breaks is the one it reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Breach {
    /// The outlet is not an event outlet of the box, or the box has none of that number.
    NotEventOutlet {
        /// The outlet named.
        outlet: u16,
    },
    /// The frame is past the block's last.
    PastBlock {
        /// The frame named.
        offset: u32,
    },
    /// The cause is no event the box received in the block.
    NoCause {
        /// The place named among the block's arrivals.
        index: u32,
    },
    /// An answer's frame is not its cause's: an event answers at its cause's frame, never into
    /// the past nor later, so that the worst case of a frame bounds what it delivers at every
    /// engine block (decision 4); a box delaying events sends them as its own, declared per
    /// frame.
    AwayFromCause {
        /// The frame named.
        offset: u32,
        /// Its cause's frame.
        cause: u32,
    },
    /// The frame is before the last send's: a box sends in frame order.
    OutOfOrder {
        /// The frame named.
        offset: u32,
        /// The last send's frame.
        after: u32,
    },
    /// The send is past what the box declares it sends per event received or of its own at a
    /// frame.
    OverDeclared,
}

impl fmt::Display for Breach {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::NotEventOutlet { outlet } => write!(f, "outlet {outlet} is not an event outlet"),
            Self::PastBlock { offset } => write!(f, "frame {offset} is past the block"),
            Self::NoCause { index } => write!(f, "event {index} was not received in the block"),
            Self::AwayFromCause { offset, cause } => {
                write!(f, "frame {offset} is not its cause's, frame {cause}")
            }
            Self::OutOfOrder { offset, after } => {
                write!(
                    f,
                    "frame {offset} is before the last send, at frame {after}"
                )
            }
            Self::OverDeclared => f.write_str("past the events the box declares it sends"),
        }
    }
}

/// Why an outbox refused a send: a breach of the box contract, which stops the box for the
/// block; no room left, an engine limit, which stops nothing; or a send after a breach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SendError {
    /// The send breaks the box contract: the box is stopped for the block, and the plan
    /// reports it ([`crate::FirstStop`]). Nothing is kept of it.
    Breach(Breach),
    /// The send keeps the box contract, but the room the plan gave the box's sends in the block
    /// is full: an engine limit, never a breach. The send is lost and counted as an overload
    /// ([`crate::EventReport::overloaded`]); the contract counts it as made, and the box is not
    /// stopped.
    NoRoom,
    /// A send of the block broke the contract: the box sends nothing more in it, and nothing
    /// more is reported.
    Stopped,
}

impl From<Breach> for SendError {
    fn from(breach: Breach) -> Self {
        Self::Breach(breach)
    }
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Breach(breach) => breach.fmt(f),
            Self::NoRoom => f.write_str("no room left for the send in the block, an engine limit"),
            Self::Stopped => f.write_str("the box was stopped for the block"),
        }
    }
}

impl core::error::Error for SendError {}

/// Why an outbox could not be made ([`Outbox::given`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OutboxError {
    /// Fewer answer counts than events received: a box answering an event without its count
    /// would be refused as past what it declares, a lawful box stopped.
    FewerCounts {
        /// The answer counts given.
        counts: usize,
        /// The events received.
        arrivals: usize,
    },
}

impl fmt::Display for OutboxError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::FewerCounts { counts, arrivals } => write!(
                formatter,
                "{counts} answer counts for {arrivals} events received, one per event needed"
            ),
        }
    }
}

impl core::error::Error for OutboxError {}

/// What a box's sends left in a block: how many it kept, its first refusal and how many it
/// lost for want of room, with the state its contract judges each send by.
///
/// The ledger is kept by whoever lends the outbox, never by the outbox, so that a body replacing or
/// swapping the outbox it was lent changes nothing its lender reads: the lender's ledger
/// counts exactly the sends made through the outbox it lent, into its own room.
#[derive(Debug, Default)]
pub struct Ledger {
    /// How many sends it kept.
    kept: usize,
    /// The frame of its last sends of its own, and how many it made there.
    own: (u32, u16),
    /// Its first breach of the contract, if any.
    refused: Option<Breach>,
    /// The frame of its last send that kept the contract, kept or lost.
    last: Option<u32>,
    /// How many sends it lost for want of room.
    lost: usize,
}

impl Ledger {
    /// How many sends were kept, the first of the room lent with it.
    #[must_use]
    pub const fn kept(&self) -> usize {
        self.kept
    }

    /// The first breach of the contract in the block, if any: what stopped the box.
    #[must_use]
    pub const fn refused(&self) -> Option<Breach> {
        self.refused
    }

    /// How many sends were lost for want of room ([`SendError::NoRoom`]).
    #[must_use]
    pub const fn lost(&self) -> usize {
        self.lost
    }
}

/// Where a box's sends of one block of `N` frames go, each checked against the box contract.
///
/// A send names an event outlet and a frame of the block, an answer an arrival of the block at
/// its frame, none before the last send's, within what the box declares ([`SendError`] lists
/// the refusals); the first refusal by the box contract stops the
/// box for the block. A send that keeps the contract past the room the plan gave is lost and
/// counted, the box sending on, the contract judging it as a kept one.
#[derive(Debug)]
pub struct Outbox<'block, const N: usize> {
    /// The box's outlets.
    outlets: &'block [PortSpec],
    /// What the box declares it sends.
    declared: Declared,
    /// The events it received in the block, in delivery order.
    arrivals: &'block [Arrival],
    /// The room its sends are written into, in order.
    room: &'block mut [Sent],
    /// The sends it made for each arrival, at the arrival's place.
    counts: &'block mut [u16],
    /// What its sends left, its lender's ([`Ledger`]).
    ledger: &'block mut Ledger,
}

impl<'block, const N: usize> Outbox<'block, N> {
    /// The outbox of a box of outlets `outlets` declaring `declared`, which received
    /// `arrivals` in the block, writing into `room`, counting its answers in the first of
    /// `counts` (one per arrival, set to zero here; any past them are left as they are) and
    /// what its sends leave in `ledger`, set afresh here.
    ///
    /// # Errors
    ///
    /// [`OutboxError::FewerCounts`] when `counts` holds fewer than one per arrival.
    pub fn given(
        outlets: &'block [PortSpec],
        declared: Declared,
        arrivals: &'block [Arrival],
        room: &'block mut [Sent],
        counts: &'block mut [u16],
        ledger: &'block mut Ledger,
    ) -> Result<Self, OutboxError> {
        let given = counts.len();
        let Some(counts) = counts.get_mut(..arrivals.len()) else {
            return Err(OutboxError::FewerCounts {
                counts: given,
                arrivals: arrivals.len(),
            });
        };
        Ok(Self::lent(
            outlets, declared, arrivals, room, counts, ledger,
        ))
    }

    /// [`Outbox::given`] where `counts` holds one per arrival by construction, the plan's:
    /// counts past the arrivals are never read, and fewer only refuse answers to the
    /// arrivals they lack.
    pub(crate) fn lent(
        outlets: &'block [PortSpec],
        declared: Declared,
        arrivals: &'block [Arrival],
        room: &'block mut [Sent],
        counts: &'block mut [u16],
        ledger: &'block mut Ledger,
    ) -> Self {
        counts.fill(0);
        *ledger = Ledger::default();
        Self {
            outlets,
            declared,
            arrivals,
            room,
            counts,
            ledger,
        }
    }

    /// Sends `value` by event outlet `outlet` at frame `offset` of the block, for `cause`.
    ///
    /// # Errors
    ///
    /// [`SendError::Breach`] with the first [`Breach`] the send breaks, in the order its
    /// variants are listed, nothing kept of it; [`SendError::Stopped`] once a send of the block
    /// breached; [`SendError::NoRoom`] when the room is full, the send lost but counted as made
    /// by the contract, stopping nothing.
    ///
    /// A frame is a `u32` and an outlet a `u16` on every target, the patch format's range and
    /// within [`crate::MAX_ENGINE_BLOCK`]: a pointer-wide one is refused by the compiler, a
    /// frame
    ///
    /// ```compile_fail,E0308
    /// fn send(outbox: &mut audio_core::Outbox<'_, 64>, frame: usize) {
    ///     let _sent = outbox.send(frame, 0, audio_core::Binary64::new(1.0), audio_core::Cause::Own);
    /// }
    /// ```
    ///
    /// as an outlet:
    ///
    /// ```compile_fail,E0308
    /// fn send(outbox: &mut audio_core::Outbox<'_, 64>, outlet: usize) {
    ///     let _sent = outbox.send(0, outlet, audio_core::Binary64::new(1.0), audio_core::Cause::Own);
    /// }
    /// ```
    pub fn send(
        &mut self,
        offset: u32,
        outlet: u16,
        value: Binary64,
        cause: Cause,
    ) -> Result<(), SendError> {
        if self.ledger.refused.is_some() {
            return Err(SendError::Stopped);
        }
        let own = match self.checked(offset, outlet, cause) {
            Ok(own) => own,
            Err(refused) => return Err(self.stopped(refused)),
        };
        // The contract's state follows every send it allows, lost or kept, so that whether a
        // box breaks it never depends on the room.
        self.ledger.last = Some(offset);
        self.ledger.own = own;
        if let Cause::Received(index) = cause {
            // Found: `checked` refused an arrival without its count.
            let _: Option<()> = self
                .counts
                .get_mut(place(index))
                .map(|count| *count = count.saturating_add(1));
        }
        let Some(slot) = self.room.get_mut(self.ledger.kept) else {
            self.ledger.lost = self.ledger.lost.saturating_add(1);
            return Err(SendError::NoRoom);
        };
        *slot = Sent {
            offset,
            outlet,
            value,
            cause,
        };
        self.ledger.kept = self.ledger.kept.saturating_add(1);
        Ok(())
    }

    /// Stops the box for the block, for the breach `refused`, which it returns as a refusal.
    const fn stopped(&mut self, refused: Breach) -> SendError {
        self.ledger.refused = Some(refused);
        SendError::Breach(refused)
    }

    /// The count of own sends at `offset` the send would leave, or why it is refused.
    fn checked(&self, offset: u32, outlet: u16, cause: Cause) -> Result<(u32, u16), Breach> {
        if !self
            .outlets
            .get(usize::from(outlet))
            .is_some_and(|port| port.kind == PortKind::Event)
        {
            return Err(Breach::NotEventOutlet { outlet });
        }
        // A block too long for a `u32` holds every frame a `u32` names.
        if u32::try_from(N).is_ok_and(|frames| offset >= frames) {
            return Err(Breach::PastBlock { offset });
        }
        if let Cause::Received(index) = cause {
            let arrival = self
                .arrivals
                .get(place(index))
                .ok_or(Breach::NoCause { index })?;
            if offset != arrival.offset {
                return Err(Breach::AwayFromCause {
                    offset,
                    cause: arrival.offset,
                });
            }
        }
        if let Some(last) = self.ledger.last
            && offset < last
        {
            return Err(Breach::OutOfOrder {
                offset,
                after: last,
            });
        }
        let own = match cause {
            Cause::Received(index) => {
                let made = self.counts.get(place(index)).copied().unwrap_or(u16::MAX);
                if made >= self.declared.per_event {
                    return Err(Breach::OverDeclared);
                }
                self.ledger.own
            }
            Cause::Own => {
                let (frame, made) = self.ledger.own;
                let made = if frame == offset { made } else { 0 };
                if made >= self.declared.per_frame {
                    return Err(Breach::OverDeclared);
                }
                (offset, made.saturating_add(1))
            }
        };
        Ok(own)
    }

    /// The sends kept so far, in order.
    #[must_use]
    pub fn sent(&self) -> &[Sent] {
        self.room.get(..self.ledger.kept).unwrap_or_default()
    }

    /// The first breach of the contract in the block, if any: what stopped the box.
    #[must_use]
    pub const fn refused(&self) -> Option<Breach> {
        self.ledger.refused
    }

    /// How many sends it lost for want of room ([`SendError::NoRoom`]).
    #[must_use]
    pub const fn lost(&self) -> usize {
        self.ledger.lost
    }
}

#[cfg(test)]
#[path = "inbox_tests.rs"]
mod tests;

/// The place `index` names in a list, past every list's end where a `usize` cannot hold it.
pub(crate) fn place(index: u32) -> usize {
    usize::try_from(index).unwrap_or(usize::MAX)
}
