//! Tests of the delivery of events: the order of paths, the capacity, and a box's admission,
//! each against values worked by hand.

use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Ordering;

use super::{
    Admitted, Arena, Bounded, Counts, Deferrals, Delivery, EventBudget, EventCapacity,
    EventOverflow, EventReport, ITEM_BYTES, LARGEST_OFFERED, Limits, PastBudget,
    QUEUED_EVENT_BYTES, QUEUED_EVENT_SIZE, Queued, Sizes, admit, cause_of, filled, limits_of,
    order, past, refused, room_for, sizes,
};
use crate::host::Raw as _;
use crate::{Binary64, Cause, DEFAULT_CEILING_BYTES, Sent};

#[test]
fn orders_paths_by_their_steps_from_the_root() {
    let mut arena = Arena::with_room(16).expect("a room");
    let first = arena.host(0).expect("room");
    let second = arena.host(1).expect("room");
    let own = arena.own(0, 0).expect("room");
    let to_one = arena.sent(first, 0, 1).expect("room");
    let to_two = arena.sent(first, 1, 0).expect("room");
    let deep = arena.sent(to_one, 0, 0).expect("room");
    let late = arena.sent(second, 0, 0).expect("room");
    // Host events by their place, every host cascade before a box's own send.
    assert_eq!(arena.order(first, second), Ordering::Less, "host places");
    assert_eq!(arena.order(second, own), Ordering::Less, "own after host");
    // A send's place first, then its cable's.
    assert_eq!(
        arena.order(to_one, to_two),
        Ordering::Less,
        "send 0 cable 1 before send 1 cable 0"
    );
    // A path before every path it opens, and a deep one by its topmost difference.
    assert_eq!(
        arena.order(first, to_one),
        Ordering::Less,
        "a cause before its sends"
    );
    assert_eq!(
        arena.order(to_one, deep),
        Ordering::Less,
        "a cause before its sends' sends"
    );
    assert_eq!(
        arena.order(deep, to_two),
        Ordering::Less,
        "the topmost difference decides"
    );
    assert_eq!(
        arena.order(to_two, deep),
        Ordering::Greater,
        "and both ways"
    );
    assert_eq!(
        arena.order(deep, late),
        Ordering::Less,
        "the root decides first"
    );
    assert_eq!(arena.order(late, deep), Ordering::Greater, "both ways");
    assert_eq!(arena.order(deep, deep), Ordering::Equal, "itself");
}

#[test]
fn keeps_a_copied_path_s_order() {
    let mut old = Arena::with_room(8).expect("a room");
    let root = old.host(3).expect("room");
    let one = old.sent(root, 1, 0).expect("room");
    let leaf = old.sent(one, 0, 2).expect("room");
    let mut new = Arena::with_room(8).expect("a room");
    let copy = new
        .copied(&old, leaf, &mut Bounded::with_room(3).expect("a room"))
        .expect("room");
    let other = new.host(3).expect("room");
    let below = new.sent(other, 1, 0).expect("room");
    let sibling = new.sent(below, 0, 1).expect("room");
    let after = new.sent(below, 0, 3).expect("room");
    assert_eq!(
        new.order(copy, sibling),
        Ordering::Greater,
        "cable 2 after cable 1"
    );
    assert_eq!(
        new.order(copy, after),
        Ordering::Less,
        "cable 2 before cable 3"
    );
    assert_eq!(
        new.order(below, copy),
        Ordering::Less,
        "its cause, made apart, before it"
    );
    assert_eq!(new.entries.len(), 7, "three steps copied");
}

#[test]
fn refuses_an_entry_past_its_room() {
    let mut arena = Arena::with_room(2).expect("a room");
    let root = arena.host(0).expect("room");
    assert_eq!(arena.sent(root, 0, 0), Some(1), "the second");
    assert_eq!(arena.sent(root, 0, 1), None, "the third");
    arena.clear();
    assert_eq!(
        arena.host(0),
        Some(0),
        "room again once cleared, from the first"
    );
    let mut small = Arena::with_room(1).expect("a room");
    assert_eq!(
        small
            .copied(&arena, 0, &mut Bounded::with_room(1).expect("a room"))
            .map(|_| ()),
        Some(()),
        "a root copied"
    );
    assert_eq!(
        small.copied(&arena, 0, &mut Bounded::with_room(1).expect("a room")),
        None,
        "no room for a second"
    );
}

#[test]
fn takes_its_capacity_from_the_worst_case_or_the_patch() {
    let auto = Delivery::default();
    assert_eq!(
        Delivery::of(
            EventCapacity::Auto {
                ceiling: DEFAULT_CEILING_BYTES
            },
            EventOverflow::Defer,
            1_000
        ),
        Ok(auto),
        "the default, written out"
    );
    assert_eq!(auto.capacity_for(0), 0, "no box event, no capacity");
    assert_eq!(auto.capacity_for(37), 37, "the worst case");
    assert_eq!(
        auto.capacity_for(1_024),
        1_024,
        "the ceiling's, 32 KiB of 32 bytes"
    );
    assert_eq!(auto.capacity_for(1_025), 1_024, "capped");
    assert_eq!(auto.capacity_for(u64::MAX), 1_024, "capped, however large");
    let small = Delivery {
        capacity: EventCapacity::Auto { ceiling: 100 },
        ..auto
    };
    assert_eq!(small.capacity_for(9), 3, "100 bytes hold three");
    // The ceiling's capacity rounds down, from no event below 32 bytes to 65,535 at the
    // largest ceiling (finding C12 of the deep review of the event delivery).
    for (ceiling, capacity) in [
        (0, 0),
        (31, 0),
        (32, 1),
        (2_097_120, 65_535),
        (2_097_151, 65_535),
    ] {
        let set = Delivery {
            capacity: EventCapacity::Auto { ceiling },
            ..auto
        };
        assert_eq!(set.capacity_for(u64::MAX), capacity, "{ceiling}");
    }
    let fixed = Delivery {
        capacity: EventCapacity::Fixed(5),
        ..auto
    };
    assert_eq!(
        (fixed.capacity_for(0), fixed.capacity_for(9)),
        (5, 5),
        "fixed"
    );
    // 1 ms, rounded up to a whole frame: ceil(hz / 1,000), exact at the rates that are
    // multiples of 1,000, rounded up at 44.1 kHz and at 999 Hz.
    for (hz, frames) in [
        (48_000, 48),
        (44_100, 45),
        (8_000, 8),
        (384_000, 384),
        (999, 1),
    ] {
        assert_eq!(auto.deferral_frames(hz), frames, "{hz} Hz");
    }
}

