//! Tests of the log of shown images: one run per stretch of consecutive images, a run started
//! at each drop, hold, seek or setup, each image under the setup that rendered it, every
//! instant given back in order, the runs drained, and an image or setup the memory cannot log
//! counted, never a panic, and never spanned by a run.

extern crate alloc;

use alloc::collections::TryReserveError;
use alloc::vec;
use alloc::vec::Vec;

use visual_core::{ImageIndex, ImageRate, Instant, RenderContext, Shutter};
use visual_testkit::heap_operations_during;

use super::{Run, Setup, Shown, ShownImage, ShownLog};

/// The live context of `numerator / denominator` images per second.
fn live(numerator: u32, denominator: u32) -> RenderContext {
    RenderContext::live(ImageRate::new(numerator, denominator).expect("a valid rate"))
}

/// The runs of `log` as (first, last) indices.
fn spans(log: &ShownLog) -> Vec<(u64, u64)> {
    log.runs()
        .iter()
        .map(|run| (run.first().0, run.last().0))
        .collect()
}

/// The images and gaps of `log`, an image as (setup, index at a 30 Hz rate's grid) and a gap as
/// its count, for the logs of 30 images a second.
fn marks(log: &ShownLog) -> Vec<Result<(u64, Instant), u64>> {
    log.images()
        .map(|item| match item {
            Shown::Image(image) => Ok((image.setup().number(), image.at())),
            Shown::Lost(lost) => Err(lost),
        })
        .collect()
}

/// Image `index` of setup `setup` at 30 images a second, as [`marks`] gives it.
fn at30(setup: u64, index: u64) -> (u64, Instant) {
    let rate = ImageRate::new(30, 1).expect("a valid rate");
    (setup, Instant::of_image(rate, ImageIndex(index)))
}

/// Refuses a run's room, as a full memory would.
fn refuse(_: &mut Vec<Run>) -> Result<(), TryReserveError> {
    Vec::<u8>::new().try_reserve(usize::MAX)
}

/// Refuses a setup's room, as a full memory would.
fn refuse_setup(_: &mut Vec<(Setup, RenderContext)>) -> Result<(), TryReserveError> {
    Vec::<u8>::new().try_reserve(usize::MAX)
}

/// A log with one setup made, in `context`.
fn set_up_in(context: RenderContext) -> ShownLog {
    let mut log = ShownLog::new();
    log.set_up(context);
    log
}

#[test]
fn holds_nothing_when_new() {
    let log = ShownLog::new();
    assert_eq!(log, ShownLog::default(), "the default");
    assert_eq!(
        (log.runs(), log.lost(), log.last_setup().number()),
        (&[][..], 0, 0),
        "nothing logged"
    );
    assert_eq!(log.images().count(), 0, "nothing shown");
}

#[test]
fn keeps_one_run_per_stretch_of_consecutive_images() {
    let ntsc = live(24_000, 1001);
    let mut log = set_up_in(ntsc);
    // A stretch, a dropped image, a held one, a seek back.
    for index in [5, 6, 7, 9, 9, 3, 4] {
        log.record(Setup::from(1), ImageIndex(index));
    }
    assert_eq!(
        spans(&log),
        vec![(5, 7), (9, 9), (3, 4)],
        "a run per stretch, a held image logged once"
    );
    assert!(
        log.runs()
            .iter()
            .all(|run| (run.setup().number(), run.context()) == (1, ntsc)),
        "each run's setup and context"
    );
    assert_eq!(log.lost(), 0, "nothing lost");
}

#[test]
fn starts_a_run_after_the_last_index() {
    let mut log = set_up_in(live(1, 1));
    for index in [u64::MAX - 1, u64::MAX, 0, 1] {
        log.record(Setup::from(1), ImageIndex(index));
    }
    assert_eq!(
        spans(&log),
        vec![(u64::MAX - 1, u64::MAX), (0, 1)],
        "no image follows the last"
    );
}

#[test]
fn gives_each_image_shown_its_setup_context_and_instant_in_order() {
    let ntsc = live(24_000, 1001);
    let fast = RenderContext::new(
        ImageRate::new(1000, 1).expect("a valid rate"),
        Shutter::HALF,
    );
    let mut log = set_up_in(ntsc);
    log.set_up(fast);
    let shown = [(1, 2), (1, 3), (2, 999), (2, 1000), (1, 4), (1, 0)];
    for (setup, index) in shown {
        log.record(Setup::from(setup), ImageIndex(index));
    }
    let expected: Vec<Shown> = shown
        .iter()
        .map(|&(setup, index)| {
            let context = if setup == 1 { ntsc } else { fast };
            Shown::Image(ShownImage {
                setup: Setup::from(setup),
                context,
                at: Instant::of_image(context.rate(), ImageIndex(index)),
            })
        })
        .collect();
    assert_eq!(log.images().collect::<Vec<_>>(), expected, "in order");
    let Some(Shown::Image(image)) = log.images().nth(2) else {
        panic!("a third image");
    };
    assert_eq!(
        (image.setup(), image.context(), image.at()),
        (
            Setup::from(2),
            fast,
            Instant::of_image(fast.rate(), ImageIndex(999))
        ),
        "an image's own setup, context and instant"
    );
    let run = log.runs().first().expect("a run");
    assert_eq!(
        run.instants().collect::<Vec<_>>(),
        vec![
            Instant::of_image(ntsc.rate(), ImageIndex(2)),
            Instant::of_image(ntsc.rate(), ImageIndex(3))
        ],
        "a run's own instants"
    );
}

