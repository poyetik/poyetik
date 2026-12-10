//! Tests of the log of shown images: one run per stretch of consecutive images, a run started
//! at each drop, repeat, seek or change of context, every instant given back in order, and an
//! image the memory cannot log counted, never a panic.

extern crate alloc;

use alloc::collections::TryReserveError;
use alloc::vec;
use alloc::vec::Vec;

use visual_core::{ImageIndex, ImageRate, Instant, RenderContext, Shutter};
use visual_testkit::heap_operations_during;

use super::{Run, ShownLog};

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

/// Refuses a run's room, as a full memory would.
fn refuse(_: &mut Vec<Run>) -> Result<(), TryReserveError> {
    Vec::<u8>::new().try_reserve(usize::MAX)
}

#[test]
fn holds_nothing_when_new() {
    let log = ShownLog::new();
    assert_eq!(log, ShownLog::default(), "the default");
    assert_eq!((log.runs(), log.lost()), (&[][..], 0), "nothing logged");
    assert_eq!(log.shown().count(), 0, "nothing shown");
}

#[test]
fn keeps_one_run_per_stretch_of_consecutive_images() {
    let ntsc = live(24_000, 1001);
    let mut log = ShownLog::new();
    // A stretch, a dropped image, a repeated one, a seek back, then another context at the
    // image that would have followed.
    for index in [5, 6, 7, 9, 9, 3, 4] {
        log.record(ntsc, ImageIndex(index));
    }
    log.record(live(60, 1), ImageIndex(5));
    log.record(
        RenderContext::new(ntsc.rate(), Shutter::HALF),
        ImageIndex(6),
    );
    assert_eq!(
        spans(&log),
        vec![(5, 7), (9, 9), (9, 9), (3, 4), (5, 5), (6, 6)],
        "a run per stretch"
    );
    let contexts: Vec<RenderContext> = log.runs().iter().map(Run::context).collect();
    assert_eq!(
        contexts,
        vec![
            ntsc,
            ntsc,
            ntsc,
            ntsc,
            live(60, 1),
            RenderContext::new(ntsc.rate(), Shutter::HALF)
        ],
        "each run's context"
    );
    assert_eq!(log.lost(), 0, "nothing lost");
}

#[test]
fn starts_a_run_after_the_last_index() {
    let context = live(1, 1);
    let mut log = ShownLog::new();
    for index in [u64::MAX - 1, u64::MAX, 0, 1] {
        log.record(context, ImageIndex(index));
    }
    assert_eq!(
        spans(&log),
        vec![(u64::MAX - 1, u64::MAX), (0, 1)],
        "no image follows the last"
    );
}

#[test]
fn gives_each_image_shown_its_context_and_instant_in_order() {
    let ntsc = live(24_000, 1001);
    let fast = live(1000, 1);
    let mut log = ShownLog::new();
    let shown = [
        (ntsc, 2),
        (ntsc, 3),
        (ntsc, 3),
        (fast, 999),
        (fast, 1000),
        (ntsc, 0),
    ];
    for (context, index) in shown {
        log.record(context, ImageIndex(index));
    }
    let expected: Vec<(u64, RenderContext, Instant)> = shown
        .iter()
        .map(|&(context, index)| {
            (
                0,
                context,
                Instant::of_image(context.rate(), ImageIndex(index)),
            )
        })
        .collect();
    assert_eq!(log.shown().collect::<Vec<_>>(), expected, "in order");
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
fn starts_a_run_at_each_setup_whatever_the_context() {
    let context = live(60, 1);
    let mut log = ShownLog::new();
    log.record(context, ImageIndex(4));
    log.restart();
    log.record(context, ImageIndex(5));
    log.record(context, ImageIndex(6));
    log.restart();
    log.restart();
    log.record(context, ImageIndex(7));
    assert_eq!(spans(&log), vec![(4, 4), (5, 6), (7, 7)], "a run per setup");
    let setups: Vec<u64> = log.runs().iter().map(Run::setup).collect();
    assert_eq!(setups, vec![0, 1, 3], "each run's setup");
    let shown: Vec<u64> = log.shown().map(|(setup, _, _)| setup).collect();
    assert_eq!(shown, vec![0, 1, 1, 3], "each image's setup");
}

#[test]
fn counts_an_image_the_memory_cannot_log() {
    let context = live(30, 1);
    let mut log = ShownLog::new();
    log.record(context, ImageIndex(1));
    // A run that grows needs no room; one that starts does.
    log.record_with(context, ImageIndex(2), refuse);
    log.record_with(context, ImageIndex(7), refuse);
    log.record_with(context, ImageIndex(9), refuse);
    assert_eq!(spans(&log), vec![(1, 2)], "the runs logged");
    assert_eq!(log.lost(), 2, "the images lost");
    log.record(context, ImageIndex(10));
    assert_eq!(spans(&log), vec![(1, 2), (10, 10)], "logging goes on");
}

#[test]
fn grows_a_run_without_the_heap() {
    let context = live(60, 1);
    let mut log = ShownLog::new();
    log.record(context, ImageIndex(0));
    let ((), operations) = heap_operations_during(|| {
        for index in 1..=1000 {
            log.record(context, ImageIndex(index));
        }
    })
    .expect("the counting allocator is installed");
    assert_eq!(operations, 0, "a thousand images in one run");
    assert_eq!(spans(&log), vec![(0, 1000)], "one run");
}