/// A box event to box 0 at `frame`, of path `path` and value `value`.
fn event(frame: u64, path: u32, value: f64) -> Queued {
    Queued {
        frame,
        value: Binary64::new(value),
        path,
        to: 0,
        inlet: 0,
        deferrals: 0,
        host: false,
    }
}

/// An admission's arrivals as (offset, value), the events carried past the block as (frame,
/// deferrals), and its report.
type Admission = (Vec<(u32, f64)>, Vec<(u64, u64)>, EventReport);

/// The admission of `mine` over frames 10 to 13 under `limits`, with `carried` held before:
/// the arrivals as (offset, value), the events carried past the block as (frame, deferrals), and
/// the report.
fn admitted(
    arena: &Arena,
    mine: &[Queued],
    limits: Limits,
    counts: &mut [(u64, u64); 3],
) -> Admission {
    let (admission, operations) = admitted_in(arena, mine, limits, counts, 16);
    assert_eq!(
        operations, 0,
        "an admission within its rooms touches no heap"
    );
    admission
}

/// An empty buffer of room for `count` items.
fn room<T>(count: usize) -> Bounded<T> {
    Bounded::with_room(count).expect("a room")
}

/// The admission of [`admitted`], its three buffers of deferred events of room `deferred`,
/// with the heap operations the admission itself made.
fn admitted_in(
    arena: &Arena,
    mine: &[Queued],
    limits: Limits,
    counts: &mut [(u64, u64); 3],
    deferred: usize,
) -> (Admission, usize) {
    let mut taken = Admitted {
        arrivals: Vec::with_capacity(16),
        causes: Vec::with_capacity(16),
    };
    let mut deferrals = Deferrals {
        later: room(deferred),
        next: room(deferred),
        carried: room(deferred),
    };
    let mut report = EventReport::default();
    let ((), operations) = alloc_counter::heap_operations_during(|| {
        admit(
            arena,
            mine,
            (10, 13),
            counts,
            limits,
            &mut taken,
            &mut deferrals,
            &mut report,
        );
    })
    .expect("counting");
    let admission = (
        taken
            .arrivals
            .iter()
            .map(|arrival| (arrival.offset(), arrival.value().raw()))
            .collect(),
        deferrals
            .carried
            .as_slice()
            .iter()
            .map(|event| (event.frame, u64::from(event.deferrals)))
            .collect(),
        report,
    );
    (admission, operations)
}

/// Deferred events of room 1 given three at the block's last frame, under a backlog of 4 that
/// would let them pass, keep one, carried, and count two as overloads, never growing (finding
/// C26 of the deep review of the event delivery).
#[test]
fn counts_a_deferral_past_its_room_and_never_allocates() {
    let arena = Arena::with_room(16).expect("a room");
    let thrice = [event(12, 0, 1.0), event(12, 0, 2.0), event(12, 0, 3.0)];
    let mut counts = [(0, 0); 3];
    let ((arrivals, carried, report), operations) = admitted_in(
        &arena,
        &thrice,
        limits(0, EventOverflow::Defer),
        &mut counts,
        1,
    );
    assert_eq!(operations, 0);
    assert_eq!((arrivals, carried), (Vec::new(), vec![(13, 1)]));
    assert_eq!((report.overloaded, report.deferred), (2, 1));
    assert_eq!(counts, [(0, 0), (0, 0), (0, 1)], "one held, as deferred");
}

/// A buffer's counting push and its move from another, at rooms of 0, 1 and 2: three items
/// pushed, those past the room counted onto an overflow of 7.
#[test]
fn pushes_within_its_room_and_counts_the_rest() {
    for (room, held, pushed, overflow) in [
        (0, &[][..], [false, false, false], 10_u64),
        (1, &[10_u32][..], [true, false, false], 9),
        (2, &[10, 11][..], [true, true, false], 8),
    ] {
        let mut buffer = Bounded::with_room(room).expect("a room");
        let mut counted = 7;
        let each = [10_u32, 11, 12].map(|item| buffer.push_or_count(item, &mut counted));
        assert_eq!(
            (buffer.as_slice(), each, counted),
            (held, pushed, overflow),
            "room {room}"
        );
    }
    let mut to = Bounded::with_room(3).expect("a room");
    let mut from = Bounded::with_room(4).expect("a room");
    let mut overflow = 0;
    for item in [1_u32, 2, 3, 4] {
        assert!(from.push_or_count(item, &mut overflow));
    }
    assert!(to.push_or_count(0, &mut overflow));
    to.append_from(&mut from, &mut overflow);
    assert_eq!(to.as_slice(), [0, 1, 2]);
    assert_eq!(from.as_slice(), [0_u32; 0]);
    assert_eq!(overflow, 2, "3 and 4 past the room");
    assert!(from.push_or_count(5, &mut overflow), "the room kept");
}