#[test]
fn logs_an_image_rendered_before_a_setup_under_its_own_setup() {
    let first = live(60, 1);
    let second = live(24_000, 1001);
    let mut log = set_up_in(first);
    log.record(Setup::from(1), ImageIndex(4));
    log.set_up(second);
    // Image 5, rendered under the first setup, reaches the screen after the second.
    log.record(Setup::from(1), ImageIndex(5));
    log.record(Setup::from(2), ImageIndex(6));
    log.record(Setup::from(2), ImageIndex(7));
    let runs: Vec<(u64, RenderContext, u64, u64)> = log
        .runs()
        .iter()
        .map(|run| {
            (
                run.setup().number(),
                run.context(),
                run.first().0,
                run.last().0,
            )
        })
        .collect();
    assert_eq!(
        runs,
        vec![(1, first, 4, 5), (2, second, 6, 7)],
        "each image under the setup that rendered it"
    );
    assert_eq!(log.last_setup().number(), 2, "two setups");
}

#[test]
fn starts_a_run_at_each_setup() {
    let context = live(60, 1);
    let mut log = set_up_in(context);
    log.record(Setup::from(1), ImageIndex(4));
    log.set_up(context);
    log.record(Setup::from(2), ImageIndex(5));
    log.record(Setup::from(2), ImageIndex(6));
    log.set_up(context);
    log.set_up(context);
    log.record(Setup::from(4), ImageIndex(7));
    assert_eq!(spans(&log), vec![(4, 4), (5, 6), (7, 7)], "a run per setup");
    let setups: Vec<u64> = log.runs().iter().map(|run| run.setup().number()).collect();
    assert_eq!(setups, vec![1, 2, 4], "each run's setup");
    let shown: Vec<Result<u64, u64>> = log
        .images()
        .map(|item| match item {
            Shown::Image(image) => Ok(image.setup().number()),
            Shown::Lost(lost) => Err(lost),
        })
        .collect();
    assert_eq!(
        shown,
        vec![Ok(1), Ok(2), Ok(2), Ok(4)],
        "each image's setup"
    );
}

#[test]
fn counts_an_image_of_a_setup_it_does_not_hold() {
    let mut log = ShownLog::new();
    log.record(Setup::from(0), ImageIndex(1));
    assert_eq!((spans(&log), log.lost()), (vec![], 1), "before any setup");
    log.set_up(live(30, 1));
    log.record(Setup::from(1), ImageIndex(2));
    log.record(Setup::from(2), ImageIndex(3));
    assert_eq!(
        (spans(&log), log.lost()),
        (vec![(2, 2)], 2),
        "a setup not made"
    );
    // Lost in between: image 3 of setup 1 starts a run rather than claim it followed image 2.
    log.record(Setup::from(1), ImageIndex(3));
    assert_eq!(spans(&log), vec![(2, 2), (3, 3)], "no run across a loss");
}

#[test]
fn counts_an_image_the_memory_cannot_log_and_spans_no_gap() {
    let mut log = set_up_in(live(30, 1));
    log.record(Setup::from(1), ImageIndex(1));
    // A run that grows needs no room; one that starts does.
    log.record_with(Setup::from(1), ImageIndex(2), refuse);
    log.record_with(Setup::from(1), ImageIndex(7), refuse);
    log.record_with(Setup::from(1), ImageIndex(9), refuse);
    assert_eq!(spans(&log), vec![(1, 2)], "the runs logged");
    assert_eq!(log.lost(), 2, "the images lost");
    // After a refusal, a run still grows without the heap, but none can: each image that would
    // start one is counted, until the host drains the runs.
    log.record_with(Setup::from(1), ImageIndex(10), refuse);
    assert_eq!(
        (spans(&log), log.lost()),
        (vec![(1, 2)], 3),
        "a start after a loss needs room again"
    );
    // Image 3 follows image 2, but images were lost in between: it starts a run, which says
    // how many.
    log.record(Setup::from(1), ImageIndex(3));
    log.record(Setup::from(1), ImageIndex(4));
    assert_eq!(spans(&log), vec![(1, 2), (3, 4)], "no run across a loss");
    let lost: Vec<u64> = log.runs().iter().map(Run::lost_before).collect();
    assert_eq!(lost, vec![0, 3], "each run's gap before it");
}

