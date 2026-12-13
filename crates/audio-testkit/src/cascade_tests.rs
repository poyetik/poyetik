//! Tests of the reference for the order of messages: each against an order or a value
//! worked out by hand from decision 4 of `spec/engine-design.md`, on graphs small enough to
//! follow, one of which tells depth-first delivery from breadth-first.

use super::{Cable, CascadeError, Event, Received, TestBox, Trace, reference};

/// A box that relays each message it receives `sends` times and emits nothing of itself.
fn relay(sends: u8, cables: &[(usize, u8)]) -> TestBox {
    TestBox {
        sends,
        emits_every: None,
        cables: cables
            .iter()
            .map(|&(to, inlet)| Cable { to, inlet })
            .collect(),
    }
}

/// A message received at `frame` on `inlet`.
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
    // 2 hears what box 1 sends (11 · 10 + 1 = 111, on inlet 1) before box 0's own message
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
fn delivers_the_host_s_events_by_frame_and_in_its_order_within_one() {
    // Given out of frame order: frame 1's event first in the list. Within frame 0, 2 before 3.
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
            received: vec![vec![at(0, 1, 2.0), at(0, 0, 3.0), at(1, 0, 5.0)]],
            samples: samples(&[&[5.0_f64, 10.0_f64]])
        })
    );
}

#[test]
fn delivers_what_a_box_emits_at_a_frame_before_the_boxes_after_it_compute_that_frame() {
    // Box 0 emits its sum every 2 frames, at frames 0 and 2, after computing its own sample;
    // box 1 takes it before computing its sample of that frame. Box 0's event at frame 1
    // raises its sum to 3 from frame 1 on.
    let boxes = [
        TestBox {
            sends: 0,
            emits_every: core::num::NonZeroU32::new(2),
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
