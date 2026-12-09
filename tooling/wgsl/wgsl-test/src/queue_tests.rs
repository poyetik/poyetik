//! Tests of the device's queue: one thread at a time, in the order they asked, a submission
//! between two slices of a wait, and a wait that ends.

use alloc::sync::Arc;
use core::cell::Cell;
use core::panic::AssertUnwindSafe;
use core::time::Duration;
use std::panic::catch_unwind;
use std::sync::{Mutex, mpsc};
use std::thread;

use crate::tests::{nothing, opened};

use super::{
    Queue, SLICE, Turns, Unfinished, WAIT_SLICES, kept, lasting, polled, slices, waiting, waits,
};

/// Yields until `turns` has been asked for `asked` turns in all, at most a million times.
fn until_asked(turns: &Turns, asked: u64) {
    for _ in 0..1_000_000_u32 {
        if turns.counts().0 == asked {
            return;
        }
        thread::yield_now();
    }
    panic!("{asked} turns never asked for");
}

#[test]
fn gives_each_turn_alone_in_the_order_they_were_asked() {
    let turns = Turns::default();
    let order = Mutex::new(Vec::new());
    thread::scope(|scope| {
        turns.take(|| {
            for asked in 0..5_u64 {
                let (turns, order) = (&turns, &order);
                let _asker = scope.spawn(move || {
                    turns.take(|| order.lock().expect("no panic").push(asked));
                });
                // The next one asks once this one has, and none runs during this turn.
                until_asked(turns, asked + 2);
            }
            assert!(
                order.lock().expect("no panic").is_empty(),
                "none during this one"
            );
        });
    });
    assert_eq!(
        *order.lock().expect("no panic"),
        [0, 1, 2, 3, 4],
        "in the order they asked"
    );
}

#[test]
fn gives_the_next_turn_after_one_that_panicked() {
    let turns = Turns::default();
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        turns.take(|| panic!("a refused call"));
    }));
    assert_eq!(
        panicked.map_err(|payload| payload.downcast_ref::<&str>().copied()),
        Err(Some("a refused call")),
        "the panic goes on, its own"
    );
    let ran = Cell::new(false);
    turns.take(|| ran.set(true));
    assert!(ran.get(), "the turn after it");
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "no GPU answer is read here: whether the other thread's submission has run is asked between two slices of the turns, which order it, so a receive that does not block races nothing"
)]
fn lets_a_submission_pass_between_two_slices_of_a_wait() {
    let turns = Turns::default();
    let (submitted, seen) = mpsc::channel();
    let mut polls = 0_u32;
    thread::scope(|scope| {
        let turns = &turns;
        let polled = waiting(turns, 3, &mut || {
            polls = polls.saturating_add(1);
            if polls == 1 {
                let submitted = submitted.clone();
                let _submitter = scope.spawn(move || {
                    turns.take(|| submitted.send(()).expect("heard"));
                });
                until_asked(turns, 2);
                assert_eq!(
                    seen.try_recv(),
                    Err(mpsc::TryRecvError::Empty),
                    "not during this slice"
                );
            } else {
                assert_eq!(
                    seen.try_recv(),
                    Ok(()),
                    "before the slice after it, which asked later"
                );
                return Ok(());
            }
            Err(Unfinished::TimedOut)
        });
        assert_eq!(polled, Ok(()), "finished");
    });
    assert_eq!(polls, 2, "two slices");
}

#[test]
fn ends_a_wait_after_its_last_slice() {
    let turns = Turns::default();
    for slices in [1_u64, 2, 5] {
        let mut polls = 0_u64;
        let polled = waiting(&turns, slices, &mut || {
            polls = polls.saturating_add(1);
            Err(Unfinished::TimedOut)
        });
        assert!(matches!(polled, Err(Unfinished::TimedOut)), "{polled:?}");
        assert_eq!(polls, slices, "one poll a slice, and no more");
    }
}

#[test]
fn gives_any_other_refusal_of_a_poll_at_once() {
    let turns = Turns::default();
    let mut polls = 0_u32;
    let polled = waiting(&turns, 9, &mut || {
        polls = polls.saturating_add(1);
        Err(Unfinished::Refused("no".to_owned()))
    });
    assert!(
        matches!(&polled, Err(Unfinished::Refused(why)) if why == "no"),
        "{polled:?}"
    );
    assert_eq!(polls, 1, "not asked again");
}

#[test]
fn waits_a_minute_at_most_in_slices_of_a_millisecond() {
    assert_eq!(SLICE.as_micros(), 1_000, "a slice");
    assert_eq!(WAIT_SLICES, 60_000, "a minute of them");
}

#[test]
fn a_poll_lasts_its_slice_for_its_own_submission() {
    // Compared by their debug forms, wgpu's own, since a submission index has no equality.
    let (device, raw) = opened();
    let queue = Queue::new(raw, polled);
    let index = queue.submit(nothing(&device));
    for millis in [1, 9] {
        let slice = Duration::from_millis(millis);
        assert!(
            matches!(
                lasting(&index, slice),
                wgpu::PollType::Wait {
                    submission_index: Some(asked),
                    timeout: Some(timeout),
                } if format!("{asked:?}") == format!("{index:?}") && timeout == slice
            ),
            "{slice:?}"
        );
    }
}

