//! Tests of a box's events in a block: each send checked against a refusal worked by hand.

use super::{Arrival, Cause, Outbox, SendError, Sent};
use crate::{Binary64, Emitter, PortKind, PortSpec};
use alloc::borrow::Cow;

/// A port of kind `kind`.
const fn port(kind: PortKind) -> PortSpec {
    PortSpec {
        name: Cow::Borrowed("p"),
        description: Cow::Borrowed("a test port"),
        kind,
    }
}

/// Outlets: a signal, then two of events.
static OUTLETS: [PortSpec; 3] = [
    port(PortKind::Signal),
    port(PortKind::Event),
    port(PortKind::Event),
];

/// A value.
const fn value(of: f64) -> Binary64 {
    Binary64::new(of)
}

/// A room of `size` unwritten sends.
fn room(size: usize) -> alloc::vec::Vec<Sent> {
    (0..size).map(|_| Sent::UNWRITTEN).collect()
}

/// A send: its frame, its outlet and its cause.
type Send = (usize, usize, Cause);

/// Two arrivals, at frames 2 and 5.
fn arrivals() -> [Arrival; 2] {
    [Arrival::at(2, 0, value(1.0)), Arrival::at(5, 1, value(2.0))]
}

#[test]
fn keeps_each_send_in_order_with_its_cause() {
    let arrivals = arrivals();
    let mut sends = room(8);
    let mut counts = [0_u16; 2];
    let mut outbox = Outbox::<8>::given(
        &OUTLETS,
        Emitter {
            per_event: 2,
            per_frame: 1,
        },
        &arrivals,
        &mut sends,
        &mut counts,
    );
    assert_eq!(
        outbox.send(0, 1, value(7.0), Cause::Own),
        Ok(()),
        "of its own at 0"
    );
    assert_eq!(
        outbox.send(2, 2, value(8.0), Cause::Received(0)),
        Ok(()),
        "for the first, at its frame"
    );
    assert_eq!(
        outbox.send(3, 1, value(9.0), Cause::Received(0)),
        Ok(()),
        "for the first, later"
    );
    assert_eq!(
        outbox.send(7, 1, value(10.0), Cause::Received(1)),
        Ok(()),
        "for the second, later"
    );
    assert_eq!(outbox.refused(), None, "nothing refused");
    assert_eq!(
        outbox.sent(),
        [
            Sent {
                offset: 0,
                outlet: 1,
                value: value(7.0),
                cause: Cause::Own
            },
            Sent {
                offset: 2,
                outlet: 2,
                value: value(8.0),
                cause: Cause::Received(0)
            },
            Sent {
                offset: 3,
                outlet: 1,
                value: value(9.0),
                cause: Cause::Received(0)
            },
            Sent {
                offset: 7,
                outlet: 1,
                value: value(10.0),
                cause: Cause::Received(1)
            },
        ]
    );
}

