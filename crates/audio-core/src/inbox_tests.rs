//! Tests of a box's events in a block: each send checked against a refusal worked by hand.

use super::{Arrival, Breach, Cause, Ledger, Outbox, OutboxError, SendError, Sent};
use crate::{Binary64, Declared, PortKind, PortSpec};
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
type Send = (u32, u16, Cause);

/// Two arrivals, at frames 2 and 5.
fn arrivals() -> [Arrival; 2] {
    [Arrival::at(2, 0, value(1.0)), Arrival::at(5, 1, value(2.0))]
}

#[test]
fn keeps_each_send_in_order_with_its_cause() {
    let arrivals = arrivals();
    let mut sends = room(8);
    let mut counts = [0_u16; 2];
    let mut ledger = Ledger::default();
    let mut outbox = Outbox::<8>::given(
        &OUTLETS,
        Declared {
            per_event: 2,
            per_frame: 1,
        },
        &arrivals,
        &mut sends,
        &mut counts,
        &mut ledger,
    )
    .expect("one count per arrival");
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
        outbox.send(2, 1, value(9.0), Cause::Received(0)),
        Ok(()),
        "for the first, again"
    );
    assert_eq!(
        outbox.send(5, 1, value(10.0), Cause::Received(1)),
        Ok(()),
        "for the second, at its frame"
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
                offset: 2,
                outlet: 1,
                value: value(9.0),
                cause: Cause::Received(0)
            },
            Sent {
                offset: 5,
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
    let declared = Declared {
        per_event: 1,
        per_frame: 1,
    };
    // Each refusal, from a fresh outbox after the sends that set it up.
    let cases: [(&[Send], Send, Breach); 9] = [
        (
            &[],
            (0, 0, Cause::Own),
            Breach::NotEventOutlet { outlet: 0 },
        ),
        (
            &[],
            (0, 3, Cause::Own),
            Breach::NotEventOutlet { outlet: 3 },
        ),
        (&[], (8, 1, Cause::Own), Breach::PastBlock { offset: 8 }),
        (
            &[],
            (5, 1, Cause::Received(2)),
            Breach::NoCause { index: 2 },
        ),
        (
            &[],
            (4, 1, Cause::Received(1)),
            Breach::AwayFromCause {
                offset: 4,
                cause: 5,
            },
        ),
        (
            &[],
            (3, 1, Cause::Received(0)),
            Breach::AwayFromCause {
                offset: 3,
                cause: 2,
            },
        ),
        (
            &[(3, 1, Cause::Own)],
            (2, 1, Cause::Received(0)),
            Breach::OutOfOrder {
                offset: 2,
                after: 3,
            },
        ),
        (
            &[(2, 1, Cause::Received(0))],
            (2, 2, Cause::Received(0)),
            Breach::OverDeclared,
        ),
        (
            &[(1, 1, Cause::Own)],
            (1, 2, Cause::Own),
            Breach::OverDeclared,
        ),
    ];
    for (before, (offset, outlet, cause), refused) in cases {
        let mut sends = room(8);
        let mut counts = [0_u16; 2];
        let mut ledger = Ledger::default();
        let mut outbox = Outbox::<8>::given(
            &OUTLETS,
            declared,
            &arrivals,
            &mut sends,
            &mut counts,
            &mut ledger,
        )
        .expect("one count per arrival");
        for &(at, on, why) in before {
            assert_eq!(
                outbox.send(at, on, value(1.0), why),
                Ok(()),
                "{refused:?}: set up"
            );
        }
        assert_eq!(
            outbox.send(offset, outlet, value(3.0), cause),
            Err(SendError::Breach(refused)),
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
fn loses_a_send_past_its_room_and_sends_on() {
    // Room for two sends: the third and fourth lost, the box never stopped for them.
    let arrivals = arrivals();
    let declared = Declared {
        per_event: 1,
        per_frame: 1,
    };
    let mut sends = room(2);
    let mut counts = [0_u16; 2];
    let mut ledger = Ledger::default();
    let mut outbox = Outbox::<8>::given(
        &OUTLETS,
        declared,
        &arrivals,
        &mut sends,
        &mut counts,
        &mut ledger,
    )
    .expect("one count per arrival");
    for (offset, kept) in [(1, Ok(())), (2, Ok(())), (3, Err(SendError::NoRoom))] {
        assert_eq!(
            outbox.send(offset, 1, value(1.0), Cause::Own),
            kept,
            "own at {offset}"
        );
    }
    assert_eq!(
        outbox.send(5, 1, value(1.0), Cause::Received(1)),
        Err(SendError::NoRoom),
        "an answer within its declarations"
    );
    assert_eq!(
        (outbox.refused(), outbox.lost(), outbox.sent().len()),
        (None, 2, 2),
        "lost, not stopped"
    );
    // The contract judges a lost send as a kept one: the order from it, then stopped.
    let breach = SendError::Breach(Breach::OutOfOrder {
        offset: 4,
        after: 5,
    });
    assert_eq!(
        outbox.send(4, 1, value(1.0), Cause::Own),
        Err(breach),
        "before the lost answer"
    );
    assert_eq!(
        outbox.send(6, 1, value(1.0), Cause::Own),
        Err(SendError::Stopped),
        "stopped by the breach"
    );
    assert_eq!(
        (outbox.refused(), outbox.lost()),
        (breach_of(breach), 2),
        "a refusal loses nothing more"
    );
}

#[test]
fn counts_a_lost_send_against_the_box_s_declarations() {
    // A second own send of a frame whose first was lost breaks them.
    let arrivals = arrivals();
    let declared = Declared {
        per_event: 1,
        per_frame: 1,
    };
    let mut sends = room(1);
    let mut counts = [0_u16; 2];
    let mut ledger = Ledger::default();
    let mut outbox = Outbox::<8>::given(
        &OUTLETS,
        declared,
        &arrivals,
        &mut sends,
        &mut counts,
        &mut ledger,
    )
    .expect("one count per arrival");
    assert_eq!(outbox.send(1, 1, value(1.0), Cause::Own), Ok(()), "kept");
    assert_eq!(
        outbox.send(2, 1, value(1.0), Cause::Own),
        Err(SendError::NoRoom),
        "lost"
    );
    assert_eq!(
        outbox.send(2, 1, value(1.0), Cause::Own),
        Err(SendError::Breach(Breach::OverDeclared)),
        "counted though lost"
    );
    // An answer's count too.
    let mut none = room(0);
    let mut answers = [0_u16; 2];
    let mut answered = Ledger::default();
    let mut lost = Outbox::<8>::given(
        &OUTLETS,
        declared,
        &arrivals,
        &mut none,
        &mut answers,
        &mut answered,
    )
    .expect("one count per arrival");
    assert_eq!(
        lost.send(2, 1, value(1.0), Cause::Received(0)),
        Err(SendError::NoRoom),
        "lost"
    );
    assert_eq!(
        lost.send(2, 1, value(1.0), Cause::Received(0)),
        Err(SendError::Breach(Breach::OverDeclared)),
        "a second answer, counted though the first was lost"
    );
}

#[test]
fn counts_the_own_sends_of_each_frame_apart() {
    let mut sends = room(8);
    let mut counts = [0_u16; 0];
    let declared = Declared {
        per_event: 0,
        per_frame: 2,
    };
    let mut ledger = Ledger::default();
    let mut outbox = Outbox::<8>::given(
        &OUTLETS,
        declared,
        &[],
        &mut sends,
        &mut counts,
        &mut ledger,
    )
    .expect("one count per arrival");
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
        Err(SendError::Breach(Breach::OverDeclared)),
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
    // One count for two arrivals, which the crate's own path, unchecked, may be lent: the
    // second's answers have no count, so none is kept (a public outbox refuses such counts,
    // `refuses_fewer_counts_than_arrivals_and_takes_as_many_or_more`).
    let arrivals = arrivals();
    let mut sends = room(8);
    let mut counts = [0_u16; 1];
    let declared = Declared {
        per_event: 4,
        per_frame: 0,
    };
    let mut ledger = Ledger::default();
    let mut outbox = Outbox::<8>::lent(
        &OUTLETS,
        declared,
        &arrivals,
        &mut sends,
        &mut counts,
        &mut ledger,
    );
    assert_eq!(
        outbox.send(2, 1, value(1.0), Cause::Received(0)),
        Ok(()),
        "the first's"
    );
    assert_eq!(
        outbox.send(5, 1, value(1.0), Cause::Received(1)),
        Err(SendError::Breach(Breach::OverDeclared)),
        "the second's"
    );
}

#[test]
fn tells_each_refusal_in_words() {
    let each = [
        (
            SendError::Breach(Breach::NotEventOutlet { outlet: 3 }),
            "outlet 3 is not an event outlet",
        ),
        (
            SendError::Breach(Breach::PastBlock { offset: 9 }),
            "frame 9 is past the block",
        ),
        (
            SendError::Breach(Breach::NoCause { index: 2 }),
            "event 2 was not received in the block",
        ),
        (
            SendError::Breach(Breach::AwayFromCause {
                offset: 1,
                cause: 4,
            }),
            "frame 1 is not its cause's, frame 4",
        ),
        (
            SendError::Breach(Breach::OutOfOrder {
                offset: 2,
                after: 6,
            }),
            "frame 2 is before the last send, at frame 6",
        ),
        (
            SendError::Breach(Breach::OverDeclared),
            "past the events the box declares it sends",
        ),
        (
            SendError::NoRoom,
            "no room left for the send in the block, an engine limit",
        ),
        (SendError::Stopped, "the box was stopped for the block"),
    ];
    for (refused, told) in &each {
        assert_eq!(alloc::format!("{refused}"), *told);
    }
    // Each refusal there, by its place.
    let mut places: alloc::vec::Vec<usize> = each
        .iter()
        .map(|(refused, _)| crate::tests::send_error_place(refused))
        .collect();
    places.sort_unstable();
    assert_eq!(places, (0..8).collect::<alloc::vec::Vec<usize>>());
}

#[test]
fn refuses_fewer_counts_than_arrivals_and_takes_as_many_or_more() {
    // A short `counts` would refuse a lawful answer as past what the box declares (finding
    // C35 of the deep review of block 4 part 3): the outbox is refused instead, naming both
    // lengths, and counts past the arrivals are left untouched.
    let arrivals = arrivals();
    let declared = Declared {
        per_event: 1,
        per_frame: 0,
    };
    let (mut sends, mut ledger) = (room(4), Ledger::default());
    let mut short = [9_u16; 1];
    assert_eq!(
        Outbox::<8>::given(
            &OUTLETS,
            declared,
            &arrivals,
            &mut sends,
            &mut short,
            &mut ledger
        )
        .map(|_| ()),
        Err(OutboxError::FewerCounts {
            counts: 1,
            arrivals: 2
        }),
        "one count for two arrivals"
    );
    assert_eq!(short, [9], "nothing set of a refused outbox");
    assert_eq!(
        alloc::format!(
            "{}",
            OutboxError::FewerCounts {
                counts: 1,
                arrivals: 2
            }
        ),
        "1 answer counts for 2 events received, one per event needed",
    );
    for size in [2_usize, 3] {
        let mut counts = [9_u16; 3];
        let mut outbox = Outbox::<8>::given(
            &OUTLETS,
            declared,
            &arrivals,
            &mut sends,
            counts.get_mut(..size).expect("a size"),
            &mut ledger,
        )
        .expect("as many counts as arrivals, or more");
        assert_eq!(
            outbox.send(5, 1, value(1.0), Cause::Received(1)),
            Ok(()),
            "the last arrival answered with {size} counts"
        );
        assert_eq!(
            outbox.send(5, 1, value(1.0), Cause::Received(1)),
            Err(SendError::Breach(Breach::OverDeclared)),
            "once, as declared"
        );
        assert_eq!(counts[..2], [0, 1], "its counts set afresh and counted");
        assert_eq!(counts[2], 9, "a count past the arrivals untouched");
    }
    let mut none = [0_u16; 0];
    assert!(
        Outbox::<8>::given(&OUTLETS, declared, &[], &mut sends, &mut none, &mut ledger).is_ok(),
        "no arrival, no count"
    );
}

#[test]
fn starts_every_outbox_on_a_fresh_ledger() {
    // A ledger lent again keeps nothing of the block before: neither its sends, its
    // refusal, nor its losses.
    let declared = Declared {
        per_event: 0,
        per_frame: 1,
    };
    let mut ledger = Ledger::default();
    let mut none = [0_u16; 0];
    let mut full = room(1);
    let mut first = Outbox::<8>::given(&OUTLETS, declared, &[], &mut full, &mut none, &mut ledger)
        .expect("no arrival");
    assert_eq!(first.send(1, 1, value(1.0), Cause::Own), Ok(()), "kept");
    assert_eq!(
        first.send(2, 1, value(1.0), Cause::Own),
        Err(SendError::NoRoom),
        "lost"
    );
    assert_eq!(
        first.send(0, 1, value(1.0), Cause::Own),
        Err(SendError::Breach(Breach::OutOfOrder {
            offset: 0,
            after: 2
        })),
        "refused"
    );
    assert_eq!(
        (ledger.kept(), ledger.lost(), ledger.refused()),
        (
            1,
            1,
            Some(Breach::OutOfOrder {
                offset: 0,
                after: 2
            })
        ),
        "what the block left"
    );
    let mut again = room(1);
    let mut second =
        Outbox::<8>::given(&OUTLETS, declared, &[], &mut again, &mut none, &mut ledger)
            .expect("no arrival");
    assert_eq!(
        second.send(0, 1, value(1.0), Cause::Own),
        Ok(()),
        "at frame 0 again"
    );
    assert_eq!(
        (ledger.kept(), ledger.lost(), ledger.refused()),
        (1, 0, None),
        "the second block's alone"
    );
}

#[test]
fn tells_events_apart_by_the_bits_of_their_values() {
    // By its bits (`float_equality_gate` of xtask): a zero's sign counts, and a NaN equals
    // itself.
    let zero = Arrival::at(3, 1, Binary64::new(0.0));
    let negative_zero = Arrival::at(3, 1, Binary64::new(-0.0));
    let nan = Arrival::at(3, 1, Binary64::new(f64::NAN));
    assert_ne!(zero, negative_zero, "an arrival's zero by its sign");
    assert_eq!(nan, nan, "an arrival's NaN by its bits");
    let sent = |value: f64| Sent {
        offset: 2,
        outlet: 0,
        value: Binary64::new(value),
        cause: Cause::Own,
    };
    assert_ne!(sent(0.0_f64), sent(-0.0_f64), "a send's zero by its sign");
    assert_eq!(sent(f64::NAN), sent(f64::NAN), "a send's NaN by its bits");
}

/// The breach `refused` holds, none for a refusal that is no breach: what stopped the box.
const fn breach_of(refused: SendError) -> Option<Breach> {
    if let SendError::Breach(breach) = refused {
        Some(breach)
    } else {
        None
    }
}

/// What a send breaks, by the box contract's rules as decision 25 lists them, each checked
/// apart from the outbox: every rule the send `(offset, outlet, cause)` breaks, in its
/// order, after the lawful sends `before`, in blocks of 8 frames, with [`arrivals`] and
/// [`OUTLETS`], declaring one answer per event and one send of its own a frame.
fn broken_rules(before: &[Send], (offset, outlet, cause): Send) -> alloc::vec::Vec<Breach> {
    let arrivals = arrivals();
    let mut broken = alloc::vec::Vec::new();
    let event_outlet = OUTLETS
        .get(usize::from(outlet))
        .is_some_and(|port| port.kind == PortKind::Event);
    if !event_outlet {
        broken.push(Breach::NotEventOutlet { outlet });
    }
    if offset >= 8 {
        broken.push(Breach::PastBlock { offset });
    }
    if let Cause::Received(index) = cause {
        match arrivals.get(crate::inbox::place(index)) {
            None => broken.push(Breach::NoCause { index }),
            Some(arrival) if arrival.offset() != offset => broken.push(Breach::AwayFromCause {
                offset,
                cause: arrival.offset(),
            }),
            Some(_) => {}
        }
    }
    if let Some(&(last, _, _)) = before.last()
        && offset < last
    {
        broken.push(Breach::OutOfOrder {
            offset,
            after: last,
        });
    }
    let made = before
        .iter()
        .filter(|&&(at, _, why)| match (why, cause) {
            (Cause::Received(one), Cause::Received(other)) => one == other,
            (Cause::Own, Cause::Own) => at == offset,
            _ => false,
        })
        .count();
    if made >= 1 {
        broken.push(Breach::OverDeclared);
    }
    broken
}

#[test]
fn reports_the_first_rule_a_send_breaks_in_the_order_they_are_listed() {
    // Every send of every outlet, frame and cause after each lawful start, against the rules
    // checked apart in the test: the outbox reports the first a send breaks, in the order
    // `Breach` lists them, however many it breaks.
    let starts: [&[Send]; 4] = [
        &[],
        &[(3, 1, Cause::Own)],
        &[(2, 1, Cause::Received(0))],
        &[(5, 2, Cause::Received(1))],
    ];
    let causes = [
        Cause::Own,
        Cause::Received(0),
        Cause::Received(1),
        Cause::Received(2),
    ];
    let arrivals = arrivals();
    let mut several = 0_u32;
    for before in starts {
        for outlet in 0..4_u16 {
            for offset in 0..10_u32 {
                for cause in causes {
                    let send = (offset, outlet, cause);
                    let mut sends = room(8);
                    let mut counts = [0_u16; 2];
                    let mut ledger = Ledger::default();
                    let mut outbox = Outbox::<8>::given(
                        &OUTLETS,
                        Declared {
                            per_event: 1,
                            per_frame: 1,
                        },
                        &arrivals,
                        &mut sends,
                        &mut counts,
                        &mut ledger,
                    )
                    .expect("one count per arrival");
                    for &(at, on, why) in before {
                        assert_eq!(outbox.send(at, on, value(1.0), why), Ok(()), "a start");
                    }
                    let broken = broken_rules(before, send);
                    if broken.len() > 1 {
                        several = several.saturating_add(1);
                    }
                    let expected = broken
                        .first()
                        .map_or(Ok(()), |&first| Err(SendError::Breach(first)));
                    assert_eq!(
                        outbox.send(offset, outlet, value(3.0), cause),
                        expected,
                        "{send:?} after {before:?}, breaking {broken:?}"
                    );
                }
            }
        }
    }
    // The regime the test is for: sends breaking several rules at once. The sweep is
    // exhaustive and `several` is counted by the test's own rules alone, never by the
    // outbox, so its count is a fixed fact of the sweep: 388 of the 640 sends.
    assert_eq!(several, 388, "sends breaking several rules");
}

#[test]
fn converts_each_breach_into_the_send_error_that_carries_it() {
    let each = [
        Breach::NotEventOutlet { outlet: 3 },
        Breach::PastBlock { offset: 9 },
        Breach::NoCause { index: 2 },
        Breach::AwayFromCause {
            offset: 1,
            cause: 4,
        },
        Breach::OutOfOrder {
            offset: 5,
            after: 7,
        },
        Breach::OverDeclared,
    ];
    for breach in each {
        assert_eq!(
            SendError::from(breach),
            SendError::Breach(breach),
            "{breach:?}"
        );
    }
}

#[test]
fn refuses_with_standard_errors_of_no_underlying_cause() {
    // Each is an error of the standard library's kind, as the crate's other error types that
    // implement it (finding C32 of the deep review of block 8 part 1); `Breach` and
    // `BoxTypeMismatch` do not.
    let errors: [&dyn core::error::Error; 4] = [
        &SendError::NoRoom,
        &SendError::Stopped,
        &SendError::Breach(Breach::PastBlock { offset: 64 }),
        &OutboxError::FewerCounts {
            counts: 1,
            arrivals: 2,
        },
    ];
    let words = [
        "no room left for the send in the block, an engine limit",
        "the box was stopped for the block",
        "frame 64 is past the block",
        "1 answer counts for 2 events received, one per event needed",
    ];
    for (error, said) in errors.into_iter().zip(words) {
        assert!(error.source().is_none(), "{error}");
        assert_eq!(alloc::string::ToString::to_string(error), said);
    }
}