/// Limits of capacity `capacity`, overflow `overflow`, deferral 2 frames and a backlog of 4.
const fn limits(capacity: u64, overflow: EventOverflow) -> Limits {
    Limits {
        capacity,
        overflow,
        deferral: 2,
        backlog: 4,
    }
}

#[test]
fn fits_the_longest_deferral_in_frames_below_the_deferral_count_s_last_value() {
    // The longest deferral the field's type holds, at the highest rate, past any a plan
    // accepts: below u32::MAX, which a queued event's count of deferrals would otherwise stop
    // at, and past u16::MAX.
    let longest = Delivery {
        capacity: EventCapacity::Fixed(1),
        overflow: EventOverflow::Defer,
        maximum_deferral: u32::MAX,
    }
    .deferral_frames(crate::SampleRate::MAX);
    assert_eq!(longest, 1_649_267_442);
    assert!(longest < u64::from(u32::MAX) && longest > u64::from(u16::MAX));
}

#[test]
fn counts_a_deferral_past_a_u16_so_that_its_root_s_frame_stays_known() {
    // A deferral of a second at 384 kHz is 384,000 frames: an event deferred 65,535 times
    // deferred once more counts 65,536, never stuck at 65,535, so that its frame less its
    // deferrals keeps naming its root's frame and the order of a frame's events stays total
    // (finding C08 of the deep review of block 4 part 3).
    let mut arena = Arena::with_room(4).expect("a room");
    let path = arena.host(0).expect("room");
    let deferred = Queued {
        deferrals: u16::MAX.into(),
        ..event(12, path, 1.0)
    };
    let mut counts = [(0, 0); 3];
    let long = Limits {
        capacity: 0,
        overflow: EventOverflow::Defer,
        deferral: 384_000,
        backlog: 4,
    };
    let (arrivals, carried, report) = admitted(&arena, &[deferred], long, &mut counts);
    assert_eq!(
        (arrivals, carried, report.deferred, report.overloaded),
        (Vec::new(), vec![(13, 65_536)], 1, 0)
    );
}

#[test]
fn defers_an_event_up_to_a_deferral_past_a_u16_and_overloads_it_one_past() {
    // The age rule holds past 65,535 deferrals (finding C26 of the deep review of block 4
    // part 3): at a deferral of 65,535 frames and of 65,536, an event deferred one less than it
    // is deferred once more, and one deferred as long is overloaded, never carried.
    for deferral in [65_535_u32, 65_536] {
        let mut arena = Arena::with_room(4).expect("a room");
        let path = arena.host(0).expect("room");
        let long = Limits {
            capacity: 0,
            overflow: EventOverflow::Defer,
            deferral: u64::from(deferral),
            backlog: 4,
        };
        let within = Queued {
            deferrals: deferral.saturating_sub(1),
            ..event(12, path, 1.0)
        };
        let (arrivals, carried, report) = admitted(&arena, &[within], long, &mut [(0, 0); 3]);
        assert_eq!(
            (arrivals, carried, report.deferred, report.overloaded),
            (Vec::new(), vec![(13, u64::from(deferral))], 1, 0),
            "deferred {} times at a deferral of {deferral}",
            deferral.saturating_sub(1)
        );
        let past = Queued {
            deferrals: deferral,
            ..event(12, path, 1.0)
        };
        let (heard, kept, overloaded) = admitted(&arena, &[past], long, &mut [(0, 0); 3]);
        assert_eq!(
            (heard, kept, overloaded.deferred, overloaded.overloaded),
            (Vec::new(), Vec::new(), 0, 1),
            "deferred {deferral} times at a deferral of {deferral}"
        );
    }
}

#[test]
fn orders_an_event_deferred_more_first_past_a_u16_whatever_its_path() {
    // Among a frame's events, one deferred more often comes first, past 65,535 deferrals too
    // (finding C26 of the deep review of block 4 part 3), even when its path alone would put
    // it after.
    let mut arena = Arena::with_room(4).expect("a room");
    let (first, second) = (arena.host(0).expect("room"), arena.host(1).expect("room"));
    assert_eq!(
        arena.order(first, second),
        Ordering::Less,
        "the paths alone"
    );
    let more = Queued {
        deferrals: 65_536,
        ..event(12, second, 1.0)
    };
    let fewer = Queued {
        deferrals: 65_535,
        ..event(12, first, 2.0)
    };
    assert_eq!(order(&arena, &more, &fewer), Ordering::Less);
    assert_eq!(order(&arena, &fewer, &more), Ordering::Greater);
}

#[test]
fn defers_past_the_capacity_to_the_next_frame_first() {
    let mut arena = Arena::with_room(16).expect("a room");
    let paths: Vec<u32> = (0..4)
        .map(|place| arena.host(place).expect("room"))
        .collect();
    // Three at frame 10, one at 11; a capacity of 2, an earlier box having taken one at 11.
    let mine = [
        event(10, paths[0], 1.0),
        event(10, paths[1], 2.0),
        event(10, paths[2], 3.0),
        event(11, paths[3], 4.0),
    ];
    let mut counts = [(0, 0), (1, 0), (0, 0)];
    let (arrivals, carried, report) =
        admitted(&arena, &mine, limits(2, EventOverflow::Defer), &mut counts);
    // The third, deferred to 11, comes first there and fills it: the fourth goes on to 12.
    assert_eq!(
        arrivals,
        [(0, 1.0_f64), (0, 2.0_f64), (1, 3.0_f64), (2, 4.0_f64)]
    );
    assert_eq!(carried, []);
    assert_eq!(counts, [(2, 1), (2, 1), (1, 0)]);
    assert_eq!(
        (report.deferred, report.dropped, report.overloaded),
        (2, 0, 0)
    );
}

