//! Tests of the reference for the order of events: each against an order or a value
//! worked out by hand from decision 4 of `spec/engine-design.md`, on graphs small enough to
//! follow, one of which tells depth-first delivery from breadth-first.

use super::{
    Cable, CascadeError, Cheat, Event, LEVEL, Limit, Overflow, Received, TestBox, Trace, cheated,
    limited, queued, reference,
};
use core::num::NonZeroU64;
use proptest::prelude::*;

/// A box that relays each event it receives `sends` times and sends nothing of itself.
fn relay(sends: u8, cables: &[(usize, u8)]) -> TestBox {
    TestBox {
        sends,
        sends_every: None,
        cables: cables
            .iter()
            .map(|&(to, inlet)| Cable { to, inlet })
            .collect(),
    }
}

/// An event received at `frame` on `inlet`.
const fn at(frame: u64, inlet: u8, value: f64) -> Received {
    Received {
        frame,
        inlet,
        value,
    }
}

/// Each box's samples, from rows written as slices.
fn samples(rows: &[&[f64]]) -> Vec<Vec<f64>> {
    rows.iter().map(|row| row.to_vec()).collect()
}

/// A host event for box `to`.
const fn event(frame: u64, to: usize, inlet: u8, value: f64) -> Event {
    Event {
        frame,
        to,
        inlet,
        value,
    }
}

#[test]
fn delivers_a_message_and_all_it_causes_before_the_next_cable_of_its_outlet() {
    // Box 0 relays to box 1, then straight to box 2; box 1 relays to box 2. Depth first, box
    // 2 hears what box 1 sends (11 · 10 + 1 = 111, on inlet 1) before box 0's own event
    // (11, on inlet 0); breadth first would give it 11 first.
    let boxes = [
        relay(1, &[(1, 0), (2, 0)]),
        relay(1, &[(2, 1)]),
        relay(0, &[]),
    ];
    assert_eq!(
        reference(&boxes, &[event(0, 0, 0, 1.0)], 1),
        Ok(Trace {
            received: vec![
                vec![at(0, 0, 1.0)],
                vec![at(0, 0, 11.0)],
                vec![at(0, 1, 111.0), at(0, 0, 11.0)]
            ],
            samples: samples(&[&[1.0_f64], &[11.0_f64], &[122.0_f64]]),
            deferred: 0,
            dropped: 0,
            unrendered: 0,
            overloaded: 0,
            refused: 0,
        })
    );
}

#[test]
fn delivers_an_outlet_s_cables_in_their_order_in_the_list() {
    // The same graph with box 0's two cables swapped: box 2 now hears box 0 first.
    let boxes = [
        relay(1, &[(2, 0), (1, 0)]),
        relay(1, &[(2, 1)]),
        relay(0, &[]),
    ];
    assert_eq!(
        reference(&boxes, &[event(0, 0, 0, 1.0)], 1).map(|trace| trace.received),
        Ok(vec![
            vec![at(0, 0, 1.0)],
            vec![at(0, 0, 11.0)],
            vec![at(0, 0, 11.0), at(0, 1, 111.0)]
        ])
    );
}

#[test]
fn finishes_each_send_s_cascade_before_a_box_s_next_send() {
    // Box 0 sends twice (11, then 12), each down both cables before the next.
    let boxes = [
        relay(2, &[(1, 0), (2, 0)]),
        relay(1, &[(2, 1)]),
        relay(0, &[]),
    ];
    assert_eq!(
        reference(&boxes, &[event(0, 0, 0, 1.0)], 1).map(|trace| trace.received),
        Ok(vec![
            vec![at(0, 0, 1.0)],
            vec![at(0, 0, 11.0), at(0, 0, 12.0)],
            vec![
                at(0, 1, 111.0),
                at(0, 0, 11.0),
                at(0, 1, 121.0),
                at(0, 0, 12.0)
            ],
        ])
    );
}

#[test]
fn delivers_the_host_s_events_in_its_order_one_before_an_earlier_at_its_frame() {
    // Given out of frame order: frame 1's event first in the list, so the two of frame 0 act
    // at frame 1 after it, 2 before 3, as the engine acts them (finding C23 of the deep review
    // of block 4 part 3).
    let boxes = [relay(0, &[])];
    assert_eq!(
        reference(
            &boxes,
            &[
                event(1, 0, 0, 5.0),
                event(0, 0, 1, 2.0),
                event(0, 0, 0, 3.0)
            ],
            2
        ),
        Ok(Trace {
            received: vec![vec![at(1, 0, 5.0), at(1, 1, 2.0), at(1, 0, 3.0)]],
            samples: samples(&[&[0.0_f64, 10.0_f64]]),
            deferred: 0,
            dropped: 0,
            unrendered: 0,
            overloaded: 0,
            refused: 0,
        })
    );
}

