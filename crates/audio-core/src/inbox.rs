//! A box's events in a block: those it received, and the outbox its sends go through
//! (`spec/engine-design.md`, decision 25, "Events in a box's bodies").

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

use core::fmt;

use crate::host::Raw as _;
use crate::{Binary64, Emitter, PortKind, PortSpec};

/// An event a box received in a block: at a frame of the block, on one of its inlets. Two are
/// equal when every field is, the value by its bits ([`crate::Change`]'s identity rule).
#[derive(Debug, Clone, Copy)]
pub struct Arrival {
    /// Its frame, counted from the block's first.
    offset: usize,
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
    pub const fn at(offset: usize, inlet: u16, value: Binary64) -> Self {
        Self {
            offset,
            inlet,
            value,
        }
    }

    /// Its frame, counted from the block's first.
    #[must_use]
    pub const fn offset(self) -> usize {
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
    Received(usize),
    /// Of its own.
    Own,
}

/// An event a box sent in a block, as its outbox keeps it.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct Sent {
    /// Its frame, counted from the block's first.
    pub offset: usize,
    /// The event outlet it leaves by.
    pub outlet: usize,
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

/// Why an outbox refused a send: the box is stopped for the block, and the plan reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SendError {
    /// The outlet is not an event outlet of the box, or the box has none of that number.
    NotEventOutlet {
        /// The outlet named.
        outlet: usize,
    },
    /// The frame is past the block's last.
    PastBlock {
        /// The frame named.
        offset: usize,
    },
    /// The cause is no event the box received in the block.
    NoCause {
        /// The place named among the block's arrivals.
        index: usize,
    },
    /// An answer's frame is not its cause's: an event answers at its cause's frame, never into
    /// the past nor later, so that the worst case of a frame bounds what it delivers at every
    /// engine block (decision 4); a box delaying events sends them as its own, declared per
    /// frame.
    AwayFromCause {
        /// The frame named.
        offset: usize,
        /// Its cause's frame.
        cause: usize,
    },
    /// The frame is before the last send's: a box sends in frame order.
    OutOfOrder {
        /// The frame named.
        offset: usize,
        /// The last send's frame.
        after: usize,
    },
    /// The send is past what the box declares it sends per event received or of its own at a
    /// frame.
    OverDeclared,
    /// The send keeps the box contract, but the room the plan gave the box's sends in the block
    /// is full: an engine limit, never a breach. The send is lost and counted as an overload
    /// ([`crate::EventReport::overloaded`]), and the box is not stopped.
    NoRoom,
    /// An earlier send of the block was refused: the box sends nothing more in it.
    Stopped,
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::NotEventOutlet { outlet } => write!(f, "outlet {outlet} is no event outlet"),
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
            Self::NoRoom => f.write_str("no room left for the send in the block, an engine limit"),
            Self::Stopped => f.write_str("the box was stopped for the block"),
        }
    }
}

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
    own: (usize, u16),
    /// Its first refusal, if any.
    refused: Option<SendError>,
    /// The frame of its last send that kept the contract, kept or lost.
    last: Option<usize>,
    /// How many sends it lost for want of room.
    lost: usize,
}

impl Ledger {
    /// How many sends were kept, the first of the room lent with it.
    #[must_use]
    pub const fn kept(&self) -> usize {
        self.kept
    }

    /// The first send refused in the block, if any.
    #[must_use]
    pub const fn refused(&self) -> Option<SendError> {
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
    declared: Emitter,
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
        declared: Emitter,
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
        declared: Emitter,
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
    /// The first [`SendError`] the send breaks, in the order its variants are listed, and
    /// [`SendError::Stopped`] once one of the contract's was: nothing is kept of a refused
    /// send. [`SendError::NoRoom`] stops nothing.
    pub fn send(
        &mut self,
        offset: usize,
        outlet: usize,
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
                .get_mut(index)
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

    /// Stops the box for the block, refused by `refused`, which it returns.
    const fn stopped(&mut self, refused: SendError) -> SendError {
        self.ledger.refused = Some(refused);
        refused
    }

    /// The count of own sends at `offset` the send would leave, or why it is refused.
    fn checked(
        &self,
        offset: usize,
        outlet: usize,
        cause: Cause,
    ) -> Result<(usize, u16), SendError> {
        if !self
            .outlets
            .get(outlet)
            .is_some_and(|port| port.kind == PortKind::Event)
        {
            return Err(SendError::NotEventOutlet { outlet });
        }
        if offset >= N {
            return Err(SendError::PastBlock { offset });
        }
        if let Cause::Received(index) = cause {
            let arrival = self
                .arrivals
                .get(index)
                .ok_or(SendError::NoCause { index })?;
            if offset != arrival.offset {
                return Err(SendError::AwayFromCause {
                    offset,
                    cause: arrival.offset,
                });
            }
        }
        if let Some(last) = self.ledger.last
            && offset < last
        {
            return Err(SendError::OutOfOrder {
                offset,
                after: last,
            });
        }
        let own = match cause {
            Cause::Received(index) => {
                let made = self.counts.get(index).copied().unwrap_or(u16::MAX);
                if made >= self.declared.per_event {
                    return Err(SendError::OverDeclared);
                }
                self.ledger.own
            }
            Cause::Own => {
                let (frame, made) = self.ledger.own;
                let made = if frame == offset { made } else { 0 };
                if made >= self.declared.per_frame {
                    return Err(SendError::OverDeclared);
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

    /// The first send refused in the block, if any.
    #[must_use]
    pub const fn refused(&self) -> Option<SendError> {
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