#[test]
fn drops_past_the_capacity_when_the_patch_says_so() {
    let mut arena = Arena::with_room(16).expect("a room");
    let paths: Vec<u32> = (0..3)
        .map(|place| arena.host(place).expect("room"))
        .collect();
    let mine = [
        event(10, paths[0], 1.0),
        event(10, paths[1], 2.0),
        event(10, paths[2], 3.0),
    ];
    let mut counts = [(0, 0); 3];
    let (arrivals, carried, report) =
        admitted(&arena, &mine, limits(1, EventOverflow::Drop), &mut counts);
    assert_eq!(arrivals, [(0, 1.0_f64)]);
    assert_eq!(carried, []);
    assert_eq!(
        (report.deferred, report.dropped, report.overloaded),
        (0, 2, 0)
    );
}

#[test]
fn counts_no_host_event_against_the_capacity() {
    let mut arena = Arena::with_room(16).expect("a room");
    let paths: Vec<u32> = (0..3)
        .map(|place| arena.host(place).expect("room"))
        .collect();
    let host = |frame, path, value| Queued {
        host: true,
        ..event(frame, path, value)
    };
    let mine = [
        host(10, paths[0], 1.0_f64),
        host(10, paths[1], 2.0_f64),
        event(10, paths[2], 3.0),
    ];
    let mut counts = [(0, 0); 3];
    let (arrivals, _, report) =
        admitted(&arena, &mine, limits(0, EventOverflow::Drop), &mut counts);
    assert_eq!(
        arrivals,
        [(0, 1.0_f64), (0, 2.0_f64)],
        "the host's, past a capacity of 0"
    );
    assert_eq!(
        (counts, report.dropped),
        ([(0, 0); 3], 1),
        "the box event dropped"
    );
}

#[test]
fn merges_the_deferred_with_a_frame_s_own_in_order() {
    let mut arena = Arena::with_room(16).expect("a room");
    let paths: Vec<u32> = (0..4)
        .map(|place| arena.host(place).expect("room"))
        .collect();
    // Capacity 1: at 10, path 2 is deferred to 11 (once). At 11 the frame's own are path 0,
    // deferred once already, and path 3: path 0 (once, earlier path) comes before path 2
    // (once, later path), which comes before path 3 (never deferred). Path 0 is taken; path 2
    // (twice now) and path 3 (once) go to 12, in that order; path 2 is taken there, path 3
    // carried past the block, deferred twice.
    let mine = [
        event(10, paths[1], 1.0),
        event(10, paths[2], 2.0),
        Queued {
            deferrals: 1,
            ..event(11, paths[0], 3.0)
        },
        event(11, paths[3], 4.0),
    ];
    let mut counts = [(0, 0); 3];
    let (arrivals, carried, report) =
        admitted(&arena, &mine, limits(1, EventOverflow::Defer), &mut counts);
    assert_eq!(arrivals, [(0, 1.0_f64), (1, 3.0_f64), (2, 2.0_f64)]);
    assert_eq!(carried, [(13, 2)]);
    assert_eq!((report.deferred, report.overloaded), (4, 0));
}

/// Host paths 0 to 7, in an arena of their own.
fn host_paths() -> (Arena, Vec<u32>) {
    let mut arena = Arena::with_room(16).expect("a room");
    let paths = (0..8)
        .map(|place| arena.host(place).expect("room"))
        .collect();
    (arena, paths)
}

#[test]
fn delivers_the_deferred_before_a_later_frame_s_own() {
    let (arena, paths) = host_paths();
    // Two at 10 and a capacity of 1: one deferred to 11, where the box's next is at 12.
    let mine = [
        event(10, paths[0], 1.0),
        event(10, paths[1], 2.0),
        event(12, paths[2], 3.0),
    ];
    let mut counts = [(0, 0); 3];
    let (arrivals, carried, report) =
        admitted(&arena, &mine, limits(1, EventOverflow::Defer), &mut counts);
    assert_eq!(
        (arrivals, carried),
        (vec![(0, 1.0_f64), (1, 2.0_f64), (2, 3.0_f64)], vec![])
    );
    assert_eq!((report.deferred, report.overloaded), (1, 0));
}

#[test]
fn carries_past_the_block_what_its_last_frame_defers() {
    let (arena, paths) = host_paths();
    // Two at 12, the block's last frame, of capacity 1: one carried to 13.
    let mine = [event(12, paths[0], 1.0), event(12, paths[1], 2.0)];
    let mut counts = [(0, 0); 3];
    let (arrivals, carried, report) =
        admitted(&arena, &mine, limits(1, EventOverflow::Defer), &mut counts);
    assert_eq!((arrivals, carried), (vec![(2, 1.0_f64)], vec![(13, 1)]));
    assert_eq!((report.deferred, report.overloaded), (1, 0));
}

#[test]
fn takes_the_event_deferred_more_often_first() {
    let (arena, paths) = host_paths();
    // Sorted: deferred twice, then never.
    let mine = [
        Queued {
            deferrals: 2,
            ..event(12, paths[3], 2.0)
        },
        event(12, paths[2], 1.0),
    ];
    let mut counts = [(0, 0); 3];
    let (arrivals, carried, report) =
        admitted(&arena, &mine, limits(1, EventOverflow::Defer), &mut counts);
    assert_eq!((arrivals, carried), (vec![(2, 2.0_f64)], vec![(13, 1)]));
    assert_eq!((report.deferred, report.overloaded), (1, 0));
}