#[test]
fn delivers_what_a_box_sends_at_a_frame_before_the_boxes_after_it_compute_that_frame() {
    // Box 0 sends its sum every 2 frames, at frames 0 and 2, after computing its own sample;
    // box 1 takes it before computing its sample of that frame. Box 0's event at frame 1
    // raises its sum to 3 from frame 1 on.
    let boxes = [
        TestBox {
            sends: 0,
            sends_every: core::num::NonZeroU32::new(2),
            cables: vec![Cable { to: 1, inlet: 0 }],
        },
        relay(0, &[]),
    ];
    assert_eq!(
        reference(&boxes, &[event(1, 0, 0, 3.0)], 4),
        Ok(Trace {
            received: vec![vec![at(1, 0, 3.0)], vec![at(0, 0, 0.0), at(2, 0, 3.0)]],
            samples: samples(&[
                &[0.0_f64, 3.0_f64, 3.0_f64, 3.0_f64],
                &[0.0_f64, 0.0_f64, 3.0_f64, 3.0_f64]
            ]),
            deferred: 0,
            dropped: 0,
            unrendered: 0,
            overloaded: 0,
            refused: 0,
        })
    );
}

#[test]
fn refuses_a_cable_to_its_own_box_or_an_earlier_one() {
    for to in [0, 1] {
        let boxes = [relay(0, &[]), relay(1, &[(to, 0)])];
        assert_eq!(
            reference(&boxes, &[event(0, 1, 0, 1.0)], 1),
            Err(CascadeError::Backward { from: 1, to }),
            "{to}"
        );
    }
}

#[test]
fn refuses_a_cable_or_an_event_to_a_box_the_graph_lacks() {
    assert_eq!(
        reference(&[relay(1, &[(1, 0)])], &[event(0, 0, 0, 1.0)], 1),
        Err(CascadeError::NoBox { to: 1 })
    );
    assert_eq!(
        reference(&[relay(0, &[])], &[event(0, 1, 0, 1.0)], 1),
        Err(CascadeError::NoBox { to: 1 })
    );
}

#[test]
fn refuses_an_event_at_or_past_the_last_frame_it_renders() {
    assert_eq!(
        reference(
            &[relay(0, &[])],
            &[event(0, 0, 0, 1.0), event(2, 0, 0, 1.0)],
            2
        ),
        Err(CascadeError::PastTheEnd { index: 1 })
    );
    assert_eq!(
        reference(&[relay(0, &[])], &[event(1, 0, 0, 1.0)], 2).map(|trace| trace.samples),
        Ok(samples(&[&[0.0_f64, 1.0_f64]]))
    );
}

/// A block of `frames` frames.
fn block(frames: u64) -> NonZeroU64 {
    NonZeroU64::new(frames).expect("a block of at least one frame")
}

