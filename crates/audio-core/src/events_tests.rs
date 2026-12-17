//! Tests of a frame's worst case of box events, each against a count worked by hand.

use super::{Declared, Reach, worst_case};
use alloc::vec::Vec;

/// A cable into an event inlet.
const IN: Reach = Reach::Inlet;

/// A box that sends `per_frame` events of its own at a frame and `per_event` for each it
/// receives.
const fn declared(per_event: u16, per_frame: u16) -> Declared {
    Declared {
        per_event,
        per_frame,
    }
}

#[test]
fn counts_nothing_where_no_box_sends() {
    assert_eq!(worst_case(&[], &[]), 0, "no box");
    assert_eq!(
        worst_case(&[declared(4, 0), declared(4, 0)], &[(0, 1, IN)]),
        0,
        "boxes that only answer, with nothing to answer"
    );
}

#[test]
fn counts_each_cable_of_a_chain_by_what_its_box_sends() {
    // Box 0 sends 2 of its own; box 1 answers each with 3 (6) and adds 1 of its own (7);
    // box 2 hears 7 and answers each with 5 (35): 2 + 7 + 35 events cross a cable.
    let boxes = [
        declared(9, 2),
        declared(3, 1),
        declared(5, 0),
        declared(0, 0),
    ];
    assert_eq!(
        worst_case(&boxes, &[(0, 1, IN), (1, 2, IN), (2, 3, IN)]),
        44
    );
}

#[test]
fn counts_every_cable_of_a_fan_out_once_per_event_sent() {
    // Box 0 sends 3 down two cables to box 1 and one to box 2: 6 reach box 1, 3 box 2;
    // box 1 answers each of its 6 twice, to box 2 (12): 6 + 3 + 12.
    let boxes = [declared(0, 3), declared(2, 0), declared(0, 0)];
    let cables = [(0, 1, IN), (0, 2, IN), (1, 2, IN), (0, 1, IN)];
    assert_eq!(worst_case(&boxes, &cables), 21);
    // The list's order changes nothing: the pass follows the boxes' order.
    let mut reversed = cables;
    reversed.reverse();
    assert_eq!(worst_case(&boxes, &reversed), 21, "reversed");
}

#[test]
fn saturates_rather_than_wrapping() {
    // Each box answers every event 65,535 times: past 2^64 by the fifth box (65,535^5 is
    // about 1.2 · 10^24), so the count stays at the largest one.
    let boxes = [
        declared(0, 1),
        declared(u16::MAX, 0),
        declared(u16::MAX, 0),
        declared(u16::MAX, 0),
        declared(u16::MAX, 0),
        declared(u16::MAX, 0),
        declared(0, 0),
    ];
    let chain: Vec<(usize, usize, Reach)> = (0..6).map(|from| (from, from + 1, IN)).collect();
    assert_eq!(worst_case(&boxes, &chain), u64::MAX);
}

#[test]
fn counts_a_cable_that_is_not_forward_as_carrying_nothing_further() {
    // A plan gives only forward cables; one to its own box, an earlier one or none still
    // counts the events it carries, which reach no box that answers after.
    let boxes = [declared(7, 1), declared(7, 1)];
    assert_eq!(worst_case(&boxes, &[(1, 0, IN)]), 1, "backward");
    assert_eq!(worst_case(&boxes, &[(1, 1, IN)]), 1, "to its own box");
    assert_eq!(worst_case(&boxes, &[(0, 5, IN)]), 1, "to no box");
    assert_eq!(worst_case(&boxes, &[(5, 0, IN)]), 0, "from no box");
}

#[test]
fn counts_a_cable_into_a_parameter_once_never_as_heard() {
    // Box 0 sends 1 of its own into box 1's parameter, counted once; box 1, which would answer
    // each event 8 times, hears none, so its cable to box 2 carries nothing: 1. The same cable
    // into an event inlet is answered: 1 + 8 (finding C74 of the deep review of block 4
    // part 3).
    let boxes = [declared(0, 1), declared(8, 0), declared(0, 0)];
    assert_eq!(
        worst_case(&boxes, &[(0, 1, Reach::Parameter), (1, 2, IN)]),
        1,
        "into a parameter"
    );
    assert_eq!(
        worst_case(&boxes, &[(0, 1, IN), (1, 2, IN)]),
        9,
        "into an inlet"
    );
}