#[test]
fn marks_where_the_memory_could_not_log() {
    // Two starts refused between two runs: one gap, of two, before the second.
    let mut log = set_up_in(live(30, 1));
    log.record(Setup::from(1), ImageIndex(1));
    log.record(Setup::from(1), ImageIndex(2));
    log.record_with(Setup::from(1), ImageIndex(7), refuse);
    log.record_with(Setup::from(1), ImageIndex(9), refuse);
    log.record(Setup::from(1), ImageIndex(10));
    assert_eq!(
        marks(&log),
        vec![Ok(at30(1, 1)), Ok(at30(1, 2)), Err(2), Ok(at30(1, 10))],
        "the gap in its place"
    );
    // A loss after the last run: a gap at the end.
    log.record_with(Setup::from(1), ImageIndex(12), refuse);
    assert_eq!(
        marks(&log),
        vec![
            Ok(at30(1, 1)),
            Ok(at30(1, 2)),
            Err(2),
            Ok(at30(1, 10)),
            Err(1)
        ],
        "the gap at the end"
    );
    // Across a setup: the loss before it, before its first run; the setup's own loss and its
    // images counted with it.
    log.set_up(live(30, 1));
    log.set_up_with(live(30, 1), refuse_setup);
    log.record(Setup::from(3), ImageIndex(13));
    log.record(Setup::from(2), ImageIndex(14));
    assert_eq!(
        marks(&log),
        vec![
            Ok(at30(1, 1)),
            Ok(at30(1, 2)),
            Err(2),
            Ok(at30(1, 10)),
            Err(3),
            Ok(at30(2, 14))
        ],
        "a loss before a setup, the setup's own and its image's"
    );
    // Two losses with a run between: two gaps, the count starting again.
    log.record_with(Setup::from(2), ImageIndex(20), refuse);
    log.record(Setup::from(2), ImageIndex(21));
    log.record_with(Setup::from(2), ImageIndex(30), refuse);
    log.record(Setup::from(2), ImageIndex(31));
    assert_eq!(
        marks(&log).get(6..),
        Some(&[Err(1), Ok(at30(2, 21)), Err(1), Ok(at30(2, 31))][..]),
        "a gap each"
    );
    assert_eq!(log.lost(), 7, "every loss counted in all");
}

#[test]
fn starts_a_run_after_a_loss_rather_than_grow_across_it() {
    let mut log = set_up_in(live(30, 1));
    log.record(Setup::from(1), ImageIndex(1));
    log.record(Setup::from(1), ImageIndex(2));
    log.record_with(Setup::from(1), ImageIndex(5), refuse);
    log.record(Setup::from(1), ImageIndex(3));
    assert_eq!(spans(&log), vec![(1, 2), (3, 3)], "a run of its own");
    assert_eq!(
        marks(&log),
        vec![Ok(at30(1, 1)), Ok(at30(1, 2)), Err(1), Ok(at30(1, 3))],
        "after the gap"
    );
}

#[test]
fn counts_a_setup_the_memory_cannot_log_and_its_images() {
    let context = live(30, 1);
    let mut log = set_up_in(context);
    log.record(Setup::from(1), ImageIndex(1));
    log.set_up_with(context, refuse_setup);
    assert_eq!(
        (log.last_setup().number(), log.lost()),
        (2, 1),
        "the setup numbered, lost"
    );
    log.record(Setup::from(2), ImageIndex(2));
    assert_eq!(
        (spans(&log), log.lost()),
        (vec![(1, 1)], 2),
        "its image lost"
    );
    log.set_up(context);
    log.record(Setup::from(3), ImageIndex(3));
    assert_eq!(spans(&log), vec![(1, 1), (3, 3)], "logging goes on");
}

#[test]
fn drains_the_runs_in_order_and_logs_the_next_without_the_heap() {
    let context = live(60, 1);
    let mut log = set_up_in(context);
    for index in [0, 1, 5, 9, 9, 2] {
        log.record(Setup::from(1), ImageIndex(index));
    }
    let drained: Vec<(u64, u64)> = log
        .drain()
        .map(|run| (run.first().0, run.last().0))
        .collect();
    assert_eq!(drained, vec![(0, 1), (5, 5), (9, 9), (2, 2)], "in order");
    assert_eq!(spans(&log), vec![], "none left");
    // Image 3 follows image 2, drained: it starts a run, in the room the drained runs left.
    let ((), operations) = heap_operations_during(|| {
        for index in [3, 4, 8, 8, 1] {
            log.record(Setup::from(1), ImageIndex(index));
        }
    })
    .expect("the counting allocator is installed");
    assert_eq!(operations, 0, "three runs started in reserved room");
    assert_eq!(spans(&log), vec![(3, 4), (8, 8), (1, 1)], "logged");
}