/// A graph of up to five test boxes, each relaying 0 to 2 times, sending every 1 to 4
/// frames or not, its cables (up to 3) to later boxes only, on inlet 0 or 1 or its level.
fn graphs() -> impl Strategy<Value = Vec<TestBox>> {
    (1_usize..=5).prop_flat_map(|count| {
        proptest::collection::vec(
            (
                0_u8..=2,
                proptest::option::of(1_u32..=4),
                proptest::collection::vec((0_usize..8, 0_u8..=LEVEL), 0..=3),
            ),
            count,
        )
        .prop_map(move |raw| {
            raw.into_iter()
                .enumerate()
                .map(|(from, (sends, every, cables))| {
                    let later = count
                        .checked_sub(from)
                        .and_then(|left| left.checked_sub(1))
                        .expect("a box of the graph");
                    TestBox {
                        sends,
                        sends_every: every.and_then(core::num::NonZeroU32::new),
                        cables: if later == 0 {
                            Vec::new()
                        } else {
                            cables
                                .into_iter()
                                .map(|(offset, inlet)| Cable {
                                    to: from
                                        .checked_add(1)
                                        .and_then(|next| {
                                            next.checked_add(offset.checked_rem(later)?)
                                        })
                                        .expect("a later box"),
                                    inlet,
                                })
                                .collect()
                        },
                    }
                })
                .collect()
        })
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    /// The order-equivalence of `spec/engine-design.md`'s decision 4 as the engine will
    /// deliver: box by box, each handling its events by frame and then by their path in
    /// the cascade, renders and hears what immediate depth-first recursion does, at every
    /// block.
    #[test]
    fn delivers_box_by_box_what_depth_first_recursion_delivers_at_every_block(
        boxes in graphs(),
        raw in proptest::collection::vec((0_u64..40, 0_usize..5, 0_u8..=LEVEL, 0_u8..8), 0..8),
        frames in 40_u64..=48,
        frames_a_block in proptest::sample::select(vec![1_u64, 2, 3, 5, 8, 16, 64]),
    ) {
        let events: Vec<Event> = raw
            .into_iter()
            .map(|(frame, to, inlet, value)| event(frame, to.checked_rem(boxes.len()).expect("a graph of at least one box"), inlet, f64::from(value)))
            .collect();
        prop_assert_eq!(queued(&boxes, &events, frames, block(frames_a_block)), reference(&boxes, &events, frames));
    }
}

#[test]
fn renders_the_worked_orders_box_by_box_at_any_block() {
    let boxes = [
        relay(2, &[(1, 0), (2, 0)]),
        relay(1, &[(2, 1)]),
        relay(0, &[]),
    ];
    for frames_a_block in [1, 3] {
        assert_eq!(
            queued(&boxes, &[event(0, 0, 0, 1.0)], 2, block(frames_a_block))
                .map(|trace| trace.received),
            Ok(vec![
                vec![at(0, 0, 1.0)],
                vec![at(0, 0, 11.0), at(0, 0, 12.0)],
                vec![
                    at(0, 1, 111.0),
                    at(0, 0, 11.0),
                    at(0, 1, 121.0),
                    at(0, 0, 12.0)
                ],
            ]),
            "{frames_a_block}"
        );
    }
}

#[test]
fn refuses_box_by_box_every_backward_or_missing_cable_and_event_before_it_renders() {
    let one = block(4);
    for to in [0, 1] {
        // Refused though no event takes it: the graph is checked whole.
        assert_eq!(
            queued(&[relay(0, &[]), relay(0, &[(to, 0)])], &[], 1, one),
            Err(CascadeError::Backward { from: 1, to }),
            "{to}"
        );
    }
    assert_eq!(
        queued(&[relay(1, &[(1, 0)])], &[], 1, one),
        Err(CascadeError::NoBox { to: 1 })
    );
    assert_eq!(
        queued(&[relay(0, &[])], &[event(0, 1, 0, 1.0)], 1, one),
        Err(CascadeError::NoBox { to: 1 })
    );
    assert_eq!(
        queued(
            &[relay(0, &[(0, 0)])],
            &[event(0, 0, 0, 1.0), event(2, 0, 0, 1.0)],
            2,
            one
        ),
        Err(CascadeError::PastTheEnd { index: 1 })
    );
}

#[test]
fn tells_traces_apart_by_the_bits_of_their_values() {
    // A zero's sign tells two events and two samples apart, and a NaN equals itself.
    let received = |value: f64| Received {
        frame: 3,
        inlet: 1,
        value,
    };
    let trace = |message: f64, sample: f64| Trace {
        received: vec![vec![received(message)]],
        samples: vec![vec![0.5_f64, sample]],
        deferred: 0,
        dropped: 0,
        unrendered: 0,
        overloaded: 0,
        refused: 0,
    };
    assert_eq!(
        received(f64::NAN),
        received(f64::NAN),
        "a NaN equals itself"
    );
    assert_ne!(received(0.0_f64), received(-0.0_f64), "a zero's sign");
    assert_ne!(
        received(0.0_f64),
        Received {
            frame: 4,
            ..received(0.0_f64)
        },
        "another frame"
    );
    assert_ne!(
        received(0.0_f64),
        Received {
            inlet: 2,
            ..received(0.0_f64)
        },
        "another inlet"
    );
    assert_eq!(trace(f64::NAN, f64::NAN), trace(f64::NAN, f64::NAN), "NaNs");
    assert_ne!(
        trace(0.0_f64, 0.0_f64),
        trace(-0.0_f64, 0.0_f64),
        "a message"
    );
    assert_ne!(
        trace(0.0_f64, 0.0_f64),
        trace(0.0_f64, -0.0_f64),
        "a sample"
    );
    assert_ne!(
        trace(0.0_f64, 0.0_f64),
        Trace {
            samples: vec![vec![0.5_f64, 0.0_f64], vec![]],
            ..trace(0.0_f64, 0.0_f64)
        },
        "a box more"
    );
    for counts in [
        (1, 0, 0, 0, 0),
        (0, 1, 0, 0, 0),
        (0, 0, 1, 0, 0),
        (0, 0, 0, 1, 0),
        (0, 0, 0, 0, 1),
    ] {
        let (deferred, dropped, unrendered, overloaded, refused) = counts;
        assert_ne!(
            trace(0.0_f64, 0.0_f64),
            Trace {
                deferred,
                dropped,
                unrendered,
                overloaded,
                refused,
                ..trace(0.0_f64, 0.0_f64)
            },
            "{counts:?}"
        );
    }
}

/// Decision 4's backlog, worked: boxes 0 and 1 relay the host's two events each to boxes 2
/// and 3, all at frame 3, under a capacity of one box event a frame and a backlog of two.
/// Box 2, first, takes 11 and defers 21 to frame 4; box 3 finds the frame full and defers 31,
/// the second event deferred from frame 3, then overloads 41, the third; at frame 4, box 2
/// takes 21 and box 3 defers 31 again, delivered at frame 5. The backlog counts every box's
/// deferrals from a frame, so that the same events are lost at every block.
#[test]
fn overloads_past_the_backlog_of_the_frame_every_box_defers_from() {
    let boxes = [
        relay(1, &[(2, 0)]),
        relay(1, &[(3, 0)]),
        relay(0, &[]),
        relay(0, &[]),
    ];
    let host = [
        event(3, 0, 0, 1.0),
        event(3, 0, 0, 2.0),
        event(3, 1, 0, 3.0),
        event(3, 1, 0, 4.0),
    ];
    let limit = Some(Limit {
        capacity: 1,
        overflow: Overflow::Defer,
        deferral: 8,
        backlog: 2,
        one_per_inlet: false,
    });
    for frames_a_block in [1, 2, 3, 4, 5, 8] {
        assert_eq!(
            limited(&boxes, &host, 8, block(frames_a_block), limit),
            Ok(Trace {
                received: vec![
                    vec![at(3, 0, 1.0), at(3, 0, 2.0)],
                    vec![at(3, 0, 3.0), at(3, 0, 4.0)],
                    vec![at(3, 0, 11.0), at(4, 0, 21.0)],
                    vec![at(5, 0, 31.0)],
                ],
                samples: samples(&[
                    &[
                        0.0_f64, 0.0_f64, 0.0_f64, 3.0_f64, 3.0_f64, 3.0_f64, 3.0_f64, 3.0_f64
                    ],
                    &[
                        0.0_f64, 0.0_f64, 0.0_f64, 7.0_f64, 7.0_f64, 7.0_f64, 7.0_f64, 7.0_f64
                    ],
                    &[
                        0.0_f64, 0.0_f64, 0.0_f64, 11.0_f64, 32.0_f64, 32.0_f64, 32.0_f64, 32.0_f64
                    ],
                    &[
                        0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64, 31.0_f64, 31.0_f64, 31.0_f64
                    ],
                ]),
                deferred: 3,
                dropped: 0,
                unrendered: 0,
                overloaded: 1,
                refused: 0,
            }),
            "{frames_a_block} frames a block"
        );
    }
}

/// The engine's quota of host events, worked: box 0 relays to box 1, and takes one host
/// event a frame into each inlet. At frame 2 it takes 1 into its first inlet, refuses 2 into
/// the same and takes 3 into its second; it refuses 4 at frame 1 into its first, which took
/// one at a later frame, and takes 5 at frame 3: two refused, at every block.
#[test]
fn refuses_a_host_event_into_an_inlet_that_took_one_at_its_frame_or_later() {
    let boxes = [relay(1, &[(1, 0)]), relay(0, &[])];
    let host = [
        event(2, 0, 0, 1.0),
        event(2, 0, 0, 2.0),
        event(2, 0, 1, 3.0),
        event(1, 0, 0, 4.0),
        event(3, 0, 0, 5.0),
    ];
    let limit = Limit {
        capacity: u64::MAX,
        overflow: Overflow::Defer,
        deferral: u64::MAX,
        backlog: u64::MAX,
        one_per_inlet: true,
    };
    for frames_a_block in [1, 2, 3, 5] {
        assert_eq!(
            limited(&boxes, &host, 5, block(frames_a_block), Some(limit)),
            Ok(Trace {
                received: vec![
                    vec![at(2, 0, 1.0), at(2, 1, 3.0), at(3, 0, 5.0)],
                    vec![at(2, 0, 11.0), at(2, 0, 31.0), at(3, 0, 51.0)],
                ],
                samples: samples(&[
                    &[0.0_f64, 0.0_f64, 4.0_f64, 9.0_f64, 9.0_f64],
                    &[0.0_f64, 0.0_f64, 42.0_f64, 93.0_f64, 93.0_f64],
                ]),
                deferred: 0,
                dropped: 0,
                unrendered: 0,
                overloaded: 0,
                refused: 2,
            }),
            "{frames_a_block} frames a block"
        );
        // Without the quota, every one taken.
        let every = limited(
            &boxes,
            &host,
            5,
            block(frames_a_block),
            Some(Limit {
                one_per_inlet: false,
                ..limit
            }),
        )
        .map(|trace| (trace.refused, trace.received.first().map(Vec::len)));
        assert_eq!(every, Ok((0, Some(5))), "{frames_a_block} frames a block");
    }
}

/// Decision 4's longest deferral, worked: box 0 relays the host's four events at frame 0 to
/// box 1, under a capacity of one box event a frame and at most two deferrals: box 1 takes
/// 11 at frame 0, 21 at frame 1 and 31 at frame 2, and 41, deferred a third time, is
/// overloaded.
#[test]
fn overloads_an_event_deferred_once_past_the_longest_deferral() {
    let boxes = [relay(1, &[(1, 0)]), relay(0, &[])];
    let host = [
        event(0, 0, 0, 1.0),
        event(0, 0, 0, 2.0),
        event(0, 0, 0, 3.0),
        event(0, 0, 0, 4.0),
    ];
    let limit = Some(Limit {
        capacity: 1,
        overflow: Overflow::Defer,
        deferral: 2,
        backlog: u64::MAX,
        one_per_inlet: false,
    });
    for frames_a_block in [1, 2, 3, 4] {
        assert_eq!(
            limited(&boxes, &host, 4, block(frames_a_block), limit),
            Ok(Trace {
                received: vec![
                    vec![at(0, 0, 1.0), at(0, 0, 2.0), at(0, 0, 3.0), at(0, 0, 4.0)],
                    vec![at(0, 0, 11.0), at(1, 0, 21.0), at(2, 0, 31.0)],
                ],
                samples: samples(&[&[10.0_f64; 4], &[11.0_f64, 32.0_f64, 63.0_f64, 63.0_f64]]),
                deferred: 5,
                dropped: 0,
                unrendered: 0,
                overloaded: 1,
                refused: 0,
            }),
            "{frames_a_block} frames a block"
        );
    }
}

/// Decision 592's capacity, worked: box 0 hears the host at frame 0 and relays 11 to boxes 1
/// and 2; a capacity of one box event a frame delivers the first, box by box, and defers the
/// second to frame 1, where it reaches box 2 before the host's event of that frame; dropped,
/// it never reaches it; deferred past the render, it is counted as never delivered.
#[test]
fn defers_a_frame_s_box_events_past_its_capacity_before_the_next_frame_s_host_events() {
    let boxes = [relay(1, &[(1, 0), (2, 0)]), relay(0, &[]), relay(0, &[])];
    let host = [event(0, 0, 0, 1.0), event(1, 2, 0, 5.0)];
    let one = |overflow| {
        Some(Limit {
            capacity: 1,
            overflow,
            deferral: u64::MAX,
            backlog: u64::MAX,
            one_per_inlet: false,
        })
    };
    for frames_a_block in [1, 2, 3] {
        let at_block = block(frames_a_block);
        assert_eq!(
            limited(&boxes, &host, 2, at_block, one(Overflow::Defer)),
            Ok(Trace {
                received: vec![
                    vec![at(0, 0, 1.0)],
                    vec![at(0, 0, 11.0)],
                    vec![at(1, 0, 11.0), at(1, 0, 5.0)],
                ],
                samples: samples(&[
                    &[1.0_f64, 1.0_f64],
                    &[11.0_f64, 11.0_f64],
                    &[0.0_f64, 16.0_f64]
                ]),
                deferred: 1,
                dropped: 0,
                unrendered: 0,
                overloaded: 0,
                refused: 0,
            }),
            "deferred, {frames_a_block}"
        );
        assert_eq!(
            limited(&boxes, &host, 2, at_block, one(Overflow::Drop)),
            Ok(Trace {
                received: vec![
                    vec![at(0, 0, 1.0)],
                    vec![at(0, 0, 11.0)],
                    vec![at(1, 0, 5.0)],
                ],
                samples: samples(&[
                    &[1.0_f64, 1.0_f64],
                    &[11.0_f64, 11.0_f64],
                    &[0.0_f64, 5.0_f64]
                ]),
                deferred: 0,
                dropped: 1,
                unrendered: 0,
                overloaded: 0,
                refused: 0,
            }),
            "dropped, {frames_a_block}"
        );
        assert_eq!(
            limited(&boxes, &host[..1], 1, at_block, one(Overflow::Defer)),
            Ok(Trace {
                received: vec![vec![at(0, 0, 1.0)], vec![at(0, 0, 11.0)], vec![]],
                samples: samples(&[&[1.0_f64], &[11.0_f64], &[0.0_f64]]),
                deferred: 1,
                dropped: 0,
                unrendered: 1,
                overloaded: 0,
                refused: 0,
            }),
            "deferred past the render, {frames_a_block}"
        );
    }
}

/// Decision 592's law: a frame's capacity defers or drops the same box events at every
/// block, so that a render under it does not depend on the engine block; and one no frame
/// reaches changes nothing of the depth-first reference. Over cases drawn deterministically,
/// with a finite longest deferral, a backlog up to the capacity times it, and the per-inlet
/// quota or none (finding C21 of the deep review of the event delivery), counting the cases
/// of each regime, so that the law cannot pass by never reaching one: deferred, dropped,
/// overloaded by age (the backlog not binding), overloaded with the backlog binding, and
/// refused by the quota. Keeps the cheat of a backlog counted per block, refused at some block
/// in a counted share.
/// Whether `alone`, the render under `limit` at one frame a block, overloads by its backlog:
/// more than the same render under an unbounded backlog, so that a backlog that binds is told
/// from one that only could.
fn by_its_backlog(
    boxes: &[TestBox],
    events: &[Event],
    frames: u64,
    limit: Option<Limit>,
    alone: &Trace,
) -> bool {
    let unbounded = limit.map(|limit| Limit {
        backlog: u64::MAX,
        ..limit
    });
    limited(boxes, events, frames, block(1), unbounded)
        .is_ok_and(|trace| alone.overloaded > trace.overloaded)
}

#[test]
fn defers_and_drops_alike_at_every_block() {
    use proptest::strategy::ValueTree as _;
    use proptest::test_runner::TestRunner;
    let cases = (
        graphs(),
        proptest::collection::vec((0_u64..20, 0_usize..5, 0_u8..=1, 0_u8..8), 0..12),
        0_u64..=4,
        proptest::bool::ANY,
        (0_u64..=6, 1_u64..=4, proptest::bool::ANY),
    );
    let mut runner = TestRunner::deterministic();
    // Deferred, dropped, overloaded by age (as many overloads under an unbounded backlog),
    // overloaded with the backlog binding (more overloads than under an unbounded backlog),
    // refused, and the per-block backlog's cheat refused.
    let mut seen = [0_u32; 6];
    let tick = |count: &mut u32| *count = count.saturating_add(1);
    for _ in 0_u32..512 {
        let (boxes, raw, capacity, drop, (deferral, share, one_per_inlet)) =
            cases.new_tree(&mut runner).expect("a case").current();
        let events: Vec<Event> = raw
            .into_iter()
            .map(|(frame, to, inlet, value)| {
                event(
                    frame,
                    to.checked_rem(boxes.len())
                        .expect("a graph of at least one box"),
                    inlet,
                    f64::from(value),
                )
            })
            .collect();
        let overflow = if drop {
            Overflow::Drop
        } else {
            Overflow::Defer
        };
        // A backlog of the full capacity times the deferral, or a quarter of it to all of it.
        let full = capacity.saturating_mul(deferral);
        let backlog = full.saturating_mul(share).div_ceil(4);
        let limit = Some(Limit {
            capacity,
            overflow,
            deferral,
            backlog,
            one_per_inlet,
        });
        let frames = 24;
        let alone = limited(&boxes, &events, frames, block(1), limit).expect("a forward graph");
        let blocks = [2_u64, 3, 5, 8, 16, 64];
        for frames_a_block in blocks {
            assert_eq!(
                limited(&boxes, &events, frames, block(frames_a_block), limit).as_ref(),
                Ok(&alone),
                "{boxes:?} {events:?} {limit:?} at {frames_a_block}"
            );
        }
        let [deferred, dropped, by_age, by_backlog, refused, cheat] = &mut seen;
        if alone.deferred > 0 {
            tick(deferred);
        }
        if alone.dropped > 0 {
            tick(dropped);
        }
        if alone.overloaded > 0 {
            tick(if by_its_backlog(&boxes, &events, frames, limit, &alone) {
                by_backlog
            } else {
                by_age
            });
        }
        if alone.refused > 0 {
            tick(refused);
        }
        if blocks.into_iter().any(|frames_a_block| {
            cheated(
                &boxes,
                &events,
                frames,
                block(frames_a_block),
                limit,
                Cheat::BacklogPerBlock,
            )
            .as_ref()
                != Ok(&alone)
        }) {
            tick(cheat);
        }
        let unlimited = Some(Limit {
            capacity: u64::MAX,
            overflow,
            deferral: u64::MAX,
            backlog: u64::MAX,
            one_per_inlet: false,
        });
        assert_eq!(
            limited(&boxes, &events, frames, block(5), unlimited),
            reference(&boxes, &events, frames),
            "a capacity no frame reaches"
        );
    }
    // Each regime and the cheat in at least 16 of the 512 cases, as the engine's law counts
    // its regimes.
    assert!(seen.iter().all(|&count| count >= 16), "{seen:?}");
}

/// An event into a box's level: received and counted against its frame's capacity, as any
/// box event, and neither summed nor relayed, by the reference and box by box at any block.
/// Box 0 relays the host's 1 into box 1's level (11), then into its port (11); box 1 relays
/// only what reaches its port (111, to box 2). A capacity of two box events a frame is filled
/// at frame 0 by box 1's two, the level's included, so that box 2's is deferred to frame 1.
#[test]
fn receives_an_event_into_a_box_s_level_without_summing_or_relaying_it() {
    let boxes = [
        relay(1, &[(1, LEVEL), (1, 0)]),
        relay(1, &[(2, 0)]),
        relay(0, &[]),
    ];
    let host = [event(0, 0, 0, 1.0)];
    let heard = Trace {
        received: vec![
            vec![at(0, 0, 1.0)],
            vec![at(0, LEVEL, 11.0), at(0, 0, 11.0)],
            vec![at(0, 0, 111.0)],
        ],
        samples: samples(&[
            &[1.0_f64, 1.0_f64],
            &[11.0_f64, 11.0_f64],
            &[111.0_f64, 111.0_f64],
        ]),
        deferred: 0,
        dropped: 0,
        unrendered: 0,
        overloaded: 0,
        refused: 0,
    };
    assert_eq!(
        reference(&boxes, &host, 2),
        Ok(heard.clone()),
        "depth first"
    );
    for frames_a_block in [1, 2] {
        assert_eq!(
            queued(&boxes, &host, 2, block(frames_a_block)),
            Ok(heard.clone()),
            "box by box, {frames_a_block}"
        );
        assert_eq!(
            limited(
                &boxes,
                &host,
                2,
                block(frames_a_block),
                Some(Limit {
                    capacity: 2,
                    overflow: Overflow::Defer,
                    deferral: u64::MAX,
                    backlog: u64::MAX,
                    one_per_inlet: false,
                })
            ),
            Ok(Trace {
                received: vec![
                    vec![at(0, 0, 1.0)],
                    vec![at(0, LEVEL, 11.0), at(0, 0, 11.0)],
                    vec![at(1, 0, 111.0)],
                ],
                samples: samples(&[
                    &[1.0_f64, 1.0_f64],
                    &[11.0_f64, 11.0_f64],
                    &[0.0_f64, 111.0_f64]
                ]),
                deferred: 1,
                dropped: 0,
                unrendered: 0,
                overloaded: 0,
                refused: 0,
            }),
            "the level's event counted, {frames_a_block}"
        );
    }
}

/// The cases of [`refuses_each_kept_cheat_of_its_laws`]: a graph, its host events, a capacity
/// and an overflow.
type CheatCase = (Vec<TestBox>, Vec<Event>, u64, bool);

/// The cases the kept cheats are drawn over, as the laws draw theirs.
fn cheat_cases() -> impl Strategy<Value = CheatCase> {
    (
        graphs(),
        proptest::collection::vec((0_u64..20, 0_usize..5, 0_u8..=LEVEL, 0_u8..8), 0..12),
        0_u64..=4,
        proptest::bool::ANY,
    )
        .prop_map(|(boxes, raw, capacity, drop)| {
            let events = raw
                .into_iter()
                .map(|(frame, to, inlet, value)| {
                    event(
                        frame,
                        to.checked_rem(boxes.len())
                            .expect("a graph of at least one box"),
                        inlet,
                        f64::from(value),
                    )
                })
                .collect();
            (boxes, events, capacity, drop)
        })
}

/// The kept cheats of the reference's two laws (finding C17 of the deep review of block 4
/// part 3): each mistake [`Cheat`] names, which the laws were once shown by hand to refuse,
/// is refused by its law in a counted share of the same cases, so that a later change that
/// weakens a law fails here. The order law (`queued` against the depth-first `reference`)
/// refuses the queue ordered by frame alone, own sends before the host's events and paths
/// ordered by their deepest difference; the block law (`limited` alike at every block)
/// refuses a capacity counted per block and a deferral to the next block, at some block
/// of 2 to 64 frames; and the engine's law refuses deferred events delivered last and the
/// host's events counted against the capacity, which `limited` at one block shows here by
/// differing from itself honest.
#[test]
fn refuses_each_kept_cheat_of_its_laws() {
    const FRAMES: u64 = 24;
    let order = [
        Cheat::ByFrameAlone,
        Cheat::OwnBeforeHost,
        Cheat::DeepestDifference,
    ];
    let blocks = [Cheat::CapacityPerBlock, Cheat::DeferToNextBlock];
    let engine = [Cheat::DeferredLast, Cheat::HostCounted];
    let refused: [core::cell::Cell<u32>; 7] = Default::default();
    let tick = |count: &core::cell::Cell<u32>| count.set(count.get().saturating_add(1));
    let mut runner = crate::runner::runner(512);
    let result = runner.run(&cheat_cases(), |(boxes, events, capacity, drop)| {
        let limit = Some(Limit {
            capacity,
            overflow: if drop {
                Overflow::Drop
            } else {
                Overflow::Defer
            },
            deferral: u64::MAX,
            backlog: u64::MAX,
            one_per_inlet: false,
        });
        let honest = reference(&boxes, &events, FRAMES);
        for (count, cheat) in refused.iter().zip(order) {
            if cheated(&boxes, &events, FRAMES, block(5), None, cheat) != honest {
                tick(count);
            }
        }
        let alone = limited(&boxes, &events, FRAMES, block(1), limit);
        for (count, cheat) in refused.iter().skip(order.len()).zip(blocks) {
            if [2_u64, 3, 5, 8, 16, 64].into_iter().any(|frames_a_block| {
                cheated(&boxes, &events, FRAMES, block(frames_a_block), limit, cheat) != alone
            }) {
                tick(count);
            }
        }
        let skip = order.len().saturating_add(blocks.len());
        for (count, cheat) in refused.iter().skip(skip).zip(engine) {
            if cheated(&boxes, &events, FRAMES, block(1), limit, cheat) != alone {
                tick(count);
            }
        }
        Ok(())
    });
    assert_eq!(result.map_err(|error| error.to_string()), Ok(()));
    // Each cheat refused in at least 16 of the 512 cases, as the engine's law counts its
    // regimes.
    let refused = refused.map(core::cell::Cell::into_inner);
    assert!(refused.iter().all(|&count| count >= 16), "{refused:?}");
}

/// The times an event was deferred are its own, whatever a cheat does to its order: worked by
/// hand, under a capacity of one box event a frame deferred at most one frame. A relay sends
/// two events into box 1 at frames 0 and 1. Honest: one of frame 0's is deferred to frame 1,
/// delivered there before frame 1's two, both deferred; at frame 2 one is delivered and the
/// other, deferred a second time, overloads: 3 deferred, 1 overloaded. With deferred events
/// last, frame 1 delivers one of its own, defers the other and overloads frame 0's, deferred a
/// second time: 2 deferred, 1 overloaded; a count read from the order's key never overloaded
/// it (4 deferred, none overloaded). Two boxes sending their own event into box 2 at frame 0,
/// own sends before the host's: one delivered, the other deferred once, never overloaded as if
/// deferred before (1 deferred, none overloaded, as honest).
#[test]
fn counts_each_event_s_deferrals_whatever_its_order() {
    let limit = Some(Limit {
        capacity: 1,
        overflow: Overflow::Defer,
        deferral: 1,
        backlog: u64::MAX,
        one_per_inlet: false,
    });
    let counts = |trace: Result<Trace, CascadeError>| {
        trace.map(|trace| (trace.deferred, trace.dropped, trace.overloaded))
    };
    let boxes = [relay(1, &[(1, 0), (1, 0)]), relay(0, &[])];
    let host = [event(0, 0, 0, 1.0), event(1, 0, 0, 2.0)];
    assert_eq!(
        counts(limited(&boxes, &host, 4, block(1), limit)),
        Ok((3, 0, 1))
    );
    assert_eq!(
        counts(cheated(
            &boxes,
            &host,
            4,
            block(1),
            limit,
            Cheat::DeferredLast
        )),
        Ok((2, 0, 1))
    );
    let every = core::num::NonZeroU32::new(1);
    let own = |to| TestBox {
        sends: 0,
        sends_every: every,
        cables: vec![Cable { to, inlet: 0 }],
    };
    let senders = [own(2), own(2), relay(0, &[])];
    assert_eq!(
        counts(limited(&senders, &[], 1, block(1), limit)),
        Ok((1, 0, 0))
    );
    assert_eq!(
        counts(cheated(
            &senders,
            &[],
            1,
            block(1),
            limit,
            Cheat::OwnBeforeHost
        )),
        Ok((1, 0, 0))
    );
}

/// The cheat of a deferral to the next block delivers each event deferred past a frame's
/// capacity at the next block's first frame, wherever in its block it was deferred from:
/// worked by hand on the graph of
/// `defers_a_frame_s_box_events_past_its_capacity_before_the_next_frame_s_host_events`, at
/// a block of 3 frames, where box 2's event deferred from frame 0 comes at frame 3, never at
/// frame 1 as decision 4 delivers it, nor lost to a frame the next block never reaches.
#[test]
fn delivers_an_event_the_cheat_defers_at_the_next_block_s_first_frame() {
    let boxes = [relay(1, &[(1, 0), (2, 0)]), relay(0, &[]), relay(0, &[])];
    let host = [event(0, 0, 0, 1.0), event(1, 2, 0, 5.0)];
    let limit = Some(Limit {
        capacity: 1,
        overflow: Overflow::Defer,
        deferral: u64::MAX,
        backlog: u64::MAX,
        one_per_inlet: false,
    });
    assert_eq!(
        cheated(&boxes, &host, 4, block(3), limit, Cheat::DeferToNextBlock),
        Ok(Trace {
            received: vec![
                vec![at(0, 0, 1.0)],
                vec![at(0, 0, 11.0)],
                vec![at(1, 0, 5.0), at(3, 0, 11.0)],
            ],
            samples: samples(&[
                &[1.0_f64, 1.0_f64, 1.0_f64, 1.0_f64],
                &[11.0_f64, 11.0_f64, 11.0_f64, 11.0_f64],
                &[0.0_f64, 5.0_f64, 5.0_f64, 16.0_f64]
            ]),
            deferred: 1,
            dropped: 0,
            unrendered: 0,
            overloaded: 0,
            refused: 0,
        })
    );
}