/// The submissions [`recording`] was asked to wait for, by the one test that polls through it.
static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// A poll of a GPU that finishes at its second slice, recording the submission each slice
/// is asked for.
fn recording(
    _device: &wgpu::Device,
    index: &wgpu::SubmissionIndex,
    _slice: Duration,
) -> Result<(), wgpu::PollError> {
    let mut asked = ASKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    asked.push(format!("{index:?}"));
    let first = asked.len() < 2;
    drop(asked);
    if first {
        return Err(wgpu::PollError::Timeout);
    }
    Ok(())
}

#[test]
fn waits_for_its_own_submission_never_a_later_one() {
    // Finding A3-5 of the second deep review of WGSL block 1 (#46): a wait asked for the last
    // submission so far, another thread's later kernel included.
    let (device, raw) = opened();
    let queue = Queue::new(raw, recording);
    let (first, later) = (
        queue.submit(nothing(&device)),
        queue.submit(nothing(&device)),
    );
    assert_ne!(
        format!("{first:?}"),
        format!("{later:?}"),
        "two submissions told apart"
    );
    assert_eq!(queue.wait(&device, &first, 3), Ok(()), "finished");
    assert_eq!(
        *ASKED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        vec![format!("{first:?}"), format!("{first:?}")],
        "each slice polls for the first submission, after the later one"
    );
}

#[test]
fn polls_at_least_the_limit_and_once_at_least() {
    for (limit, expected) in [
        (Duration::ZERO, 1),
        (Duration::from_nanos(1), 1),
        (Duration::from_millis(1), 1),
        (Duration::new(0, 1_000_001), 2),
        (Duration::from_millis(7), 7),
        (Duration::from_mins(2), 120_000),
        (Duration::from_millis(u64::MAX), u64::MAX),
        (Duration::MAX, u64::MAX),
    ] {
        assert_eq!(slices(limit), expected, "{limit:?}");
    }
}

#[test]
fn keeps_an_abandoned_queue_once_for_the_rest_of_the_program() {
    let (_device, raw) = opened();
    let queue = Queue::new(raw, polled);
    let held = |of: &Queue| {
        kept()
            .iter()
            .filter(|kept| Arc::ptr_eq(kept, &of.raw))
            .count()
    };
    assert_eq!(
        (queue.is_abandoned(), held(&queue)),
        (false, 0),
        "neither abandoned nor kept before"
    );
    for time in ["first", "second"] {
        queue.abandon();
        assert_eq!(
            (queue.is_abandoned(), held(&queue)),
            (true, 1),
            "abandoned and kept once, the {time} time"
        );
    }
}

#[test]
fn writes_in_a_turn_of_its_own() {
    // Finding A2-4 of the second deep review of WGSL block 1 (#46): a write reached the queue
    // outside the turns that keep every other use of it apart.
    let (device, raw) = opened();
    let queue = Queue::new(raw, polled);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    assert_eq!(*queue.turns.counts(), (0, 0), "none before");
    queue.write(&buffer, &[1, 2, 3, 4]);
    assert_eq!(*queue.turns.counts(), (1, 1), "one turn asked and ended");
}

#[test]
fn numbers_each_turn_in_the_order_it_is_asked() {
    // Each of these fails at once on its mutant, where a mutant of the turns met through
    // threads deadlocks them until the mutation run's timeout.
    let turns = Turns::default();
    assert_eq!(
        (turns.ask(), turns.ask(), turns.ask()),
        (0, 1, 2),
        "from 0, one more each"
    );
    assert_eq!(*turns.counts(), (3, 0), "asked, none ended");
}

#[test]
fn waits_until_every_turn_before_it_has_ended() {
    for (counts, turn, waiting) in [
        ((1, 0), 0, false),
        ((2, 0), 1, true),
        ((2, 1), 1, false),
        ((3, 2), 0, true),
        ((u64::MAX, u64::MAX - 1), u64::MAX - 1, false),
    ] {
        assert_eq!(waits(counts, turn), waiting, "{counts:?}, turn {turn}");
    }
}

#[test]
fn polls_for_the_submission_asked() {
    // An index past the device's last submission is refused (read in wgpu-core 30.0.2), so a
    // poll that asks for none, or does not poll, is seen without waiting on any GPU.
    let (device, raw) = opened();
    let (other, other_raw) = opened();
    let busier = Queue::new(other_raw, polled);
    let _first = busier.submit(nothing(&other));
    let later = busier.submit(nothing(&other));
    let _own = Queue::new(raw, polled).submit(nothing(&device));
    assert!(
        matches!(
            polled(&device, &later, SLICE),
            Err(wgpu::PollError::WrongSubmissionIndex(..))
        ),
        "an index this device never reached"
    );
}