#[test]
fn overloads_past_the_maximum_deferral() {
    let (arena, paths) = host_paths();
    // Deferred twice already: a third deferral is past the maximum of 2.
    let mine = [Queued {
        deferrals: 2,
        ..event(10, paths[3], 2.0)
    }];
    let mut counts = [(0, 0); 3];
    let (arrivals, carried, report) =
        admitted(&arena, &mine, limits(0, EventOverflow::Defer), &mut counts);
    assert_eq!((arrivals, carried), (vec![], vec![]));
    assert_eq!((report.deferred, report.overloaded), (0, 1));
}

#[test]
fn overloads_past_the_backlog() {
    let (arena, paths) = host_paths();
    // Six at 10 and a capacity of 0: four deferred at once, the backlog, the other two
    // overloaded; the four deferred again at 11 and 12, then carried, deferred three times.
    let mine: Vec<Queued> = paths
        .iter()
        .take(6)
        .map(|&path| event(10, path, 1.0))
        .collect();
    let mut counts = [(0, 0); 3];
    let wide = Limits {
        deferral: 100,
        ..limits(0, EventOverflow::Defer)
    };
    let (arrivals, carried, report) = admitted(&arena, &mine, wide, &mut counts);
    assert_eq!((arrivals, carried), (vec![], vec![(13, 3); 4]));
    assert_eq!((report.deferred, report.overloaded), (12, 2));
    assert_eq!(counts, [(0, 4); 3], "the backlog deferred from each frame");
}

#[test]
fn counts_the_backlog_of_a_frame_with_the_deferrals_of_earlier_boxes() {
    let (arena, paths) = host_paths();
    // Earlier boxes deferred three from frame 10, a backlog of 4: of this box's two at 10,
    // one is deferred, the backlog's last, and the other overloaded; the deferred one goes
    // on, alone at 11 and 12, and is carried, deferred three times.
    let mine = [event(10, paths[0], 1.0), event(10, paths[1], 2.0)];
    let mut counts = [(0, 3), (0, 0), (0, 0)];
    let wide = Limits {
        deferral: 100,
        ..limits(0, EventOverflow::Defer)
    };
    let (arrivals, carried, report) = admitted(&arena, &mine, wide, &mut counts);
    assert_eq!((arrivals, carried), (vec![], vec![(13, 3)]));
    assert_eq!((report.deferred, report.overloaded), (3, 1));
    assert_eq!(counts, [(0, 4), (0, 1), (0, 1)]);
}

#[test]
fn takes_an_answer_s_cause_from_its_arrival_and_an_own_send_s_from_its_box() {
    let mut arena = Arena::with_room(8).expect("a room");
    let host = arena.host(0).expect("room");
    let sent = |cause| Sent {
        cause,
        ..Sent::UNWRITTEN
    };
    let causes = [(host, 3)];
    assert_eq!(
        cause_of(&mut arena, &sent(Cause::Received(0)), &causes, (5, 0)),
        Some((host, 3)),
        "the arrival's path and deferrals"
    );
    assert_eq!(
        cause_of(&mut arena, &sent(Cause::Received(1)), &causes, (5, 0)),
        None
    );
    let own = cause_of(&mut arena, &sent(Cause::Own), &causes, (5, 2)).expect("room");
    assert_eq!(own.1, 0, "never deferred");
    assert_eq!(
        arena.order(host, own.0),
        Ordering::Less,
        "after the host's cascades"
    );
    let later = arena.own(6, 0).expect("room");
    assert_eq!(
        arena.order(own.0, later),
        Ordering::Less,
        "by its box's place"
    );
}

#[test]
fn an_arena_s_room_is_what_it_was_built_with_not_its_capacity() {
    // An allocator may give more than asked (`Vec::with_capacity`): the room stays as asked.
    let mut arena = Arena::with_room(4).expect("a room");
    arena.entries.items.reserve(16);
    let made: Vec<Option<u32>> = (0..5).map(|place| arena.host(place)).collect();
    assert_eq!(made, [Some(0), Some(1), Some(2), Some(3), None]);
}

#[test]
fn holds_the_room_it_was_built_with_and_makes_an_item_only_for_it() {
    let mut bounded: Bounded<u8> = Bounded::with_room(2).expect("a room");
    bounded.items.reserve(16);
    let mut made = 0_u8;
    let pushed: Vec<bool> = (0..3_u8)
        .map(|item| {
            bounded.push_with(|| {
                made += 1;
                Some(item)
            })
        })
        .collect();
    assert_eq!(
        (pushed, made, bounded.items.as_slice()),
        (vec![true, true, false], 2, &[0_u8, 1][..]),
        "nothing made past the room"
    );
    // An item not made takes no room.
    let mut one: Bounded<u8> = Bounded::with_room(1).expect("a room");
    assert!(!one.push_with(|| None), "not made");
    assert!(one.push_with(|| Some(7)), "the room still free");
    assert_eq!(one.get(0), Some(&7));
}

#[test]
fn ties_the_queued_size_to_its_constant() {
    // The assertion that a queued event fits reads the `usize` twin: lowering the constant
    // alone would leave it true of a size the capacity no longer counts.
    assert_eq!(
        usize::try_from(QUEUED_EVENT_BYTES),
        Ok(QUEUED_EVENT_SIZE),
        "one size"
    );
}