#[test]
fn grows_a_run_without_the_heap() {
    let mut log = set_up_in(live(60, 1));
    log.record(Setup::from(1), ImageIndex(0));
    let ((), operations) = heap_operations_during(|| {
        for index in 1..=1000 {
            log.record(Setup::from(1), ImageIndex(index));
        }
    })
    .expect("the counting allocator is installed");
    assert_eq!(operations, 0, "a thousand images in one run");
    assert_eq!(spans(&log), vec![(0, 1000)], "one run");
}

#[test]
fn numbers_each_setup_after_the_last_and_saturates() {
    assert_eq!(Setup::default().number(), 0, "none");
    assert_eq!(
        Setup::from(0).next(),
        Setup::from(1),
        "the first after none"
    );
    assert_eq!(Setup::from(41).next().number(), 42, "the next");
    assert_eq!(
        Setup::from(u64::MAX).next(),
        Setup::from(u64::MAX),
        "the last stays"
    );
    let mut log = ShownLog::new();
    log.set_up(live(30, 1));
    assert_eq!(log.last_setup(), Setup::from(1), "a log's first setup is 1");
}

#[test]
fn logs_a_held_image_once() {
    // An hour of a 24 images a second film on a 60 Hz display, as a 3:2 pulldown shows it:
    // each image held for two refreshes, then three, in turn. The cadence is the test's own.
    let cadence = [2_u64, 3];
    let refreshes = 60_u64 * 3600;
    let mut log = set_up_in(live(24, 1));
    let mut shown = 0_u64;
    let mut index = 0_u64;
    log.record(Setup::from(1), ImageIndex(0));
    let ((), operations) = heap_operations_during(|| {
        for held in cadence.iter().cycle() {
            for _ in 0..*held {
                if shown == refreshes {
                    return;
                }
                log.record(Setup::from(1), ImageIndex(index));
                shown = shown.checked_add(1).expect("an hour of refreshes");
            }
            index = index.checked_add(1).expect("an hour of images");
        }
    })
    .expect("the counting allocator is installed");
    assert_eq!(operations, 0, "an hour logged without the heap");
    // Two images every five refreshes: 86,400 images, the last 86,399.
    assert_eq!(spans(&log), vec![(0, 86_399)], "one run");
    // A still image shown for an hour at 60 Hz: one run of one image.
    let mut still = set_up_in(live(60, 1));
    for _ in 0..216_000_u32 {
        still.record(Setup::from(1), ImageIndex(0));
    }
    assert_eq!(spans(&still), vec![(0, 0)], "one image");
}

#[test]
fn logs_a_steady_drop_in_the_room_a_drain_keeps() {
    // Every other image at 60 Hz, for an hour, drained each second: each image starts a run,
    // sixty a second, in the room the first second reserved.
    let mut log = set_up_in(live(120, 1));
    let mut index = 0_u64;
    let mut second = |drained: &mut ShownLog| {
        for _ in 0..60_u32 {
            drained.record(Setup::from(1), ImageIndex(index));
            index = index.checked_add(2).expect("an hour of images");
        }
        drained.drain().count()
    };
    assert_eq!(second(&mut log), 60, "the first second's runs");
    let (drained, operations) =
        heap_operations_during(|| (1..3600_u32).map(|_| second(&mut log)).sum::<usize>())
            .expect("the counting allocator is installed");
    assert_eq!(drained, 60 * 3599, "every later second's runs");
    assert_eq!(operations, 0, "logged and drained without the heap");
}

#[test]
fn starts_a_run_for_a_held_image_after_a_loss() {
    // Image 2, then image 5 lost (a run's start the memory refused), then image 2 held on the
    // screen: logged again, after the gap, in a run of its own, and once however long it is
    // held after that.
    let mut log = set_up_in(live(30, 1));
    log.record(Setup::from(1), ImageIndex(1));
    log.record(Setup::from(1), ImageIndex(2));
    log.record_with(Setup::from(1), ImageIndex(5), refuse);
    for _ in 0..3_u32 {
        log.record(Setup::from(1), ImageIndex(2));
    }
    assert_eq!(
        marks(&log),
        vec![Ok(at30(1, 1)), Ok(at30(1, 2)), Err(1), Ok(at30(1, 2))],
        "the held image after the gap, once"
    );
    assert_eq!(log.runs().len(), 2, "a run of its own");
}