#[test]
fn refuses_each_send_the_box_contract_forbids_and_stops_the_box() {
    let arrivals = arrivals();
    let declared = Emitter {
        per_event: 1,
        per_frame: 1,
    };
    // Each refusal, from a fresh outbox after the sends that set it up.
    let cases: [(&[Send], Send, SendError); 9] = [
        (
            &[],
            (0, 0, Cause::Own),
            SendError::NotEventOutlet { outlet: 0 },
        ),
        (
            &[],
            (0, 3, Cause::Own),
            SendError::NotEventOutlet { outlet: 3 },
        ),
        (&[], (8, 1, Cause::Own), SendError::PastBlock { offset: 8 }),
        (
            &[],
            (5, 1, Cause::Received(2)),
            SendError::NoCause { index: 2 },
        ),
        (
            &[],
            (4, 1, Cause::Received(1)),
            SendError::BeforeCause {
                offset: 4,
                cause: 5,
            },
        ),
        (
            &[(3, 1, Cause::Own)],
            (2, 1, Cause::Received(0)),
            SendError::OutOfOrder {
                offset: 2,
                after: 3,
            },
        ),
        (
            &[(2, 1, Cause::Received(0))],
            (2, 2, Cause::Received(0)),
            SendError::OverDeclared,
        ),
        (
            &[(1, 1, Cause::Own)],
            (1, 2, Cause::Own),
            SendError::OverDeclared,
        ),
        (
            &[(1, 1, Cause::Own), (2, 1, Cause::Own)],
            (3, 1, Cause::Own),
            SendError::OverDeclared,
        ),
    ];
    for (before, (offset, outlet, cause), refused) in cases {
        // Three sends of room, so that the last case is refused by its room, not its counts.
        let room_for = if before.len() == 2 { 2 } else { 8 };
        let mut sends = room(room_for);
        let mut counts = [0_u16; 2];
        let mut outbox = Outbox::<8>::given(&OUTLETS, declared, &arrivals, &mut sends, &mut counts);
        for &(at, on, why) in before {
            assert_eq!(
                outbox.send(at, on, value(1.0), why),
                Ok(()),
                "{refused:?}: set up"
            );
        }
        assert_eq!(
            outbox.send(offset, outlet, value(3.0), cause),
            Err(refused),
            "{refused:?}"
        );
        assert_eq!(outbox.refused(), Some(refused), "{refused:?}: told");
        assert_eq!(
            outbox.sent().len(),
            before.len(),
            "{refused:?}: nothing more kept"
        );
        // Stopped for the block: a send that was allowed is refused now.
        assert_eq!(
            outbox.send(7, 1, value(4.0), Cause::Received(1)),
            Err(SendError::Stopped),
            "{refused:?}: stopped"
        );
        assert_eq!(
            outbox.refused(),
            Some(refused),
            "{refused:?}: the first refusal kept"
        );
    }
}

#[test]
fn counts_the_own_sends_of_each_frame_apart() {
    let mut sends = room(8);
    let mut counts = [0_u16; 0];
    let declared = Emitter {
        per_event: 0,
        per_frame: 2,
    };
    let mut outbox = Outbox::<8>::given(&OUTLETS, declared, &[], &mut sends, &mut counts);
    for offset in [0, 0, 1, 1, 6] {
        assert_eq!(
            outbox.send(offset, 1, value(1.0), Cause::Own),
            Ok(()),
            "{offset}"
        );
    }
    assert_eq!(
        outbox.send(6, 2, value(1.0), Cause::Own),
        Ok(()),
        "a second at 6"
    );
    assert_eq!(
        outbox.send(6, 1, value(1.0), Cause::Own),
        Err(SendError::OverDeclared),
        "a third at 6"
    );
}

#[test]
fn reads_an_arrival_as_given() {
    let arrival = Arrival::at(3, 4, value(-2.5));
    assert_eq!(
        (arrival.offset(), arrival.inlet(), arrival.value()),
        (3, 4, value(-2.5))
    );
}

#[test]
fn refuses_an_answer_past_the_counts_the_plan_gave() {
    // One count for two arrivals: the second's answers have no count, so none is kept.
    let arrivals = arrivals();
    let mut sends = room(8);
    let mut counts = [0_u16; 1];
    let declared = Emitter {
        per_event: 4,
        per_frame: 0,
    };
    let mut outbox = Outbox::<8>::given(&OUTLETS, declared, &arrivals, &mut sends, &mut counts);
    assert_eq!(
        outbox.send(2, 1, value(1.0), Cause::Received(0)),
        Ok(()),
        "the first's"
    );
    assert_eq!(
        outbox.send(5, 1, value(1.0), Cause::Received(1)),
        Err(SendError::OverDeclared),
        "the second's"
    );
}

#[test]
fn tells_each_refusal_in_words() {
    for (refused, told) in [
        (
            SendError::NotEventOutlet { outlet: 3 },
            "outlet 3 is no event outlet",
        ),
        (
            SendError::PastBlock { offset: 9 },
            "frame 9 is past the block",
        ),
        (
            SendError::NoCause { index: 2 },
            "event 2 was not received in the block",
        ),
        (
            SendError::BeforeCause {
                offset: 1,
                cause: 4,
            },
            "frame 1 is before its cause, at frame 4",
        ),
        (
            SendError::OutOfOrder {
                offset: 2,
                after: 6,
            },
            "frame 2 is before the last send, at frame 6",
        ),
        (
            SendError::OverDeclared,
            "past the events the box declares it sends",
        ),
        (SendError::Stopped, "the box was stopped for the block"),
    ] {
        assert_eq!(alloc::format!("{refused}"), told);
    }
}