#[test]
fn counts_each_item_at_its_size_on_a_target_of_64_bit_pointers() {
    // The tests run on 64-bit hosts alone, whose sizes are the largest: each item is counted
    // at its size there, never more, so that the reservation is that of 64-bit targets. Each
    // buffer's item is read by the name its field holds, never a stand-in (finding C67 of the
    // deep review of the event delivery).
    assert_eq!(size_of::<usize>(), 8, "a 64-bit host");
    let items = ITEM_BYTES;
    let sizes = [
        (items.entry, size_of::<super::Entry>()),
        (items.arrival, size_of::<crate::Arrival>()),
        (items.param, size_of::<crate::drive::ParamEvent>()),
        (items.sent, size_of::<Sent>()),
        (items.cause, size_of::<super::Lineage>()),
        (items.answer, size_of::<super::AnswerCount>()),
        (items.count, size_of::<super::FrameCount>()),
        (items.taken, size_of::<super::LastHost>()),
        (items.step, size_of::<super::Step>()),
    ];
    for (counted, size) in sizes {
        assert_eq!(counted, u64::try_from(size).expect("a size"));
    }
}

/// An arena holding one path of `length` entries, a root then sends, and its leaf.
fn chain_of(length: u32) -> (Arena, u32) {
    let mut arena = Arena::with_room(usize::try_from(length).expect("a length")).expect("a room");
    let mut leaf = arena.host(7).expect("room");
    for place in 1..length {
        leaf = arena
            .sent(leaf, place, place.saturating_add(1))
            .expect("room");
    }
    (arena, leaf)
}

#[test]
fn copies_a_path_as_long_as_its_scratch_and_none_longer_untouched() {
    // A carried path is copied in one walk up its steps into a scratch as long as the plan's
    // longest path, then made root first (finding C22 of the deep review of block 4 part 3):
    // a path of that length is copied whole, entry by entry, and one longer makes nothing.
    let (old, leaf) = chain_of(40);
    let mut new = Arena::with_room(40).expect("a room");
    let copy = new
        .copied(&old, leaf, &mut Bounded::with_room(40).expect("a room"))
        .expect("a path of the scratch's length");
    assert_eq!(copy, 39, "its leaf last");
    for index in 0..40 {
        assert_eq!(new.entry(index), old.entry(index), "entry {index} copied");
    }
    let mut untouched = Arena::with_room(40).expect("a room");
    assert_eq!(
        untouched.copied(&old, leaf, &mut Bounded::with_room(39).expect("a room")),
        None,
        "one step past the scratch"
    );
    assert_eq!(untouched.entries.len(), 0, "nothing made of it");
}

#[test]
fn copies_a_path_into_an_arena_full_at_its_last_step_and_none_past() {
    let (old, leaf) = chain_of(12);
    let mut exact = Arena::with_room(12).expect("a room");
    assert_eq!(
        exact.copied(&old, leaf, &mut Bounded::with_room(12).expect("a room")),
        Some(11),
        "room for every step"
    );
    let mut short = Arena::with_room(11).expect("a room");
    assert_eq!(
        short.copied(&old, leaf, &mut Bounded::with_room(12).expect("a room")),
        None,
        "no room for the leaf"
    );
}

/// The counts of a `hold~` cabled into a `sink~` at 384 kHz, 64 frames a block, a frame's
/// capacity of 65,535 deferring at most a second: two event inlets, one event fanned a
/// frame, a path of two entries, a box sending at most one event a frame, and a backlog of
/// 65,535 * 384,000 events.
const HELD_AT_A_SECOND: Counts = Counts {
    inlets: 2,
    fanned: 1,
    most_sends: 1,
    depth: 2,
    ports: 2,
    frames: 64,
    backlog: 25_165_440_000,
};

#[test]
fn reserves_the_same_bytes_at_both_pointer_widths() {
    // The sizing holds no pointer-wide type, so a 32-bit target counts what a 64-bit one
    // does; `audio-core`'s unit tests cannot build for a 32-bit target (#24 step 159), so
    // this is the one literal both must give, where a clamp of each count to 4,294,967,295
    // gave 1,108,101,564,726 bytes at 32 bits. Worked by hand: a pool of
    // (2 + 1) * 64 + 25,165,440,000 = 25,165,440,192, an arena of 2 * 25,165,440,192
    // + 25,165,440,000 * 2 = 100,661,760,384, a room of 64 sends; so 100,661,760,384 * 48
    // + 25,165,440,192 * 114 + 25,165,440,000 * 96 + 64 * 16 + 64 * 24 + 2 * 16 + 2 * 12
    // bytes.
    assert_eq!(
        sizes(HELD_AT_A_SECOND),
        Sizes {
            pool: 25_165_440_192,
            backlog: 25_165_440_000,
            arena: 100_661_760_384,
            room: 64,
            bytes: 10_116_506_922_936,
        }
    );
}

#[test]
fn counts_the_largest_count_for_every_larger_one() {
    // Every count at the most a `u64` holds: each size and the bytes saturate, never wrap.
    let most = Counts {
        inlets: u64::MAX,
        fanned: u64::MAX,
        most_sends: u64::MAX,
        depth: u64::MAX,
        ports: u64::MAX,
        frames: u64::MAX,
        backlog: u64::MAX,
    };
    assert_eq!(
        sizes(most),
        Sizes {
            pool: u64::MAX,
            backlog: u64::MAX,
            arena: u64::MAX,
            room: u64::MAX,
            bytes: u64::MAX,
        }
    );
}

#[test]
fn warns_of_a_need_one_byte_past_its_budget_and_not_at_it() {
    let budget = EventBudget::of(5_000);
    assert_eq!(past(5_000, budget, 1_024), None, "at the budget");
    assert_eq!(past(0, budget, 1_024), None, "nothing needed");
    assert_eq!(
        past(5_001, budget, 2_048),
        Some(PastBudget {
            need: 5_001,
            budget: 5_000,
            block: 2_048,
        }),
        "one byte past it"
    );
    // A budget of 0 warns of every delivery that needs a byte.
    assert_eq!(
        past(1, EventBudget::of(0), 16),
        Some(PastBudget {
            need: 1,
            budget: 0,
            block: 16,
        })
    );
}

#[test]
fn takes_the_common_budget_by_default() {
    assert_eq!(
        crate::DEFAULT_EVENT_BYTES,
        1_073_741_824,
        "a quarter of 4 GiB"
    );
    assert_eq!(EventBudget::default(), EventBudget::COMMON);
    assert_eq!(EventBudget::COMMON.bytes(), 1_073_741_824);
    assert_eq!(EventBudget::of(7).bytes(), 7);
}

#[test]
fn judges_a_need_at_the_largest_block_the_patcher_offers() {
    // `ENGINE_BLOCKS` from 16 to 1,024 frames: the largest is its last.
    assert_eq!(LARGEST_OFFERED, 1_024);
    assert_eq!(crate::ENGINE_BLOCKS.iter().max(), Some(&LARGEST_OFFERED));
}

#[test]
fn tells_a_room_the_allocator_refuses_by_the_bytes_of_the_delivery() {
    // A token refusal, a room past the address space, which never reaches an allocator: the
    // delivery discards its cause and names its own bytes, never the room's. A refusal through the
    // plan's own path is `refuses_each_reservation_the_allocator_refuses_by_the_delivery_s_bytes`.
    let refusal = Vec::<u64>::new()
        .try_reserve_exact(usize::MAX)
        .expect_err("a room past the address space");
    assert_eq!(
        refused(5_000)(refusal),
        crate::CoreError::EventMemoryRefused(5_000)
    );
}

#[test]
fn reserves_each_room_it_is_asked_before_the_plan_runs() {
    // A room reserved when the plan is built, so that the audio thread never grows it: empty,
    // of room for every item asked, or filled with as many copies as asked.
    let mut room = room_for::<u64>(9).expect("a small room");
    assert!(room.is_empty(), "nothing in it");
    // Nine pushes into a room for nine never move it, which an empty vector's growth would.
    let reserved = room.as_ptr();
    room.extend(0..9);
    assert_eq!(room.as_ptr(), reserved, "grown, never reserved");
    assert_eq!(filled(3, 7_u8), Ok(vec![7, 7, 7]));
    assert_eq!(filled(0, 7_u8), Ok(Vec::new()));
}

#[test]
fn tells_host_events_apart_by_the_bits_of_their_values() {
    // By its bits, as a change is (`float_equality_gate` of xtask): a zero's sign counts, a NaN
    // equals itself.
    let event = |value: f64| crate::HostEvent::at(5, crate::NodeId(1), 0, Binary64::new(value));
    assert_ne!(event(0.0_f64), event(-0.0_f64), "a zero by its sign");
    assert_eq!(event(f64::NAN), event(f64::NAN), "a NaN by its bits");
}

#[test]
fn tells_parameter_events_apart_by_the_bits_of_their_values() {
    // By its bits, as a change is (`float_equality_gate` of xtask): a zero's sign counts, a NaN
    // equals itself.
    let event = |value: f64| crate::drive::ParamEvent {
        place: 0,
        deferred: false,
        frame: 7,
        value: Binary64::new(value),
    };
    assert_ne!(event(0.0_f64), event(-0.0_f64), "a zero by its sign");
    assert_eq!(event(f64::NAN), event(f64::NAN), "a NaN by its bits");
    // Every other field counts: its place, whether it was deferred and its frame.
    let one = event(1.0_f64);
    for other in [
        crate::drive::ParamEvent { place: 1, ..one },
        crate::drive::ParamEvent {
            deferred: true,
            ..one
        },
        crate::drive::ParamEvent { frame: 8, ..one },
    ] {
        assert_ne!(one, other, "{other:?}");
    }
}

/// The bytes a delivery needs at a fixed capacity of `capacity` and a deferral of
/// `deferral` frames, for a patch of one event inlet fed by one box sending one event a frame
/// down one cable (a path of two entries), judged at an engine block of `frames`: written term
/// by term from each item's bytes as literals, in `u128`, where none of these counts comes
/// near saturating, apart from `sizes`' `u64` arithmetic and its constants.
fn need_by_hand(capacity: u128, deferral: u128, frames: u128) -> u128 {
    let carried = capacity.saturating_mul(deferral);
    // One host event and one box event a frame, then every carried one.
    let pending = frames.saturating_mul(2).saturating_add(carried);
    // Two entries per pending event, two per carried path.
    let entries = pending.saturating_add(carried).saturating_mul(2);
    // Two arenas of 24-byte entries; per pending event two queued events of 32 bytes, an
    // arrival of 16, a cause of 8, an event into a parameter of 24 and an answer count of 2;
    // three queued events per carried one; a frame's counts of 16 and a box's send of 24 per
    // frame; one taken inlet of 16; two steps of 12.
    entries
        .saturating_mul(2 * 24)
        .saturating_add(pending.saturating_mul(32 + 32 + 16 + 8 + 24 + 2))
        .saturating_add(carried.saturating_mul(3 * 32))
        .saturating_add(frames.saturating_mul(16 + 24))
        .saturating_add(16 + 2 * 12)
}

/// Sizing, not loading: at the largest fixed capacity and the default deferral of 1 ms, the
/// delivery's need passes the common budget from 44.1 kHz up, although both settings are
/// within their ranges, so that a plan there loads with the budget's warning (finding C13 of
/// the deep review of the event delivery; the two ranges are estimates, settled by #24 step
/// 254). The need is checked at every rate of the matrix against `need_by_hand`, and a sizing
/// that drops the carried events' term (the planted cheat) is refused by the same comparison.
#[test]
fn sizes_the_largest_fixed_capacity_past_the_common_budget_from_44_1_khz() {
    let delivery = Delivery {
        capacity: EventCapacity::Fixed(u16::MAX),
        overflow: EventOverflow::Defer,
        maximum_deferral: crate::DEFAULT_MAXIMUM_DEFERRAL_MICROSECONDS,
    };
    let frames = u64::try_from(LARGEST_OFFERED).expect("a block in u64");
    let counts = |backlog: u64| Counts {
        inlets: 1,
        fanned: 1,
        most_sends: 1,
        depth: 2,
        ports: 1,
        frames,
        backlog,
    };
    let need = |hz: u32| {
        let (capacity, limits) = limits_of(delivery, u64::MAX, hz);
        assert_eq!(capacity, 65_535, "{hz}");
        sizes(counts(limits.backlog)).bytes
    };
    let cheat = |_: u32| sizes(counts(0)).bytes;
    let past_common = |bytes_of: &dyn Fn(u32) -> u64| -> Vec<u32> {
        crate::tests::matrix_rates()
            .into_iter()
            .filter(|&hz| bytes_of(hz) > 1_073_741_824)
            .collect()
    };
    for hz in crate::tests::matrix_rates() {
        // The deferral's frames at 1 ms, rounded up.
        let deferral = u128::from(hz).div_ceil(1_000);
        let by_hand = need_by_hand(65_535, deferral, 1_024);
        assert_eq!(u128::from(need(hz)), by_hand, "{hz}");
        assert_ne!(u128::from(cheat(hz)), by_hand, "the cheat at {hz}");
    }
    assert_eq!(
        past_common(&need),
        vec![44_100, 48_000, 96_000, 384_000],
        "past the common budget"
    );
    assert_eq!(past_common(&cheat), Vec::<u32>::new(), "the cheat's");
    // The largest rate's need, about 9.4 GiB, worked out apart.
    assert_eq!(need(384_000), 10_116_977_960);
}

/// Each setting past its range is refused where the delivery is made, before any plan reads
/// it: an automatic capacity's ceiling one byte past [`crate::MAX_CEILING_BYTES`] first, then
/// a deferral one microsecond past [`crate::MAX_DEFERRAL_MICROSECONDS`], whatever the capacity;
/// a fixed capacity past its range cannot be written (`EventCapacity::Fixed`'s `compile_fail`
/// test). At each limit, the delivery keeps every setting as given (finding C14 of the deep
/// review of the event delivery).
#[test]
fn refuses_each_setting_past_its_range_where_the_delivery_is_made() {
    assert_eq!(crate::MAX_FIXED_CAPACITY, u32::from(u16::MAX));
    assert_eq!(crate::MAX_CEILING_BYTES, 2_097_151);
    assert_eq!(crate::MAX_DEFERRAL_MICROSECONDS, 1_000_000);
    let auto = |ceiling: u32| EventCapacity::Auto { ceiling };
    for ceiling in [2_097_152, u32::MAX] {
        for deferral in [0, 1_000_001] {
            assert_eq!(
                Delivery::of(auto(ceiling), EventOverflow::Defer, deferral),
                Err(crate::CoreError::CeilingPastLimit(ceiling)),
                "{ceiling}, {deferral}"
            );
        }
    }
    for capacity in [EventCapacity::Fixed(u16::MAX), auto(2_097_151)] {
        for deferral in [1_000_001, u32::MAX] {
            assert_eq!(
                Delivery::of(capacity, EventOverflow::Drop, deferral),
                Err(crate::CoreError::DeferralPastLimit(deferral)),
                "{capacity:?}, {deferral}"
            );
        }
    }
    for (capacity, overflow) in [
        (EventCapacity::Fixed(u16::MAX), EventOverflow::Drop),
        (auto(2_097_151), EventOverflow::Defer),
    ] {
        let made = Delivery::of(capacity, overflow, 1_000_000).expect("at the limits");
        assert_eq!(
            (made.capacity(), made.overflow(), made.maximum_deferral()),
            (capacity, overflow, 1_000_000)
        );
    }
}

/// A setting with a range: the delivery made with it at a value, its limit, and the refusal
/// of one past it.
type Ranged = (
    fn(u32) -> Result<Delivery, crate::CoreError>,
    u32,
    crate::CoreError,
);

/// The settings with a range checked where a delivery is made, each at its limit and one past
/// it: an automatic capacity's ceiling and the deferral (findings C12 and C14 of the deep
/// review of the event delivery). A setting added to `Delivery::of` breaks the calls below,
/// so that its range is decided here; one added another way is seen by review only.
#[test]
fn holds_each_ranged_setting_at_its_limit_and_one_past() {
    let settings: [Ranged; 2] = [
        (
            |ceiling| Delivery::of(EventCapacity::Auto { ceiling }, EventOverflow::Defer, 0),
            2_097_151,
            crate::CoreError::CeilingPastLimit(2_097_152),
        ),
        (
            |deferral| Delivery::of(EventCapacity::Fixed(1), EventOverflow::Defer, deferral),
            1_000_000,
            crate::CoreError::DeferralPastLimit(1_000_001),
        ),
    ];
    for (set, limit, past) in settings {
        assert!(set(limit).is_ok(), "{past:?} at the limit");
        assert_eq!(set(limit.saturating_add(1)), Err(past), "one past");
    }
}
