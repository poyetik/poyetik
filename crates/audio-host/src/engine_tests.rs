//! Tests of the safe engine the C interface drives.

#![forbid(unsafe_code)]

extern crate std;

use alloc::borrow::ToOwned;
use alloc::boxed::Box;
use alloc::string::ToString;
use alloc::vec;
use alloc::vec::Vec;

use audio_boxes::registry;
use audio_core::host::Raw;
use audio_core::{
    BLOCK_SIZE, Binary32, Binary64, BoxMode, FirstReplaced, Plan, RenderFormat, Renderer, Replaced,
    SampleRate,
};

use super::{Blocks, ChangeError, Engine, LimiterStage, MAX_PENDING_CHANGES, Output, ParamHandle};
use crate::ENGINE_BLOCK;

/// A 440 Hz sine on both channels.
const SINE: &str = r#"{"format":1,"nodes":[{"id":1,"box":"osc~"},{"id":2,"box":"dac~"}],
    "connections":[{"from":[1,0],"to":[2,0]},{"from":[1,0],"to":[2,1]}]}"#;

/// The bits of `blocks`, interleaved by channel, widened to 64 bits.
fn interleaved<const N: usize>(blocks: Blocks<'_, N>) -> Vec<u64> {
    let mut bits = Vec::new();
    for frame in 0..N {
        match blocks {
            Blocks::Binary64(channels) => {
                bits.extend(channels.iter().map(|channel| channel[frame].bits()));
            }
            Blocks::Binary32(channels) => {
                bits.extend(channels.iter().map(|channel| channel[frame].bits()));
            }
        }
    }
    bits
}

/// What the renderer gives for `blocks` blocks of `patch` at `rate` in `format`, widened
/// to 64 bits.
fn expected(
    patch: &audio_core::Patch,
    rate: SampleRate,
    format: RenderFormat,
    frames: usize,
) -> Vec<u64> {
    let wide = || {
        Plan::<Binary64, Box<dyn audio_core::BoxInstance<Binary64>>>::build(
            patch,
            &registry(),
            rate,
            audio_core::ExecutionMode::Offline,
        )
        .expect("a plan")
    };
    match format {
        RenderFormat::Binary64 => Renderer::<_, _, f64>::new(wide())
            .render(frames)
            .expect("small render")
            .iter()
            .map(|sample| sample.to_bits())
            .collect(),
        RenderFormat::Binary64AsBinary32 => Renderer::<_, _, f32>::new(wide())
            .render(frames)
            .expect("small render")
            .iter()
            .map(|sample| u64::from(sample.to_bits()))
            .collect(),
        RenderFormat::Binary32 => Renderer::<_, _, f32>::new(
            Plan::<Binary32, Box<dyn audio_core::BoxInstance<Binary32>>>::build(
                patch,
                &registry(),
                rate,
                audio_core::ExecutionMode::Offline,
            )
            .expect("a plan"),
        )
        .render(frames)
        .expect("small render")
        .iter()
        .map(|sample| u64::from(sample.to_bits()))
        .collect(),
    }
}

/// Two sines summed into the left channel of one `dac~`, the first alone on the right: a
/// channel that is a sum, flushed at delivery, and one that is not.
const SUMMED: &str = r#"{"format":1,"nodes":[{"id":1,"box":"osc~"},{"id":2,"box":"osc~","params":{"frequency":1000}},
    {"id":3,"box":"dac~"}],"connections":[{"from":[1,0],"to":[3,0]},{"from":[2,0],"to":[3,0]},{"from":[1,0],"to":[3,1]}]}"#;

#[test]
fn renders_exactly_like_the_plan_in_every_format_at_every_rate() {
    assert_eq!(
        audio_core::ENGINE_BLOCKS,
        [16, 32, 64, 128, 256, 512, 1024],
        "every engine block a build offers, each rendered below"
    );
    for text in [SINE, SUMMED] {
        // At every engine block a module is built for: the renderer's samples (the
        // engine-block law, decision 2).
        renders_like_the_renderer::<16>(text);
        renders_like_the_renderer::<32>(text);
        renders_like_the_renderer::<64>(text);
        renders_like_the_renderer::<128>(text);
        renders_like_the_renderer::<256>(text);
        renders_like_the_renderer::<512>(text);
        renders_like_the_renderer::<1024>(text);
    }
}

#[test]
fn renders_in_the_largest_engine_block_like_the_renderer() {
    // Blocks of `MAX_ENGINE_BLOCK` frames (8 MiB in binary64), the engine's buffers made on
    // the heap: a debug build renders them on a test thread's 2 MiB. One block of each
    // format at one rate, the matrix's other rates at the smaller sizes above.
    const LARGEST: usize = audio_core::MAX_ENGINE_BLOCK;
    let patch = audio_patch::parse_patch(SINE).expect("valid patch");
    let rate = SampleRate::new(44_100).expect("a valid rate");
    for format in RenderFormat::ALL {
        let mut engine = Engine::<LARGEST>::new(SINE.as_bytes(), rate.hz(), format, Output::Raw)
            .expect("valid patch");
        assert_eq!(
            interleaved(engine.process()),
            expected(&patch, rate, format, LARGEST),
            "{format}, bit-identical in blocks of {LARGEST}"
        );
    }
}

/// Renders `text` in every format at every rate of the matrix, in blocks of `N` frames, as
/// the renderer does in its default blocks.
fn renders_like_the_renderer<const N: usize>(text: &str) {
    let patch = audio_patch::parse_patch(text).expect("valid patch");
    for format in RenderFormat::ALL {
        for rate in audio_testkit::matrix::sample_rates() {
            let mut engine = Engine::<N>::new(text.as_bytes(), rate.hz(), format, Output::Raw)
                .expect("valid patch");
            assert_eq!(engine.channels(), 2, "stereo");
            // At least 640 frames and three blocks, whole blocks: every engine block
            // crosses two of its boundaries.
            let blocks = 640_usize.div_ceil(N).max(3);
            let mut actual = Vec::new();
            for _ in 0..blocks {
                actual.extend(interleaved(engine.process()));
            }
            assert_eq!(
                actual,
                expected(&patch, rate, format, blocks.saturating_mul(N)),
                "{format}, bit-identical at {} Hz in blocks of {N}",
                rate.hz()
            );
        }
    }
}

/// The changes stamped by [`stamps_like_the_default_engine_block`]: the frame, the value and
/// the ramp in microseconds (none for the parameter's own) of the sine's frequency: one
/// inside a block, one at the first frame of a block of every engine block with a 50 ms ramp
/// crossing several, one inside that running ramp, and a step at another block's first frame.
const SIZED_STAMPS: [(u64, f64, Option<u64>); 4] = [
    (100, 1000.0_f64, None),
    (1024, 1500.0_f64, Some(50_000)),
    (2000, 800.0_f64, Some(10_000)),
    (4096, 300.0_f64, Some(0)),
];

#[test]
fn stamps_a_boxs_changes_alike_at_every_engine_block() {
    // A box's driven body, its changes queued and split by the engine's blocks, gives the
    // default engine block's bits at every engine block a module is built for, at every rate
    // of the matrix and in every format (the engine-block law, decision 2, for changes).
    assert_eq!(
        audio_core::ENGINE_BLOCKS,
        [16, 32, BLOCK_SIZE, 128, 256, 512, 1024],
        "every engine block a build offers, the default compared with each other below"
    );
    stamps_like_the_default_engine_block::<16>();
    stamps_like_the_default_engine_block::<32>();
    stamps_like_the_default_engine_block::<128>();
    stamps_like_the_default_engine_block::<256>();
    stamps_like_the_default_engine_block::<512>();
    stamps_like_the_default_engine_block::<1024>();
}

/// The first 6144 frames of [`SINE`] in `format` at `rate`, in blocks of `N` frames, the
/// changes of [`SIZED_STAMPS`] stamped first if `stamped`.
fn sized_render<const N: usize>(format: RenderFormat, rate: u32, stamped: bool) -> Vec<u64> {
    let mut engine =
        Engine::<N>::new(SINE.as_bytes(), rate, format, Output::Raw).expect("valid patch");
    let frequency = engine
        .param(audio_core::NodeId(1), "frequency")
        .expect("osc~'s frequency");
    if stamped {
        for (frame, value, ramp) in SIZED_STAMPS {
            assert_eq!(
                engine.change(frequency, frame, value, ramp),
                Ok(()),
                "queued"
            );
        }
    }
    let mut bits = Vec::new();
    for _ in 0..6144_usize.div_euclid(N) {
        bits.extend(interleaved(engine.process()));
    }
    bits
}

/// Renders [`SIZED_STAMPS`] in blocks of `N` frames in every format at every rate of the
/// matrix, as in the default engine block, and other than without them.
fn stamps_like_the_default_engine_block<const N: usize>() {
    for format in RenderFormat::ALL {
        for rate in audio_testkit::matrix::sample_rates() {
            let default = sized_render::<BLOCK_SIZE>(format, rate.hz(), true);
            assert_eq!(
                sized_render::<N>(format, rate.hz(), true),
                default,
                "{format} at {} Hz in blocks of {N}",
                rate.hz()
            );
            assert_ne!(
                sized_render::<N>(format, rate.hz(), false),
                default,
                "{format} at {} Hz: the stamps act",
                rate.hz()
            );
        }
    }
}

/// A sine at 2^-126 Hz, the smallest normal binary32 frequency, at 8 kHz on both channels
/// (the conformance case `sine-1.1754944e-38-at-8k`): its first frames, about n · 2^-136,
/// are normal in binary64 and binary32 subnormals.
const SUBNORMAL_SINE: &str = r#"{"format":1,"nodes":[{"id":1,"box":"osc~","params":{"frequency":1.1754944e-38}},
    {"id":2,"box":"dac~"}],"connections":[{"from":[1,0],"to":[2,0]},{"from":[1,0],"to":[2,1]}]}"#;

#[test]
fn delivers_no_subnormal_in_any_format() {
    // Delivery is a flush point (decision 11), after the rounding to binary32: given as
    // binary32, the first block is all +0 (the binary32 box flushes its own outputs, the
    // binary64 render is flushed once rounded); binary64 keeps its normal samples; each
    // like the renderer.
    let patch = audio_patch::parse_patch(SUBNORMAL_SINE).expect("valid patch");
    let rate = SampleRate::new(8_000).expect("a supported rate");
    for format in RenderFormat::ALL {
        let mut engine =
            Engine::<ENGINE_BLOCK>::new(SUBNORMAL_SINE.as_bytes(), 8_000, format, Output::Raw)
                .expect("valid patch");
        let actual = interleaved(engine.process());
        let zeros = actual.iter().filter(|bits| **bits == 0).count();
        assert_eq!(
            zeros,
            if format == RenderFormat::Binary64 {
                2
            } else {
                2 * BLOCK_SIZE
            },
            "{format}: +0 at frame 0 only in binary64, everywhere given as binary32"
        );
        assert_eq!(
            actual,
            expected(&patch, rate, format, BLOCK_SIZE),
            "{format}, like the renderer"
        );
    }
}

#[test]
fn gives_each_format_in_its_own_width() {
    for (format, wide) in RenderFormat::ALL.into_iter().zip([true, false, false]) {
        let mut engine = Engine::<ENGINE_BLOCK>::new(SINE.as_bytes(), 48_000, format, Output::Raw)
            .expect("valid patch");
        let blocks = engine.process();
        assert_eq!(
            matches!(blocks, Blocks::Binary64(_)),
            wide,
            "{format}: binary64 blocks"
        );
        let count = match blocks {
            Blocks::Binary64(blocks) => blocks.len(),
            Blocks::Binary32(blocks) => blocks.len(),
        };
        assert_eq!(count, 2, "{format}: one block per channel");
        assert!(!blocks.as_ptr().is_null(), "{format}: an address");
        // The address of the first sample of the first block, taken apart from `as_ptr`.
        let first = match blocks {
            Blocks::Binary64(blocks) => blocks
                .first()
                .and_then(|block| block.first())
                .map(|sample| core::ptr::from_ref(sample).cast::<u8>()),
            Blocks::Binary32(blocks) => blocks
                .first()
                .and_then(|block| block.first())
                .map(|sample| core::ptr::from_ref(sample).cast::<u8>()),
        };
        assert_eq!(
            Some(blocks.as_ptr()),
            first,
            "{format}: the address of the first sample"
        );
    }
}

/// A tripwire: the engine builds its plans live, and a plan built in another execution
/// mode renders alike as long as every built-in box type runs live, which this holds.
#[test]
fn every_built_in_box_type_runs_live() {
    let registry = registry();
    let offline: Vec<&str> = registry
        .iter()
        .filter(|spec| !matches!(spec.mode(), BoxMode::LiveCapable))
        .map(|spec| spec.name())
        .collect();
    assert_eq!(
        offline,
        Vec::<&str>::new(),
        "an offline-only built-in box type: add a test that Engine::new refuses it in a \
         patch, with CoreError::OfflineOnly's message, and name it in engine::plan's \
         review in mutants-unviable.txt"
    );
}

#[test]
fn renders_without_a_heap_operation() {
    assert_eq!(
        audio_testkit::heap_operations_during(|| drop(Box::new(0_u8))),
        Ok(((), 2)),
        "heap operations are counted: an allocation and its release"
    );
    // At every engine block a module is built for.
    renders_without_a_heap_operation_in_blocks_of::<16>();
    renders_without_a_heap_operation_in_blocks_of::<32>();
    renders_without_a_heap_operation_in_blocks_of::<64>();
    renders_without_a_heap_operation_in_blocks_of::<128>();
    renders_without_a_heap_operation_in_blocks_of::<256>();
    renders_without_a_heap_operation_in_blocks_of::<512>();
    renders_without_a_heap_operation_in_blocks_of::<1024>();
}

/// Renders 100 blocks of `N` frames of a sine in every format at every rate with no heap
/// operation, from the first block of a fresh engine.
fn renders_without_a_heap_operation_in_blocks_of<const N: usize>() {
    for format in RenderFormat::ALL {
        for rate in audio_testkit::matrix::sample_rates() {
            let mut engine = Engine::<N>::new(SINE.as_bytes(), rate.hz(), format, Output::Raw)
                .expect("valid patch");
            let operations = audio_testkit::heap_operations_during(|| {
                for _ in 0_u16..100_u16 {
                    let _: Blocks<'_, N> = engine.process();
                }
            });
            assert_eq!(
                operations,
                Ok(((), 0)),
                "{format}: 100 blocks of {N} frames at {} Hz",
                rate.hz()
            );
        }
    }
}

#[test]
fn rejects_text_that_is_not_utf8() {
    for format in RenderFormat::ALL {
        let error = Engine::<ENGINE_BLOCK>::new(&[0xff], 48_000, format, Output::Raw)
            .expect_err("invalid UTF-8");
        assert_eq!(
            error, "patch is not UTF-8: invalid utf-8 sequence of 1 bytes from index 0",
            "{format}"
        );
    }
}

#[test]
fn rejects_an_unsupported_sample_rate() {
    let error =
        Engine::<ENGINE_BLOCK>::new(SINE.as_bytes(), 0, RenderFormat::Binary64, Output::Raw)
            .expect_err("rate 0");
    assert_eq!(
        error, "invalid sample rate: 0 Hz (supported: 8000 to 384000 Hz)",
        "the rate and the range"
    );
}

#[test]
fn rejects_an_unreadable_patch() {
    let error = Engine::<ENGINE_BLOCK>::new(b"{}", 48_000, RenderFormat::Binary32, Output::Raw)
        .expect_err("no format");
    assert_eq!(
        error, "invalid patch: missing field `format` at line 1 column 2",
        "explained"
    );
}

/// A draft of the next patch format is read by tests only: the engine, which every host and
/// the WebAssembly module build on, refuses one ([`audio_patch::Read::Released`]).
#[test]
fn refuses_a_draft_of_the_next_patch_format() {
    let draft = alloc::format!(
        r#"{{"format":2,"draft":{},"nodes":[],"connections":[]}}"#,
        audio_patch::DRAFT
    );
    // The patch itself, empty (finding C29 of the deep review of the event delivery).
    assert_eq!(
        audio_patch::read_patch(&draft, audio_patch::Read::Drafts),
        Ok(audio_core::Patch::new(Vec::new(), Vec::new()).expect("an empty patch")),
        "a draft its reader reads opened for drafts"
    );
    for format in RenderFormat::ALL {
        let error = Engine::<ENGINE_BLOCK>::new(draft.as_bytes(), 48_000, format, Output::Raw)
            .expect_err("a draft");
        assert_eq!(
            error, "patch format 2 is a draft, which this reader does not read (expected 1)",
            "{format}"
        );
    }
}

#[test]
fn rejects_an_invalid_plan_in_every_format() {
    let unknown = r#"{"format":1,"nodes":[{"id":1,"box":"nope~"}],"connections":[]}"#;
    for format in RenderFormat::ALL {
        let error = Engine::<ENGINE_BLOCK>::new(unknown.as_bytes(), 48_000, format, Output::Raw)
            .expect_err("unknown box");
        assert_eq!(error, "box 1: unknown box type \"nope~\"", "{format}");
    }
}

#[test]
fn reports_what_its_stage_replaced_as_it_was_given() {
    // No built-in box gives a non-finite sample: each format's stage is fed one directly,
    // after a first block, counted in that block, frame 64 + 3: as computed, or, given as
    // binary32, a finite binary64 value infinite once rounded, as given.
    let frame = u32::try_from(BLOCK_SIZE).expect("a frame count") + 3;
    for format in RenderFormat::ALL {
        let mut engine = Engine::<ENGINE_BLOCK>::new(SINE.as_bytes(), 48_000, format, Output::Raw)
            .expect("a sine");
        let _first = engine.process();
        assert_eq!(
            engine.replaced(),
            Replaced::default(),
            "{format}: a sine replaces nothing"
        );
        match &mut engine.rendering {
            super::Rendering::Binary64 { stage, .. } => {
                let _ = stage.apply(|blocks| {
                    blocks.fill(<Binary64 as audio_core::Sample>::SILENCE);
                    blocks[0][3] = Binary64::from_raw(f64::NAN);
                });
            }
            super::Rendering::Binary64AsBinary32 { stage, .. } => {
                let given = stage.apply_narrowing(|blocks| {
                    blocks.fill(<Binary64 as audio_core::Sample>::SILENCE);
                    blocks[0][3] = Binary64::from_raw(1.0e300_f64);
                });
                assert_eq!(given[0][3].bits(), 0, "replaced as given");
            }
            super::Rendering::Binary32 { stage, .. } => {
                let _ = stage.apply(|blocks| {
                    blocks.fill(<Binary32 as audio_core::Sample>::SILENCE);
                    blocks[0][3] = Binary32::from_raw(f32::NAN);
                });
            }
        }
        assert_eq!(
            engine.replaced(),
            Replaced::new(
                1,
                Some(FirstReplaced {
                    frame: u64::from(frame),
                    channel: 0
                })
            )
            .expect("one sample, its first"),
            "{format}: counted at the frame it was computed"
        );
    }
}

/// A loud stereo patch: sines of 440, 1,000 and 3,000 Hz summed on the first channel, the
/// first two on the second, well above the default ceiling, so that a protected stage
/// limits. audio-core's `takes_each_lookahead_of_the_heap_tests_phases` replays this signal,
/// and [`SILENT`]'s, with the stage and the phases of
/// [`renders_through_a_limited_stage_without_a_heap_operation_in_blocks_of`], on the limiter
/// alone: a change of either changes that test the same.
const LOUD: &str = r#"{"format":1,"nodes":[{"id":1,"box":"osc~"},{"id":2,"box":"osc~","params":{"frequency":1000}},
    {"id":3,"box":"osc~","params":{"frequency":3000}},{"id":4,"box":"dac~"}],
    "connections":[{"from":[1,0],"to":[4,0]},{"from":[2,0],"to":[4,0]},{"from":[3,0],"to":[4,0]},
    {"from":[1,0],"to":[4,1]},{"from":[2,0],"to":[4,1]}]}"#;

/// A silent stereo patch: an output box with nothing connected, so that a limiter is at
/// rest on every frame and takes each lookahead set on its next frame.
const SILENT: &str = r#"{"format":1,"nodes":[{"id":1,"box":"dac~"}],"connections":[]}"#;

/// A protected output with a maximum lookahead of 2 ms and the default settings.
fn protected() -> Output {
    Output::Protected(limiter_stage())
}

/// A limiter's stage with a maximum lookahead of 2 ms and the default settings.
const fn limiter_stage() -> LimiterStage {
    LimiterStage {
        maximum_lookahead: Binary64::new(2.0),
        detector: audio_core::Detector::Precise,
        limiter: audio_core::LimiterSettings::DEFAULT,
    }
}

#[test]
fn builds_a_limiter_stage_in_the_order_of_its_fields() {
    let settings = audio_core::LimiterSettings::DEFAULT
        .with_lookahead(Binary64::new(1.0))
        .expect("a lookahead in range");
    assert_eq!(
        LimiterStage::new(
            Binary64::new(2.5),
            audio_core::Detector::Mastering,
            settings
        ),
        LimiterStage {
            maximum_lookahead: Binary64::new(2.5),
            detector: audio_core::Detector::Mastering,
            limiter: settings,
        }
    );
}

/// The latency of a protected stage with `detector` and a maximum lookahead of `maximum`
/// milliseconds at `rate`, counted apart: the maximum lookahead in frames
/// ([`audio_testkit::frames_of_duration`]) and the detector's delay
/// ([`audio_testkit::detector_delay`]). A test sizes its work from an engine's latency only
/// once it equals this.
fn latency_of(maximum: f64, rate: SampleRate, detector: audio_core::Detector) -> usize {
    audio_testkit::frames_of_duration(maximum, rate)
        .saturating_add(audio_testkit::detector_delay(detector))
}

/// What the native renderer gives for `frames` frames of `patch` at `rate` in `format`
/// through a protected stage of `limiting`, widened to 64 bits.
fn expected_protected(
    patch: &audio_core::Patch,
    rate: SampleRate,
    format: RenderFormat,
    frames: usize,
    limiting: LimiterStage,
) -> Vec<u64> {
    fn stage<S: audio_core::Sample, D: audio_core::host::Delivered<S>>(
        rate: SampleRate,
        channels: usize,
        limiting: LimiterStage,
    ) -> audio_core::OutputStage<S, D> {
        audio_core::OutputStage::limited(
            audio_core::TruePeakLimiter::new(
                rate,
                u16::try_from(channels).expect("few channels"),
                limiting.maximum_lookahead,
                limiting.detector,
                limiting.limiter,
                audio_core::LimiterMode::Protected,
            )
            .expect("a limiter"),
        )
    }
    match format {
        RenderFormat::Binary32 => {
            let plan = Plan::<Binary32, Box<dyn audio_core::BoxInstance<Binary32>>>::build(
                patch,
                &registry(),
                rate,
                audio_core::ExecutionMode::Offline,
            )
            .expect("a plan");
            let channels = plan.channels();
            Renderer::with_stage(plan, stage::<_, f32>(rate, channels, limiting))
                .expect("the plan's channels")
                .render(frames)
                .expect("small render")
                .iter()
                .map(|sample| u64::from(sample.to_bits()))
                .collect()
        }
        wide @ (RenderFormat::Binary64 | RenderFormat::Binary64AsBinary32) => {
            let plan = Plan::<Binary64, Box<dyn audio_core::BoxInstance<Binary64>>>::build(
                patch,
                &registry(),
                rate,
                audio_core::ExecutionMode::Offline,
            )
            .expect("a plan");
            let channels = plan.channels();
            if wide == RenderFormat::Binary64 {
                Renderer::with_stage(plan, stage::<_, f64>(rate, channels, limiting))
                    .expect("the plan's channels")
                    .render(frames)
                    .expect("small render")
                    .iter()
                    .map(|sample| sample.to_bits())
                    .collect()
            } else {
                Renderer::with_stage(plan, stage::<_, f32>(rate, channels, limiting))
                    .expect("the plan's channels")
                    .render(frames)
                    .expect("small render")
                    .iter()
                    .map(|sample| u64::from(sample.to_bits()))
                    .collect()
            }
        }
    }
}

#[test]
fn limits_exactly_like_the_renderer_through_a_protected_stage_in_every_format_at_every_rate() {
    let patch = audio_patch::parse_patch(LOUD).expect("valid patch");
    for format in RenderFormat::ALL {
        for rate in audio_testkit::matrix::sample_rates() {
            let mut engine =
                Engine::<ENGINE_BLOCK>::new(LOUD.as_bytes(), rate.hz(), format, protected())
                    .expect("valid patch");
            let blocks = 40_usize;
            let mut actual = Vec::new();
            for _ in 0..blocks {
                actual.extend(interleaved(engine.process()));
            }
            assert_eq!(
                actual,
                expected_protected(&patch, rate, format, blocks * BLOCK_SIZE, limiter_stage()),
                "{format}, bit-identical at {} Hz",
                rate.hz()
            );
            assert_eq!(
                engine.latency(),
                latency_of(2.0_f64, rate, audio_core::Detector::Precise),
                "{format}: 2 ms and the precise delay at {} Hz",
                rate.hz()
            );
        }
    }
}

#[test]
fn renders_through_a_limited_stage_without_a_heap_operation() {
    // At every engine block a module is built for.
    renders_through_a_limited_stage_without_a_heap_operation_in_blocks_of::<16>();
    renders_through_a_limited_stage_without_a_heap_operation_in_blocks_of::<32>();
    renders_through_a_limited_stage_without_a_heap_operation_in_blocks_of::<64>();
    renders_through_a_limited_stage_without_a_heap_operation_in_blocks_of::<128>();
    renders_through_a_limited_stage_without_a_heap_operation_in_blocks_of::<256>();
    renders_through_a_limited_stage_without_a_heap_operation_in_blocks_of::<512>();
    renders_through_a_limited_stage_without_a_heap_operation_in_blocks_of::<1024>();
}

/// Renders blocks of `N` frames through a switchable stage, changed and switched live, in
/// every format at every rate with no heap operation.
fn renders_through_a_limited_stage_without_a_heap_operation_in_blocks_of<const N: usize>() {
    for format in RenderFormat::ALL {
        for rate in audio_testkit::matrix::sample_rates() {
            let switchable = Output::Switchable(limiter_stage());
            let mut engine = Engine::<N>::new(LOUD.as_bytes(), rate.hz(), format, switchable)
                .expect("valid patch");
            let latency = engine.latency();
            assert_eq!(
                latency,
                latency_of(2.0_f64, rate, audio_core::Detector::Precise),
                "{format}: counted apart"
            );
            // Each phase spans the latency and four blocks more: every frame of the delay
            // and of the lookahead's window is written, and leaves, in each. audio-core's
            // `takes_each_lookahead_of_the_heap_tests_phases` shows, on `LOUD`'s and
            // `SILENT`'s signals and this stage, that the frames below look for a rest with a
            // lookahead pending (the loud patch keeps the limiter limiting, so each set waits)
            // and take one (the silent patch is at rest, so each set is taken on the next
            // frame): its `heap_phase_blocks`, the order of the changes and the stage there
            // change with these. The crossfades between the modes do not arrive within them:
            // `crossfades_to_each_arrival_without_a_heap_operation` counts each to its arrival.
            let blocks = latency.div_ceil(N).saturating_add(4);
            let mut silent = Engine::<N>::new(SILENT.as_bytes(), rate.hz(), format, switchable)
                .expect("valid patch");
            let rendered = |rendering: &mut Engine<N>, count: usize| {
                for _ in 0..count {
                    let _: Blocks<'_, N> = rendering.process();
                    let _: Option<Binary64> = rendering.pending_lookahead();
                }
            };
            let phase = |rendering: &mut Engine<N>| rendered(rendering, blocks);
            let with = |lookahead: f64| {
                audio_core::LimiterSettings::DEFAULT
                    .with_lookahead(Binary64::new(lookahead))
                    .expect("in range")
            };
            let operations = audio_testkit::heap_operations_during(|| {
                phase(&mut engine);
                // Set live while it limits: each lookahead held pending, the limiter looking
                // for its rest on every frame.
                assert_eq!(engine.set_limiter(with(0.5_f64)), Ok(()), "{format}: live");
                phase(&mut engine);
                assert_eq!(
                    engine.set_limiter(with(2.0_f64)),
                    Ok(()),
                    "{format}: longer"
                );
                assert_eq!(
                    engine.set_limiter(with(1.0_f64)),
                    Ok(()),
                    "{format}: the last"
                );
                phase(&mut engine);
                // Toward protected, then back to raw, each through its crossfade.
                assert_eq!(engine.set_protected(true), Ok(()), "{format}: protected");
                phase(&mut engine);
                assert_eq!(engine.set_protected(false), Ok(()), "{format}: raw");
                phase(&mut engine);
                // Set at rest: each taken on the next frame.
                assert_eq!(
                    silent.set_limiter(with(0.5_f64)),
                    Ok(()),
                    "{format}: at rest"
                );
                phase(&mut silent);
                assert_eq!(
                    silent.set_limiter(with(2.0_f64)),
                    Ok(()),
                    "{format}: at rest again"
                );
                phase(&mut silent);
            });
            assert_eq!(
                operations,
                Ok(((), 0)),
                "{format}: {} blocks of {N} frames in each of seven phases at {} Hz",
                blocks,
                rate.hz()
            );
        }
    }
}

/// The frames a crossfade between the modes takes to arrive at most, at `rate`, computed
/// apart: what is left of its way, 1 at its start, decays by `exp(-1 / (20 ms × rate))` per
/// frame (its time constant of 20 ms) and arrives once it is at most `2^-54`, below which
/// `1 - share` rounds to 1, after `54 × ln 2 × 20 ms`, 0.7486 s of frames; 0.76 s of them
/// cover that and every rounding of the decay (each frame's, relative `2^-52`, over less than
/// 300,000 frames). audio-core's `arrives_at_each_crossfade_within_audio_hosts_heap_frames`
/// shows each crossfade arrived after these frames, not after 0.74 s of them, at every rate.
fn crossfade_frames(rate: u32) -> usize {
    usize::try_from(rate)
        .expect("a rate")
        .saturating_mul(76)
        .div_ceil(100)
}

#[test]
fn crossfades_to_each_arrival_without_a_heap_operation() {
    // At every rate and in every format, at the engine block the playground ships: a
    // switchable stage crossfaded to protected, then back to raw, each run to its arrival
    // ([`crossfade_frames`]), from the first block of a fresh engine, with no heap operation.
    // A stage of the standard detector, the cheapest, and a maximum of the default lookahead:
    // the crossfade acts on the reduction, whatever the detector and the window.
    let stage = LimiterStage {
        maximum_lookahead: Binary64::new(1.5),
        detector: audio_core::Detector::Standard,
        limiter: audio_core::LimiterSettings::DEFAULT,
    };
    for format in RenderFormat::ALL {
        for rate in audio_testkit::matrix::sample_rates() {
            let mut engine = Engine::<ENGINE_BLOCK>::new(
                LOUD.as_bytes(),
                rate.hz(),
                format,
                Output::Switchable(stage),
            )
            .expect("valid patch");
            let blocks = crossfade_frames(rate.hz()).div_ceil(ENGINE_BLOCK);
            let operations = audio_testkit::heap_operations_during(|| {
                for protected in [true, false] {
                    assert_eq!(
                        engine.set_protected(protected),
                        Ok(()),
                        "{format}: switched"
                    );
                    for _ in 0..blocks {
                        let _: Blocks<'_, ENGINE_BLOCK> = engine.process();
                    }
                }
            });
            assert_eq!(
                operations,
                Ok(((), 0)),
                "{format}: {blocks} blocks of {ENGINE_BLOCK} frames per crossfade at {} Hz",
                rate.hz()
            );
        }
    }
}

/// The modes and their names as the interfaces write them, as literals: a reorder of
/// [`super::OutputMode::ALL`] would change the codes of the C interface silently otherwise.
#[test]
fn lists_every_output_mode() {
    use super::OutputMode;
    assert_eq!(
        OutputMode::ALL.map(OutputMode::name),
        ["raw", "protected", "switchable"],
        "names, in the order of the codes"
    );
    assert_eq!(
        OutputMode::ALL,
        [
            OutputMode::Raw,
            OutputMode::Protected,
            OutputMode::Switchable
        ],
        "every mode"
    );
}

#[test]
fn builds_a_switchable_stage_raw_first_with_the_latency_of_its_limiter() {
    let mut switchable = Engine::<ENGINE_BLOCK>::new(
        LOUD.as_bytes(),
        48_000,
        RenderFormat::Binary64,
        Output::Switchable(limiter_stage()),
    )
    .expect("valid");
    let mut raw =
        Engine::<ENGINE_BLOCK>::new(LOUD.as_bytes(), 48_000, RenderFormat::Binary64, Output::Raw)
            .expect("valid");
    assert_eq!(
        switchable.latency(),
        96 + 16,
        "2 ms at 48 kHz, kept while raw"
    );
    let lead = switchable.latency() * switchable.channels();
    let delayed: Vec<u64> = (0_u8..8_u8)
        .flat_map(|_| interleaved(switchable.process()))
        .collect();
    let straight: Vec<u64> = (0_u8..8_u8)
        .flat_map(|_| interleaved(raw.process()))
        .collect();
    assert_eq!(
        delayed[lead..],
        straight[..straight.len() - lead],
        "raw first: delayed bit for bit"
    );
}

#[test]
fn tells_its_lookahead_pending_until_it_is_taken() {
    // In every format: none through a raw stage; 0.5 ms set on the loud patch once its
    // limiter limits, which it keeps doing, pending block after block; 1 ms set on the silent patch, at rest,
    // pending until its next block, which takes it; none after.
    let raw =
        Engine::<ENGINE_BLOCK>::new(LOUD.as_bytes(), 48_000, RenderFormat::Binary32, Output::Raw)
            .expect("valid");
    assert_eq!(raw.pending_lookahead(), None, "raw: no limiter");
    let with = |lookahead: f64| {
        audio_core::LimiterSettings::DEFAULT
            .with_lookahead(Binary64::new(lookahead))
            .expect("in range")
    };
    for format in RenderFormat::ALL {
        let mut loud = Engine::<ENGINE_BLOCK>::new(LOUD.as_bytes(), 48_000, format, protected())
            .expect("valid");
        assert_eq!(loud.pending_lookahead(), None, "{format}: built");
        for _ in 0_u8..20 {
            let _: Blocks<'_, ENGINE_BLOCK> = loud.process();
        }
        assert_eq!(
            loud.set_limiter(with(0.5_f64)),
            Ok(()),
            "{format}: set as it limits"
        );
        for block in 0_u8..20 {
            let _: Blocks<'_, ENGINE_BLOCK> = loud.process();
            assert_eq!(
                loud.pending_lookahead(),
                Some(Binary64::new(0.5_f64)),
                "{format}, block {block}: pending while it limits"
            );
        }
        let mut silent =
            Engine::<ENGINE_BLOCK>::new(SILENT.as_bytes(), 48_000, format, protected())
                .expect("valid");
        assert_eq!(
            silent.set_limiter(with(1.0_f64)),
            Ok(()),
            "{format}: set at rest"
        );
        assert_eq!(
            silent.pending_lookahead(),
            Some(Binary64::new(1.0_f64)),
            "{format}: pending until the next block"
        );
        let _: Blocks<'_, ENGINE_BLOCK> = silent.process();
        assert_eq!(silent.pending_lookahead(), None, "{format}: taken");
    }
}

/// A sine of 3999 Hz at 8 kHz on both channels, the live vector's patch: its samples beat
/// with a period of 4,000 frames, above a tenth of full scale from frame 128 to 3,872 of each.
const BEATING: &str = r#"{"format":1,"nodes":[{"id":1,"box":"osc~","params":{"frequency":3999}},
    {"id":2,"box":"dac~"}],"connections":[{"from":[1,0],"to":[2,0]},{"from":[1,0],"to":[2,1]}]}"#;

#[test]
fn tells_a_lookahead_pending_while_it_limits_then_taken_at_the_rest_after() {
    // In every format, in blocks of 64 frames, the transition the status is for: 1 ms set while the beating sine
    // limits under -20 dBTP, pending block after block; a refused command (a lookahead above
    // the maximum of 2 ms) keeps it pending; the ceiling raised to 0 dBTP over the signal at
    // block 20 with a release of 10 ms, it stays pending until the rest `K + 1` frames after
    // that block starts, `K = 5,718` frames for 10 ms at 8 kHz (`round(71/c) + 2`, `c = 1 -
    // e^(-1/80)`, computed apart), so through block 108, and is taken in block 109; none after.
    let with = |ceiling: f64, lookahead: f64, release: f64| {
        audio_core::LimiterSettings::new(
            Binary64::new(ceiling),
            Binary64::new(lookahead),
            Binary64::new(release),
            Binary64::new(0.5),
        )
        .expect("settings")
    };
    let stage = Output::Protected(LimiterStage {
        limiter: with(-20.0_f64, 1.5_f64, 100.0_f64),
        ..limiter_stage()
    });
    for format in RenderFormat::ALL {
        let mut engine =
            Engine::<64>::new(BEATING.as_bytes(), 8_000, format, stage).expect("valid");
        for block in 0_usize..140 {
            if block == 5 {
                assert_eq!(
                    engine.set_limiter(with(-20.0_f64, 1.0_f64, 100.0_f64)),
                    Ok(()),
                    "{format}: set as it limits"
                );
            }
            if block == 10 {
                assert!(
                    engine
                        .set_limiter(with(-20.0_f64, 3.0_f64, 100.0_f64))
                        .is_err(),
                    "{format}: above the maximum, refused"
                );
            }
            if block == 20 {
                assert_eq!(
                    engine.set_limiter(with(0.0_f64, 1.0_f64, 10.0_f64)),
                    Ok(()),
                    "{format}: raised over the signal"
                );
            }
            let _: Blocks<'_, 64> = engine.process();
            assert_eq!(
                engine.pending_lookahead(),
                (5..109).contains(&block).then_some(Binary64::new(1.0_f64)),
                "{format}, block {block}"
            );
        }
    }
}

#[test]
fn tells_a_lookahead_set_in_the_tail_pending_until_the_rest() {
    // In every format, in blocks of 64 frames: the ceiling raised to 0 dBTP over the beating
    // sine at block 20 with a release of 10 ms, so that no frame needs a reduction from then
    // on; a lookahead of 1 ms set at block 60, 2,560 frames (32 release time constants) into
    // the tail, is pending from that block, through block 108, and in force from block 109, the
    // rest `K + 1` frames after block 20 starts, `K = 5,718` frames for 10 ms at 8 kHz, as
    // `tells_a_lookahead_pending_while_it_limits_then_taken_at_the_rest_after` derives it:
    // pending is not "limiting" (decision 12).
    let with = |ceiling: f64, lookahead: f64, release: f64| {
        audio_core::LimiterSettings::new(
            Binary64::new(ceiling),
            Binary64::new(lookahead),
            Binary64::new(release),
            Binary64::new(0.5),
        )
        .expect("settings")
    };
    let stage = Output::Protected(LimiterStage {
        limiter: with(-20.0_f64, 1.5_f64, 100.0_f64),
        ..limiter_stage()
    });
    for format in RenderFormat::ALL {
        let mut engine =
            Engine::<64>::new(BEATING.as_bytes(), 8_000, format, stage).expect("valid");
        for block in 0_usize..140 {
            if block == 20 {
                assert_eq!(
                    engine.set_limiter(with(0.0_f64, 1.5_f64, 10.0_f64)),
                    Ok(()),
                    "{format}: raised over the signal"
                );
            }
            if block == 60 {
                assert_eq!(
                    engine.set_limiter(with(0.0_f64, 1.0_f64, 10.0_f64)),
                    Ok(()),
                    "{format}: set in the tail"
                );
                assert_eq!(
                    engine.pending_lookahead(),
                    Some(Binary64::new(1.0_f64)),
                    "{format}: pending as soon as it is set"
                );
            }
            let _: Blocks<'_, 64> = engine.process();
            assert_eq!(
                engine.pending_lookahead(),
                (60..109).contains(&block).then_some(Binary64::new(1.0_f64)),
                "{format}, block {block}"
            );
        }
    }
}

#[test]
fn changes_its_limiter_live_and_refuses_without_one() {
    let mut raw =
        Engine::<ENGINE_BLOCK>::new(LOUD.as_bytes(), 48_000, RenderFormat::Binary32, Output::Raw)
            .expect("valid");
    assert_eq!(raw.latency(), 0, "raw: no latency");
    let refusal = Err("the output stage is raw: it has no limiter to set".to_owned());
    assert_eq!(
        raw.set_limiter(audio_core::LimiterSettings::DEFAULT),
        refusal,
        "no limiter to set"
    );
    assert_eq!(raw.set_protected(false), refusal, "nor to switch");
    for format in RenderFormat::ALL {
        let mut engine = Engine::<ENGINE_BLOCK>::new(LOUD.as_bytes(), 48_000, format, protected())
            .expect("valid");
        assert_eq!(engine.latency(), 96 + 16, "{format}: 2 ms at 48 kHz");
        let longer = audio_core::LimiterSettings::new(
            Binary64::new(-1.0),
            Binary64::new(3.0),
            Binary64::new(100.0),
            Binary64::new(0.5),
        )
        .expect("settings");
        assert_eq!(
            engine.set_limiter(longer),
            Err("limiter lookahead 3 ms is above its maximum of 2 ms".to_owned()),
            "{format}: above the maximum"
        );
        assert_eq!(
            engine.set_limiter(audio_core::LimiterSettings::DEFAULT),
            Ok(()),
            "{format}"
        );
        assert_eq!(
            engine.set_protected(true),
            Ok(()),
            "{format}: protected, as it was"
        );
    }
    let wrong = Output::Protected(LimiterStage {
        maximum_lookahead: Binary64::new(9.0),
        detector: audio_core::Detector::Precise,
        limiter: audio_core::LimiterSettings::DEFAULT,
    });
    for format in RenderFormat::ALL {
        assert_eq!(
            Engine::<ENGINE_BLOCK>::new(LOUD.as_bytes(), 48_000, format, wrong).map(|_| ()),
            Err("limiter maximum lookahead 9 ms is out of range (0.5 to 5 ms)".to_owned()),
            "{format}: a maximum out of range"
        );
    }
}

#[test]
fn switches_only_a_switchable_stage_to_raw() {
    let locked =
        Err("the output stage is protected: only a switchable stage is switched to raw".to_owned());
    let no_limiter = Err("the output stage is raw: it has no limiter to set".to_owned());
    let switchable = Output::Switchable(limiter_stage());
    for format in RenderFormat::ALL {
        let build = |output| {
            Engine::<ENGINE_BLOCK>::new(LOUD.as_bytes(), 48_000, format, output).expect("valid")
        };
        let mut raw = build(Output::Raw);
        assert_eq!(
            raw.set_protected(true),
            no_limiter,
            "{format}: raw, toward protected"
        );
        assert_eq!(
            raw.set_protected(false),
            no_limiter,
            "{format}: raw, toward raw"
        );
        // A protected stage told to go raw renders on bit for bit as one never told.
        let mut protected_told = build(protected());
        let mut untouched = build(protected());
        assert_eq!(
            protected_told.set_protected(false),
            locked,
            "{format}: protected, toward raw"
        );
        assert_eq!(
            protected_told.set_protected(true),
            Ok(()),
            "{format}: protected, as it is"
        );
        // Past the latency of 112 frames (2 ms at 48 kHz and the precise detector's 16) and
        // the second of a crossfade, 48,000 frames: a crossfade started would show.
        for block in 0..800_u16 {
            assert_eq!(
                interleaved(protected_told.process()),
                interleaved(untouched.process()),
                "{format}: block {block}, still protected"
            );
        }
        let mut switched = build(switchable);
        assert_eq!(
            switched.set_protected(true),
            Ok(()),
            "{format}: switchable, toward protected"
        );
        assert_eq!(
            switched.set_protected(false),
            Ok(()),
            "{format}: switchable, toward raw"
        );
    }
}

/// A conformance case as the engine renders it: its name, its patch, its rate, its frames
/// and its output stage.
struct Case {
    /// Its file name, in `conformance/cases/` and `conformance/patches/`.
    name: alloc::string::String,
    /// Its patch, as the engine reads it.
    patch: Vec<u8>,
    /// Its sample rate, in hertz.
    rate: u32,
    /// The frames rendered.
    frames: usize,
    /// Its output stage: raw, or protected with its lookahead (also the maximum) and detector,
    /// the limiter's other settings the defaults, as `audio-cli` renders it.
    output: Output,
}

/// The output stage of a case's `output` JSON object, raw when it has none: a raw one
/// carries no setting, a protected one its lookahead and detector.
fn case_output(output: Option<&serde_json::Value>) -> Output {
    let Some(output) = output else {
        return Output::Raw;
    };
    if output["mode"].as_str() == Some("raw") {
        assert_eq!(
            output.as_object().map(serde_json::Map::len),
            Some(1),
            "a raw output carries no setting"
        );
        return Output::Raw;
    }
    assert_eq!(
        output["mode"].as_str(),
        Some("protected"),
        "a mode of the case format"
    );
    let lookahead = Binary64::from_raw(output["lookahead"].as_f64().expect("a lookahead"));
    let name = output["detector"].as_str();
    let detector = audio_core::Detector::ALL
        .into_iter()
        .find(|detector| Some(detector.name()) == name)
        .expect("a detector of the case format");
    Output::Protected(LimiterStage {
        maximum_lookahead: lookahead,
        detector,
        limiter: audio_core::LimiterSettings::DEFAULT
            .with_lookahead(lookahead)
            .expect("a valid lookahead"),
    })
}

/// Every case of the conformance corpus, by name.
fn corpus() -> Vec<Case> {
    let cases = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/cases");
    let patches =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/patches");
    let mut names: Vec<alloc::string::String> = std::fs::read_dir(&cases)
        .expect("the corpus")
        .map(|entry| {
            entry
                .expect("a case")
                .file_name()
                .into_string()
                .expect("a UTF-8 name")
        })
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let case: serde_json::Value =
                serde_json::from_slice(&std::fs::read(cases.join(&name)).expect("a case file"))
                    .expect("valid JSON");
            Case {
                patch: std::fs::read(patches.join(&name)).expect("its patch"),
                rate: u32::try_from(case["sample_rate"].as_u64().expect("a rate"))
                    .expect("a 32-bit rate"),
                frames: usize::try_from(case["frames"].as_u64().expect("frames"))
                    .expect("frames in memory"),
                output: case_output(case.get("output")),
                name,
            }
        })
        .collect()
}

/// The bits of `case` rendered in `format` by an engine of blocks of `N` frames: its
/// first `frames` frames, interleaved, widened to 64 bits.
fn render_case<const N: usize>(case: &Case, format: RenderFormat) -> Vec<u64> {
    let mut engine =
        Engine::<N>::new(&case.patch, case.rate, format, case.output).expect("a valid case");
    let mut bits = Vec::new();
    for _ in 0..case.frames.div_ceil(N) {
        bits.extend(interleaved(engine.process()));
    }
    bits.truncate(case.frames.saturating_mul(engine.channels()));
    bits
}

/// The one case rendered in blocks of `MAX_ENGINE_BLOCK` frames: the limited one, so that
/// the output stage's limiter runs at that size too. Every case at that size is too slow
/// for a debug build (a block of 2^20 frames per box, format and case).
const LARGEST_BLOCK_CASE: &str = "sine-1000-limited-at-48k.json";

#[test]
fn renders_every_conformance_case_alike_at_every_engine_block_of_the_matrix() {
    // The engine-block law (decision 2) on the corpus, through the safe engine: in every
    // format, the bits of the default engine block at every size of the matrix.
    let corpus = corpus();
    assert!(
        corpus.iter().any(|case| case.name == LARGEST_BLOCK_CASE),
        "the case rendered at the largest engine block is in the corpus"
    );
    let mut sizes = Vec::new();
    for case in &corpus {
        for format in RenderFormat::ALL {
            let default = render_case::<BLOCK_SIZE>(case, format);
            assert!(!default.is_empty(), "{}: samples", case.name);
            let mut rendered = vec![
                (1, render_case::<1>(case, format)),
                (16, render_case::<16>(case, format)),
                (32, render_case::<32>(case, format)),
                (64, render_case::<64>(case, format)),
                (128, render_case::<128>(case, format)),
                (256, render_case::<256>(case, format)),
                (441, render_case::<441>(case, format)),
                (512, render_case::<512>(case, format)),
                (1024, render_case::<1024>(case, format)),
            ];
            if case.name == LARGEST_BLOCK_CASE {
                const LARGEST: usize = audio_core::MAX_ENGINE_BLOCK;
                rendered.push((LARGEST, render_case::<LARGEST>(case, format)));
            }
            for (frames, bits) in rendered {
                assert_eq!(
                    audio_testkit::first_difference(&bits, &default),
                    None,
                    "{} in {format}: blocks of {frames} frames change the bits (the first \
                     sample that differs: index, these blocks, the default)",
                    case.name
                );
                sizes.push(frames);
            }
        }
    }
    sizes.sort_unstable();
    sizes.dedup();
    assert_eq!(
        sizes,
        audio_testkit::matrix::ENGINE_BLOCK_SIZES,
        "every engine block of the test matrix"
    );
}

#[test]
fn the_corpus_renders_through_every_detector_of_the_engine() {
    // A detector no case renders through has no bits proven the same natively and in
    // WebAssembly: the detectors the cases name are exactly the engine's, by name.
    let mut named: Vec<&str> = corpus()
        .iter()
        .filter_map(|case| match case.output {
            Output::Protected(stage) | Output::Switchable(stage) => Some(stage.detector.name()),
            Output::Raw => None,
        })
        .collect();
    named.sort_unstable();
    named.dedup();
    let mut engine: Vec<&str> = audio_core::Detector::ALL
        .iter()
        .map(|detector| detector.name())
        .collect();
    engine.sort_unstable();
    assert_eq!(named, engine, "the detectors of the corpus");
}

/// A patch of `count` sines, from 100 Hz up by 997 Hz each, summed into the left channel of
/// one `dac~` (a peak of nearly `count`), the first alone on the right.
fn sines(count: u32) -> alloc::string::String {
    let nodes: Vec<alloc::string::String> = (1..=count)
        .map(|id| {
            let hz = 997_u32
                .saturating_mul(id.saturating_sub(1))
                .saturating_add(100);
            alloc::format!(r#"{{"id":{id},"box":"osc~","params":{{"frequency":{hz}}}}}"#)
        })
        .collect();
    let dac = count.saturating_add(1);
    let mut cables: Vec<alloc::string::String> = (1..=count)
        .map(|id| alloc::format!(r#"{{"from":[{id},0],"to":[{dac},0]}}"#))
        .collect();
    cables.push(alloc::format!(r#"{{"from":[1,0],"to":[{dac},1]}}"#));
    alloc::format!(
        r#"{{"format":1,"nodes":[{},{{"id":{dac},"box":"dac~"}}],"connections":[{}]}}"#,
        nodes.join(","),
        cables.join(",")
    )
}

/// The largest magnitude the engine gives over `blocks` blocks, widened to binary64, and
/// the bits it gives ([`interleaved`]).
fn largest_given(engine: &mut Engine, blocks: usize) -> (f64, Vec<u64>) {
    let mut largest = 0.0_f64;
    let mut bits = Vec::new();
    for _ in 0..blocks {
        let given = engine.process();
        bits.extend(interleaved(given));
        let magnitudes: Vec<f64> = match given {
            Blocks::Binary64(channels) => channels
                .iter()
                .flatten()
                .map(|sample| sample.raw().abs())
                .collect(),
            Blocks::Binary32(channels) => channels
                .iter()
                .flatten()
                .map(|sample| f64::from(sample.raw().abs()))
                .collect(),
        };
        largest = magnitudes.into_iter().fold(largest, crate::tests::larger);
    }
    (largest, bits)
}

#[test]
fn holds_the_ceiling_with_no_slack_as_given_in_every_format_at_every_rate() {
    // The ceilings, each with its amplitude `10^(dB/20)` in binary64 computed apart (as the
    // limiter's own sweep writes them; at -20 dBTP, `exp(-20 × fl(ln 10 / 20))` rounds 2 ulps
    // below 0.1, to `0x3fb9999999999998`): every sample given is at or below it, with no
    // slack, in the format given, binary64 given as binary32 included, whose rounding to the
    // nearest binary32 could otherwise lift a sample at the ceiling above it.
    let ceilings = [
        (-20.0_f64, 0.099_999_999_999_999_98_f64),
        (-1.0_f64, 0.891_250_938_133_745_6_f64),
        (0.0_f64, 1.0_f64),
    ];
    let detectors = audio_core::Detector::ALL;
    let mut index = 0_usize;
    for format in RenderFormat::ALL {
        for rate in audio_testkit::matrix::sample_rates() {
            for count in [2_u32, 9] {
                let (decibels, amplitude) = ceilings[index.rem_euclid(ceilings.len())];
                // Each maximum lookahead.
                let maximum = [0.5_f64, 5.0_f64][index.rem_euclid(2)];
                let detector = detectors[index.div_euclid(2).rem_euclid(detectors.len())];
                let settings = audio_core::LimiterSettings::new(
                    Binary64::new(decibels),
                    Binary64::new(maximum),
                    Binary64::new(10.0),
                    Binary64::new(1.0),
                )
                .expect("settings");
                let limiting = LimiterStage {
                    maximum_lookahead: Binary64::new(maximum),
                    detector,
                    limiter: settings,
                };
                let output = Output::Protected(limiting);
                let mut engine =
                    Engine::<ENGINE_BLOCK>::new(sines(count).as_bytes(), rate.hz(), format, output)
                        .expect("a loud patch");
                let latency = engine.latency();
                assert_eq!(
                    latency,
                    latency_of(maximum, rate, detector),
                    "{format}: counted apart"
                );
                // Past the latency by a window and 1,024 frames more.
                let frames = latency.saturating_mul(2).saturating_add(1_024);
                let blocks = frames.div_ceil(ENGINE_BLOCK);
                let (peak, bits) = largest_given(&mut engine, blocks);
                assert!(
                    peak <= amplitude,
                    "{format} at {} Hz, {count} sines, {decibels} dBTP, {maximum} ms, \
                     {detector:?}: {peak} above {amplitude}",
                    rate.hz()
                );
                assert!(
                    peak >= amplitude / 2.0_f64,
                    "{format} at {} Hz: {peak}, silenced",
                    rate.hz()
                );
                // Every sample that of the core's stage with the same settings, whose gain
                // the limiter's own tests hold exactly: a setting the engine lost or changed
                // fails here, where half the ceiling cannot see a decibel.
                assert_eq!(
                    bits,
                    expected_protected(
                        &audio_patch::parse_patch(&sines(count)).expect("valid patch"),
                        rate,
                        format,
                        blocks * ENGINE_BLOCK,
                        limiting,
                    ),
                    "{format} at {} Hz, {count} sines: the renderer's bits",
                    rate.hz()
                );
                index = index.saturating_add(1);
            }
        }
    }
}

/// The engine block the live vector's changes are timed in, the default one, which the
/// WebAssembly module `engine.wasm` is built for (`@poyetik/audio-wasm`'s
/// `DEFAULT_ENGINE_BLOCK`).
const LIVE_BLOCK: usize = BLOCK_SIZE;

/// The keys of `map`, a map of the live vector's JSON, sorted.
fn keys_of(map: &serde_json::Value) -> Vec<&str> {
    map.as_object()
        .expect("a map")
        .keys()
        .map(alloc::string::String::as_str)
        .collect()
}

/// The limiter's settings of a map of the live vector's JSON: its ceiling, lookahead,
/// release and adaptivity, and nothing else.
fn live_settings(settings: &serde_json::Value) -> audio_core::LimiterSettings {
    let keys = keys_of(settings);
    assert_eq!(
        keys,
        ["adaptivity", "ceiling", "lookahead", "release"],
        "the keys of a limiter's settings"
    );
    let value = |key: &str| Binary64::from_raw(settings[key].as_f64().expect("a number"));
    audio_core::LimiterSettings::new(
        value("ceiling"),
        value("lookahead"),
        value("release"),
        value("adaptivity"),
    )
    .expect("settings within their ranges")
}

/// A change of the live vector, as written: the limiter's settings, or a parameter's change
/// (its box, its name, its frame inside its block, its value and its ramp in microseconds,
/// none for its parameter's own).
#[derive(Debug, Clone)]
enum LiveChange {
    /// The limiter's settings.
    Limiter(audio_core::LimiterSettings),
    /// A parameter's change.
    Param {
        /// Its box, by its id in the patch.
        node: u32,
        /// Its parameter, by its name.
        name: alloc::string::String,
        /// Its frame inside its block.
        frame: u64,
        /// Its value.
        value: f64,
        /// Its ramp, in microseconds, none for its parameter's own.
        ramp: Option<u64>,
    },
}

/// The lookahead of each limiter's change of the live vector in a render: as written, or the
/// first settings' kept.
#[derive(Debug, Clone, Copy)]
enum Lookaheads {
    /// As each change writes it.
    Written,
    /// The first settings', in every change.
    First,
}

/// The parameters' changes of the live vector in a render: made, left out, or made but one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParamChanges {
    /// Made, as written.
    Made,
    /// Left out, the limiter's changes alone made.
    Left,
    /// Made, but the change of this index among the vector's changes.
    AllBut(usize),
}

/// The largest whole number every reader of the live vector holds exactly: 2^53 - 1, the
/// largest integer a JavaScript number holds exactly, so that `@poyetik/audio-wasm`'s test
/// reader takes the same integers as this one.
const LIVE_WHOLE_MAX: u64 = 9_007_199_254_740_991;

/// The whole number at `key` of `json`, from 0 to `max`; none when it is anything else (a
/// fraction, a negative number, a number written with a fraction or an exponent, which
/// `serde_json` reads as a float, `null`, absent).
fn live_whole(json: &serde_json::Value, key: &str, max: u64) -> Option<u64> {
    json.get(key)
        .and_then(serde_json::Value::as_u64)
        .filter(|whole| *whole <= max)
}

/// The changes of the live vector `vector`, each with the block it is set before, as
/// written: its keys exactly `block` and one of `limiter` and `param`, a parameter's change
/// with its ramp or without it, its integers whole numbers within [`LIVE_WHOLE_MAX`] (a box
/// within 32 bits), its value finite.
///
/// # Errors
///
/// Returns why not, naming the change by its index and block, in the words of
/// `@poyetik/audio-wasm`'s test reader, and of `audio-cli` for a change of both kinds or of
/// neither.
fn live_changes(
    vector: &serde_json::Value,
) -> Result<Vec<(u64, LiveChange)>, alloc::string::String> {
    vector["changes"]
        .as_array()
        .expect("a list of changes")
        .iter()
        .enumerate()
        .map(|(index, change)| {
            let block = live_whole(change, "block", LIVE_WHOLE_MAX).ok_or_else(|| {
                alloc::format!(
                    "change {index}: its block is not a whole number from 0 to {LIVE_WHOLE_MAX}"
                )
            })?;
            let at = |why: &str| alloc::format!("change {index} at block {block}: {why}");
            let change_keys = keys_of(change);
            if change_keys == ["block", "limiter"] {
                return Ok((
                    block,
                    LiveChange::Limiter(live_settings(&change["limiter"])),
                ));
            }
            if change_keys != ["block", "param"] {
                return Err(at(
                    "a change sets either the limiter or a parameter, exactly one",
                ));
            }
            let param = &change["param"];
            let param_keys = keys_of(param);
            if param_keys != ["box", "frame", "name", "ramp", "value"]
                && param_keys != ["box", "frame", "name", "value"]
            {
                return Err(at(
                    "a parameter's change has not exactly the keys box, name, frame, value and \
                     optionally ramp",
                ));
            }
            let whole = |key: &str, max: u64| {
                live_whole(param, key, max).ok_or_else(|| {
                    at(&alloc::format!(
                        "its {key} is not a whole number from 0 to {max}"
                    ))
                })
            };
            let node = whole("box", u64::from(u32::MAX))?;
            let frame = whole("frame", LIVE_WHOLE_MAX)?;
            let ramp = param
                .get("ramp")
                .map(|_| whole("ramp", LIVE_WHOLE_MAX))
                .transpose()?;
            let value = param["value"]
                .as_f64()
                .filter(|value| value.is_finite())
                .ok_or_else(|| at("its value is not a finite number"))?;
            let name = param["name"]
                .as_str()
                .ok_or_else(|| at("its name is not a string"))?;
            Ok((
                block,
                LiveChange::Param {
                    node: u32::try_from(node).expect("within 32 bits"),
                    name: name.into(),
                    frame,
                    value,
                    ramp,
                },
            ))
        })
        .collect()
}

/// The block of each change of `changes` and, for a parameter's change, its frame inside it.
fn live_stamps(changes: &[(u64, LiveChange)]) -> Vec<(u64, Option<u64>)> {
    changes
        .iter()
        .map(|(block, change)| {
            let frame = match change {
                LiveChange::Limiter(_) => None,
                LiveChange::Param { frame, .. } => Some(*frame),
            };
            (*block, frame)
        })
        .collect()
}

/// Why a live vector of `frames` frames, its changes at the blocks `at` of [`LIVE_BLOCK`]
/// frames, each with the frame inside its block of a parameter's change, is refused, as
/// `audio-cli` and `@poyetik/audio-wasm`'s tests refuse it (the shared corpus
/// `conformance/invalid/live/`): frames above 2^29 (the longest case), a change at or past
/// the end, or after one at a later block, or a parameter's change at a frame past its
/// block; none when it is taken.
fn live_refusal(frames: u64, at: &[(u64, Option<u64>)]) -> Option<alloc::string::String> {
    if frames > 536_870_912 {
        return Some(alloc::format!(
            "frames must be at most 536870912, got {frames}"
        ));
    }
    let blocks = usize::try_from(frames).unwrap_or(usize::MAX) / LIVE_BLOCK;
    let mut earlier = 0;
    for (block, frame) in at.iter().copied() {
        if usize::try_from(block).unwrap_or(usize::MAX) >= blocks {
            return Some(alloc::format!(
                "a change at block {block}, past the end of its {blocks} blocks"
            ));
        }
        if block < earlier {
            return Some(alloc::format!(
                "a change at block {block} after one at block {earlier}, out of order"
            ));
        }
        if let Some(frame) =
            frame.filter(|frame| usize::try_from(*frame).unwrap_or(usize::MAX) >= LIVE_BLOCK)
        {
            return Some(alloc::format!(
                "a parameter's change at frame {frame} of block {block}, past its {LIVE_BLOCK} \
                 frames"
            ));
        }
        earlier = block;
    }
    None
}

/// The render hash of `bits`, interleaved samples of `channels` channels at `rate` widened
/// to 64 bits ([`interleaved`]), rendered in `format` in the engine's arithmetic mode.
fn hash_of(
    format: RenderFormat,
    rate: SampleRate,
    channels: usize,
    bits: &[u64],
) -> audio_hash::RenderHash {
    if format == RenderFormat::Binary64 {
        let samples: Vec<f64> = bits.iter().map(|bits| f64::from_bits(*bits)).collect();
        return audio_hash::render_hash(
            rate,
            channels,
            audio_hash::Samples::Binary64(&samples),
            audio_core::MODE,
        )
        .expect("whole frames");
    }
    let samples: Vec<f32> = bits
        .iter()
        .map(|bits| f32::from_bits(u32::try_from(*bits).expect("32 bits")))
        .collect();
    let given = if format == RenderFormat::Binary32 {
        audio_hash::Samples::Binary32(&samples)
    } else {
        audio_hash::Samples::Binary64AsBinary32(&samples)
    };
    audio_hash::render_hash(rate, channels, given, audio_core::MODE).expect("whole frames")
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the vector read whole, its control and its hashes in one place"
)]
fn renders_the_live_vector_with_its_hashes() {
    // The live vector, the limiter's settings changed between engine blocks and the
    // oscillator's frequency stamped at frames inside them
    // (`conformance/live.json`: lookaheads set while it limits, held pending, a
    // ceiling raised over the signal, so that it rests and takes the last one, longer and
    // shorter, each pending then taken; two lookaheads set between the same blocks, and one
    // set back, which drops the one pending; a ceiling, a release and an adaptivity changed
    // with the lookahead and between; each regime asserted by its pending trace; then the
    // oscillator's frequency stamped inside blocks, ramped, at its own ramp and stepped, one
    // in the block of a limiter's change, its effect asserted by a control), read whole,
    // its keys exactly these: rendered natively through the safe engine in blocks of the
    // default size in every render format, each render's hash is the one
    // `conformance/live-references.json` holds (`audio-cli bless` writes it, `audio-cli
    // check` requires it), which `@poyetik/audio-wasm`'s tests check the WebAssembly module
    // renders too, so that a live change gives the same bits natively and in WebAssembly
    // (decision 12).
    let vector: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/live.json"),
        )
        .expect("the live vector"),
    )
    .expect("valid JSON");
    let keys = keys_of(&vector);
    assert_eq!(
        keys,
        ["changes", "frames", "output", "patch", "sample_rate"],
        "the keys of the live vector"
    );
    let patches =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/patches");
    let patch = std::fs::read(patches.join(alloc::format!(
        "{}.json",
        vector["patch"].as_str().expect("a patch's name")
    )))
    .expect("the patch, one of the corpus");
    let rate = u32::try_from(vector["sample_rate"].as_u64().expect("a rate")).expect("32 bits");
    let frames = vector["frames"].as_u64().expect("frames");
    assert_eq!(
        usize::try_from(frames).expect("frames") % LIVE_BLOCK,
        0,
        "whole blocks"
    );
    let written = live_changes(&vector).expect("the live vector's changes");
    assert_eq!(
        live_refusal(frames, &live_stamps(&written)),
        None,
        "a valid live vector"
    );
    let changes: Vec<(usize, LiveChange)> = written
        .into_iter()
        .map(|(block, change)| (usize::try_from(block).expect("a block"), change))
        .collect();
    let rendered = usize::try_from(frames).expect("frames") / LIVE_BLOCK;
    let output = &vector["output"];
    let output_keys = keys_of(output);
    assert_eq!(
        output_keys,
        ["detector", "limiter", "maximum_lookahead", "mode"],
        "the keys of its output stage"
    );
    assert_eq!(output["mode"].as_str(), Some("protected"), "protected");
    let detector = audio_core::Detector::ALL
        .into_iter()
        .find(|detector| Some(detector.name()) == output["detector"].as_str())
        .expect("a detector of the engine");
    let stage = Output::Protected(LimiterStage {
        maximum_lookahead: Binary64::from_raw(
            output["maximum_lookahead"].as_f64().expect("a maximum"),
        ),
        detector,
        limiter: live_settings(&output["limiter"]),
    });
    // Its hashes, which `audio-cli bless` (`cargo xtask bless`) writes beside it.
    let references: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../conformance/live-references.json"),
        )
        .expect("the live vector's hashes"),
    )
    .expect("valid JSON");
    let hash_keys = keys_of(&references);
    assert_eq!(
        hash_keys,
        ["binary32", "binary64", "binary64-as-binary32"],
        "one hash per render format"
    );
    let sample_rate = SampleRate::new(rate).expect("a rate of the engine");
    // Its render in `format`, each limiter's change with its lookahead as `lookaheads` says,
    // and its parameters' changes as `params` says.
    let render = |format: RenderFormat, lookaheads: Lookaheads, params: ParamChanges| {
        let mut engine =
            Engine::<LIVE_BLOCK>::new(&patch, rate, format, stage).expect("a valid patch");
        let mut bits = Vec::new();
        let mut pending = Vec::new();
        for block in 0..rendered {
            for (index, (_, change)) in changes
                .iter()
                .enumerate()
                .filter(|(_, (at, _))| *at == block)
            {
                match change {
                    LiveChange::Limiter(settings) => {
                        let settings = match lookaheads {
                            Lookaheads::First => settings
                                .with_lookahead(live_settings(&output["limiter"]).lookahead())
                                .expect("in range"),
                            Lookaheads::Written => *settings,
                        };
                        assert_eq!(
                            engine.set_limiter(settings),
                            Ok(()),
                            "{format}: block {block}"
                        );
                    }
                    LiveChange::Param {
                        node,
                        name,
                        frame,
                        value,
                        ramp,
                    } => {
                        if params == ParamChanges::Left || params == ParamChanges::AllBut(index) {
                            continue;
                        }
                        let handle = engine
                            .param(audio_core::NodeId(*node), name)
                            .expect("a parameter of the patch");
                        let at = u64::try_from(block * LIVE_BLOCK).expect("64 bits") + frame;
                        assert_eq!(
                            engine.change(handle, at, *value, *ramp),
                            Ok(()),
                            "{format}: block {block}"
                        );
                    }
                }
            }
            bits.push(interleaved(engine.process()));
            pending.push(engine.pending_lookahead().map(Binary64::raw));
        }
        (bits, engine.channels(), pending)
    };
    // Its control, in bits: rendered with no lookahead ever changed, it gives the same blocks
    // until after the first block whose change raises the ceiling to 0 dBTP over the signal
    // (each lookahead set before it, as the signal is limited, held pending; taken at once,
    // it would change the next block), and other blocks after it (the lookahead taken at the
    // limiter's rest changes the limited blocks after it).
    let (live, _, trace) = render(
        RenderFormat::Binary64,
        Lookaheads::Written,
        ParamChanges::Made,
    );
    let (unchanged, _, _) = render(
        RenderFormat::Binary64,
        Lookaheads::First,
        ParamChanges::Made,
    );
    // Its regimes, read after each block (`Engine::pending_lookahead`): 5 ms pending from
    // block 10, replaced at 12 by 2 ms (0.5 then 2 ms set between the same blocks), taken at
    // the rest after the ceiling raised at 20, longer; 4.9 ms pending from 140, dropped by the
    // set back of 145; 0.6 ms set at 255 while it limits again under -20 dBTP, pending, taken
    // at the rest after the ceiling raised at 260, shorter. Each rest comes `K + 1` frames
    // after the raise's block starts, the last need and the release set both there, `K =
    // round(71/c) + 2` for 10 ms at 8 kHz, `c = 1 - e^(-1/80) = 0.0124222`, computed apart:
    // `71/c = 5,715.6`, `K = 5,718`; the block taking it ends no longer pending.
    let count = 5_718;
    let taken = |raise: usize| (raise * LIVE_BLOCK + count) / LIVE_BLOCK;
    let expected: Vec<Option<f64>> = (0..rendered)
        .map(|block| match block {
            10..12 => Some(5.0_f64),
            _ if (12..taken(20)).contains(&block) => Some(2.0_f64),
            140..145 => Some(4.9_f64),
            _ if (255..taken(260)).contains(&block) => Some(0.6_f64),
            _ => None,
        })
        .collect();
    assert_eq!(
        (taken(20), taken(260)),
        (109, 349),
        "the rests, counted apart"
    );
    assert_eq!(trace, expected, "pending after each block");
    let first_set = changes.first().map(|(block, _)| *block).expect("a change");
    let raised = changes
        .iter()
        .find(|(_, change)| {
            matches!(
                change,
                LiveChange::Limiter(settings) if settings.ceiling() == Binary64::new(0.0)
            )
        })
        .map(|(block, _)| *block)
        .expect("a ceiling raised to 0 dBTP");
    let apart = live
        .iter()
        .zip(&unchanged)
        .position(|(live, unchanged)| live != unchanged);
    assert!(
        apart.is_some_and(|block| block > raised) && first_set < raised,
        "first apart at {apart:?}, set first at {first_set}, raised at {raised}"
    );
    // Its parameters' control, in bits: rendered with no parameter's change, it gives the
    // same blocks until the block of the first, the first after the limiter's last rest
    // (block 349, `taken(260)`). The pending lookaheads are the same with them or without
    // them by the vector's construction, not by the parameters: every limiter's change from
    // the first parameter's change on keeps the lookahead in force, asserted here.
    let (still, _, still_trace) = render(
        RenderFormat::Binary64,
        Lookaheads::Written,
        ParamChanges::Left,
    );
    let first_param = changes
        .iter()
        .find(|(_, change)| matches!(change, LiveChange::Param { .. }))
        .map(|(block, _)| *block)
        .expect("a parameter's change");
    assert!(first_param > taken(260), "after the last rest");
    let in_force = changes
        .iter()
        .rev()
        .find_map(|(block, change)| match change {
            LiveChange::Limiter(settings) if *block < first_param => Some(settings.lookahead()),
            LiveChange::Limiter(_) | LiveChange::Param { .. } => None,
        })
        .expect("a limiter's change before the parameters'");
    for (block, change) in &changes {
        if let LiveChange::Limiter(settings) = change {
            assert!(
                *block < first_param || settings.lookahead() == in_force,
                "block {block}: the lookahead in force kept"
            );
        }
    }
    assert_eq!(
        still_trace, trace,
        "the same pending lookaheads, by construction"
    );
    assert_eq!(
        live.iter()
            .zip(&still)
            .position(|(live, still)| live != still),
        Some(first_param),
        "first apart at the first parameter's change"
    );
    // Each parameter's change acts: rendered without it alone, the vector gives the same
    // blocks before its own block, and another in it or in the next, since a ramp starts
    // from the value it replaces at its frame and the output stage delays every sample by its
    // latency, so that a change late in its block (frame 63 at block 370) is heard in the
    // next.
    for (index, (block, change)) in changes.iter().enumerate() {
        if matches!(change, LiveChange::Param { .. }) {
            let (without, _, _) = render(
                RenderFormat::Binary64,
                Lookaheads::Written,
                ParamChanges::AllBut(index),
            );
            let parted = live
                .iter()
                .zip(&without)
                .position(|(live, without)| live != without);
            assert!(
                parted.is_some_and(|at| at == *block || at == *block + 1),
                "change {index} at block {block}: first apart at {parted:?}"
            );
        }
    }
    // Each regime the vector names is reached, at the blocks written for it, read from its
    // changes alone: a ramp crossing its block's end (its own ramp, `osc~`'s 20 ms, when it
    // gives none), its own ramp, a step, a change in the block of a limiter's change, a
    // change inside the running ramp of the one before, a ramp to 0 Hz and one from it, a
    // value above the range clamped, `-0`, and a value flushed below 2^-126.
    let own = 20_000_u64;
    let spec = registry()
        .into_iter()
        .find(|spec| spec.name() == "osc~")
        .expect("osc~");
    let frequency = spec
        .params()
        .iter()
        .find(|param| param.name() == "frequency")
        .expect("its frequency");
    assert!(
        matches!(frequency.kind(), audio_core::ParamKind::Continuous { ramp, .. } if ramp == own),
        "osc~'s own ramp, 20 ms"
    );
    assert!(
        frequency.accepts(20_000.0_f64) && !frequency.accepts(30_000.0_f64),
        "osc~'s range, to 20 kHz"
    );
    let frames_of = |microseconds: u64| {
        let product = microseconds * u64::from(rate);
        assert_eq!(product % 1_000_000, 0, "a whole number of frames");
        product / 1_000_000
    };
    let block_frames = u64::try_from(LIVE_BLOCK).expect("64 bits");
    let params: Vec<(usize, u64, f64, u64)> = changes
        .iter()
        .filter_map(|(block, change)| match change {
            LiveChange::Param {
                frame, value, ramp, ..
            } => Some((*block, *frame, *value, frames_of(ramp.unwrap_or(own)))),
            LiveChange::Limiter(_) => None,
        })
        .collect();
    let blocks_where = |regime: &dyn Fn(usize) -> bool| -> Vec<usize> {
        (0..params.len())
            .filter(|each| regime(*each))
            .map(|each| params[each].0)
            .collect()
    };
    let at = |each: usize| {
        let (block, frame, _, _) = params[each];
        u64::try_from(block).expect("64 bits") * block_frames + frame
    };
    let ramp_of = |each: usize| {
        changes
            .iter()
            .filter_map(|(_, change)| match change {
                LiveChange::Param { ramp, .. } => Some(*ramp),
                LiveChange::Limiter(_) => None,
            })
            .nth(each)
            .expect("a parameter's change")
    };
    let value = |each: usize| params[each].2;
    let before = |each: usize| each.checked_sub(1);
    let regimes: [(&str, Vec<usize>, Vec<usize>); 10] = [
        (
            "crossing its block's end",
            blocks_where(&|each| params[each].1 + params[each].3 > block_frames),
            vec![362, 370, 387],
        ),
        (
            "its own ramp",
            blocks_where(&|each| ramp_of(each).is_none()),
            vec![362, 387],
        ),
        (
            "a step",
            blocks_where(&|each| ramp_of(each) == Some(0)),
            vec![385, 393, 395, 396, 398],
        ),
        (
            "in a limiter's change's block",
            blocks_where(&|each| {
                changes.iter().any(|(block, change)| {
                    *block == params[each].0 && matches!(change, LiveChange::Limiter(_))
                })
            }),
            vec![370],
        ),
        (
            "inside the running ramp before it",
            blocks_where(&|each| {
                before(each).is_some_and(|earlier| at(each) < at(earlier) + params[earlier].3)
            }),
            vec![388],
        ),
        (
            "a ramp to 0 Hz",
            blocks_where(&|each| value(each).to_bits() == 0 && params[each].3 > 0),
            vec![390],
        ),
        (
            "a ramp from 0 Hz",
            blocks_where(&|each| {
                before(each).is_some_and(|earlier| value(earlier) == 0.0_f64)
                    && value(each) != 0.0_f64
                    && params[each].3 > 0
            }),
            vec![391],
        ),
        (
            "a value above the range",
            blocks_where(&|each| !frequency.accepts(value(each)) && value(each) > 0.0_f64),
            vec![393],
        ),
        (
            "-0",
            blocks_where(&|each| value(each).to_bits() == (-0.0_f64).to_bits()),
            vec![395],
        ),
        (
            "a value below 2^-126",
            blocks_where(&|each| {
                value(each) != 0.0_f64 && value(each).abs() < f64::from(f32::MIN_POSITIVE)
            }),
            vec![398],
        ),
    ];
    for (regime, reached, blocks) in regimes {
        assert_eq!(reached, blocks, "{regime}");
    }
    for format in RenderFormat::ALL {
        let (blocks, channels, _) = render(format, Lookaheads::Written, ParamChanges::Made);
        let bits: Vec<u64> = blocks.into_iter().flatten().collect();
        let hash = hash_of(format, sample_rate, channels, &bits);
        assert_eq!(
            alloc::format!("{hash}"),
            references[format.name()].as_str().expect("a hash"),
            "{format}: the live vector's hash"
        );
    }
}

/// Each live vector of the shared rejection corpus (`conformance/invalid/live/`), by its
/// name, and the reason this reader gives for it: the words of `@poyetik/audio-wasm`'s test
/// reader, and of `audio-cli` for a change's places and kinds and a parameter of no box,
/// `serde_json`'s own where it cannot parse the vector (a number out of range); `audio-cli`'s
/// own reasons are serde's for a value of a field.
const INVALID_LIVE: [(&str, &str); 16] = [
    (
        "change-at-the-end",
        "a change at block 10, past the end of its 10 blocks",
    ),
    (
        "change-block-fractional",
        "change 0: its block is not a whole number from 0 to 9007199254740991",
    ),
    (
        "change-of-both-kinds",
        "change 0 at block 2: a change sets either the limiter or a parameter, exactly one",
    ),
    (
        "change-of-neither-kind",
        "change 0 at block 2: a change sets either the limiter or a parameter, exactly one",
    ),
    (
        "change-past-the-end",
        "a change at block 4294967296, past the end of its 10 blocks",
    ),
    (
        "changes-out-of-order",
        "a change at block 2 after one at block 3, out of order",
    ),
    (
        "frames-above-the-limit",
        "frames must be at most 536870912, got 536870976",
    ),
    (
        "param-box-above-32-bits",
        "change 0 at block 2: its box is not a whole number from 0 to 4294967295",
    ),
    (
        "param-frame-fractional",
        "change 0 at block 2: its frame is not a whole number from 0 to 9007199254740991",
    ),
    (
        "param-frame-negative",
        "change 0 at block 2: its frame is not a whole number from 0 to 9007199254740991",
    ),
    (
        "param-frame-past-its-block",
        "a parameter's change at frame 64 of block 3, past its 64 frames",
    ),
    (
        "param-frame-written-as-a-float",
        "change 0 at block 2: its frame is not a whole number from 0 to 9007199254740991",
    ),
    (
        "param-key-unknown",
        "change 0 at block 2: a parameter's change has not exactly the keys box, name, frame, value and optionally ramp",
    ),
    (
        "param-of-no-box",
        "change 0 at block 2: a change of a parameter of no box of the patch, \"frequency\" of box 9",
    ),
    (
        "param-ramp-null",
        "change 0 at block 2: its ramp is not a whole number from 0 to 9007199254740991",
    ),
    (
        "param-value-out-of-range",
        "number out of range at line 12 column 482",
    ),
];

#[test]
fn refuses_every_live_vector_of_the_shared_invalid_corpus() {
    // Every file of the corpus, and none other, is refused for the reason its name gives,
    // and the live vector is taken; and a vector at the limits is taken: 2^29 frames, a change
    // at its last block, two at the same block.
    // Why this reader refuses the live vector `bytes`: it does not parse, a change is not one
    // it reads (`live_changes`), a change's place is refused (`live_refusal`), or a parameter
    // is of no box of its patch, in `audio-cli`'s words; none when it is taken.
    let live_vector_refusal = |bytes: &[u8]| -> Option<alloc::string::String> {
        let vector: serde_json::Value = match serde_json::from_slice(bytes) {
            Ok(vector) => vector,
            Err(error) => return Some(error.to_string()),
        };
        let changes = match live_changes(&vector) {
            Ok(changes) => changes,
            Err(why) => return Some(why),
        };
        if let Some(why) = live_refusal(
            vector["frames"].as_u64().expect("frames"),
            &live_stamps(&changes),
        ) {
            return Some(why);
        }
        let patches =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/patches");
        let patch = std::fs::read(patches.join(alloc::format!(
            "{}.json",
            vector["patch"].as_str().expect("a patch's name")
        )))
        .expect("the patch, one of the corpus");
        let rate = u32::try_from(vector["sample_rate"].as_u64().expect("a rate")).expect("32 bits");
        let engine = Engine::<LIVE_BLOCK>::new(&patch, rate, RenderFormat::Binary64, Output::Raw)
            .expect("a valid patch");
        changes
            .iter()
            .enumerate()
            .find_map(|(index, (block, change))| match change {
                LiveChange::Param { node, name, .. }
                    if engine.param(audio_core::NodeId(*node), name).is_none() =>
                {
                    Some(alloc::format!(
                        "change {index} at block {block}: a change of a parameter of no box of the \
                         patch, {name:?} of box {node}"
                    ))
                }
                LiveChange::Limiter(_) | LiveChange::Param { .. } => None,
            })
    };
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/invalid/live");
    let mut names: Vec<alloc::string::String> = std::fs::read_dir(&dir)
        .expect("the invalid live corpus")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .into_string()
                .expect("a UTF-8 name")
        })
        .collect();
    names.sort();
    assert_eq!(
        names,
        INVALID_LIVE.map(|(name, _)| alloc::format!("{name}.json")),
        "the corpus, each file with its reason"
    );
    for (name, reason) in INVALID_LIVE {
        assert_eq!(
            live_vector_refusal(
                &std::fs::read(dir.join(alloc::format!("{name}.json"))).expect("a vector")
            ),
            Some(reason.to_owned()),
            "{name}"
        );
    }
    // The live vector itself is taken.
    assert_eq!(
        live_vector_refusal(&std::fs::read(dir.join("../../live.json")).expect("the vector")),
        None,
        "the live vector"
    );
    assert_eq!(
        live_refusal(
            536_870_912,
            &[(0, None), (8_388_607, Some(63)), (8_388_607, None)]
        ),
        None,
        "at the limits"
    );
    assert_eq!(
        live_refusal(640, &[(9, Some(64))]),
        Some("a parameter's change at frame 64 of block 9, past its 64 frames".to_owned()),
        "one frame past its block"
    );
    assert_eq!(
        live_refusal(536_870_912, &[(8_388_608, None)]),
        Some("a change at block 8388608, past the end of its 8388608 blocks".to_owned()),
        "one past its last block"
    );
}

/// A stamp of a schedule: the block before which it is stamped, its frame, its value and
/// its ramp, for the frequency of `SINE`'s oscillator.
type Stamp = (usize, u64, f64, Option<u64>);

/// Stamped out of frame order, two pairs at one frame, a ramp across the boundary of the
/// first block of 64 frames, a ramp of no frame, and, before block 3 (frame 192), one late change.
const STAMPS: [Stamp; 7] = [
    (0, 300, 880.0, None),
    (0, 10, 220.0, Some(1_500)),
    (0, 300, 660.0, Some(0)),
    (0, 10, 1_000.0, None),
    (0, 60, 330.0, Some(700)),
    (3, 250, 990.0, Some(2_000)),
    (3, 100, 550.0, None),
];

/// The stamps of `STAMPS` each block of 64 frames applies, by index, in the order the plan
/// is given them: by frame, in the order stamped within a frame, the late one first.
const ACTING: [&[usize]; 5] = [&[1, 3, 4], &[], &[], &[6, 5], &[0, 2]];

/// How many changes are pending after each block of `ACTING`.
const PENDING_AFTER: [usize; 5] = [2, 2, 2, 2, 0];

/// The bits of `ACTING`'s blocks of `SINE` at `rate`, rendered by its live plan computing in
/// `S` and given each change of a block in that order, each sample given as `D` and
/// widened to 64 bits by `bits`.
fn acting_render<S: audio_core::Sample, D: audio_core::host::Delivered<S>>(
    rate: SampleRate,
    bits: fn(D) -> u64,
) -> Vec<u64> {
    let patch = audio_patch::parse_patch(SINE).expect("a patch");
    let mut plan = audio_boxes::EnginePlan::<S, 64>::build(
        &patch,
        &registry(),
        rate,
        audio_core::ExecutionMode::Live,
    )
    .expect("a plan");
    let frequency = plan
        .param(audio_core::NodeId(1), "frequency")
        .expect("osc~'s frequency");
    let mut out = vec![[S::ZERO; 64]; plan.channels()];
    let mut rendered = Vec::new();
    for acting in ACTING {
        let changes: Vec<audio_core::Change> = acting
            .iter()
            .map(|&index| {
                let (_, frame, value, ramp) = STAMPS[index];
                audio_core::Change::at(frame, frequency, value, ramp)
            })
            .collect();
        assert_eq!(
            plan.process_changes(&mut out, &changes),
            changes.len(),
            "the plan takes every change of its block"
        );
        for frame in 0..64 {
            rendered.extend(out.iter().map(|channel| bits(D::deliver(channel[frame]))));
        }
    }
    rendered
}

#[test]
fn resolves_a_parameter_by_its_box_and_its_name() {
    let patch = audio_patch::parse_patch(SINE).expect("a patch");
    let plan = audio_boxes::EnginePlan::<Binary64, ENGINE_BLOCK>::build(
        &patch,
        &registry(),
        SampleRate::new(44_100).expect("a rate"),
        audio_core::ExecutionMode::Live,
    )
    .expect("a plan");
    for format in RenderFormat::ALL {
        let engine = Engine::<ENGINE_BLOCK>::new(SINE.as_bytes(), 44_100, format, Output::Raw)
            .expect("valid patch");
        let frequency = plan.param(audio_core::NodeId(1), "frequency");
        assert!(frequency.is_some(), "{format}: osc~ has a frequency");
        assert_eq!(
            engine.param(audio_core::NodeId(1), "frequency"),
            frequency.map(ParamHandle),
            "{format}"
        );
        assert_eq!(
            engine.param(audio_core::NodeId(3), "frequency"),
            None,
            "{format}: no box 3"
        );
        assert_eq!(
            engine.param(audio_core::NodeId(1), "frequenc"),
            None,
            "{format}: no such name"
        );
        assert_eq!(
            engine.param(audio_core::NodeId(2), "frequency"),
            None,
            "{format}: dac~'s"
        );
    }
}

/// Renders `ACTING`'s blocks of `SINE` through an engine of `format` at `rate`, stamping each
/// change of `STAMPS` before its block, and checks how many are pending after each.
fn stamped_render(format: RenderFormat, rate: SampleRate) -> Vec<u64> {
    let mut engine =
        Engine::<64>::new(SINE.as_bytes(), rate.hz(), format, Output::Raw).expect("valid patch");
    let frequency = engine
        .param(audio_core::NodeId(1), "frequency")
        .expect("osc~'s frequency");
    let mut rendered = Vec::new();
    for (block, after) in PENDING_AFTER.into_iter().enumerate() {
        for &(before, frame, value, ramp) in &STAMPS {
            if before == block {
                assert_eq!(engine.change(frequency, frame, value, ramp), Ok(()));
            }
        }
        rendered.extend(interleaved(engine.process()));
        assert_eq!(
            engine.pending(),
            after,
            "{format} at {} Hz: after block {block}",
            rate.hz()
        );
    }
    rendered
}

#[test]
fn applies_its_stamps_by_frame_in_the_order_stamped_within_a_frame_in_every_format_at_every_rate() {
    for rate in audio_testkit::matrix::sample_rates() {
        let still = |format| {
            let mut engine = Engine::<64>::new(SINE.as_bytes(), rate.hz(), format, Output::Raw)
                .expect("valid patch");
            (0..ACTING.len())
                .flat_map(|_| interleaved(engine.process()))
                .collect::<Vec<u64>>()
        };
        for (format, expected) in [
            (
                RenderFormat::Binary64,
                acting_render::<Binary64, f64>(rate, f64::to_bits),
            ),
            (
                RenderFormat::Binary64AsBinary32,
                acting_render::<Binary64, f32>(rate, |sample| u64::from(sample.to_bits())),
            ),
            (
                RenderFormat::Binary32,
                acting_render::<Binary32, f32>(rate, |sample| u64::from(sample.to_bits())),
            ),
        ] {
            let rendered = stamped_render(format, rate);
            assert_eq!(rendered, expected, "{format} at {} Hz", rate.hz());
            assert_ne!(
                rendered,
                still(format),
                "{format} at {} Hz: the changes act",
                rate.hz()
            );
        }
    }
}

#[test]
fn refuses_a_change_beyond_its_queue_and_keeps_the_queue_it_had() {
    let full = || {
        let mut engine =
            Engine::<64>::new(SINE.as_bytes(), 48_000, RenderFormat::Binary64, Output::Raw)
                .expect("valid patch");
        let frequency = engine
            .param(audio_core::NodeId(1), "frequency")
            .expect("osc~'s frequency");
        for (stamp, value) in (0_u64..).zip(
            [200.0_f64, 300.0_f64, 400.0_f64, 500.0_f64]
                .into_iter()
                .cycle(),
        ) {
            if engine.pending() == MAX_PENDING_CHANGES {
                break;
            }
            assert_eq!(
                engine.change(frequency, stamp % 256, value, Some(100)),
                Ok(())
            );
        }
        (engine, frequency)
    };
    let (mut refused, frequency) = full();
    let (mut kept, _) = full();
    assert_eq!(
        refused.change(frequency, 0, 7_000.0, None),
        Err(ChangeError::Full),
        "a change beyond the queue"
    );
    assert_eq!(
        ChangeError::Full.to_string(),
        "the engine holds 1024 pending changes already: the change is refused"
    );
    assert_eq!(
        super::FULL,
        alloc::format!(
            "the engine holds {MAX_PENDING_CHANGES} pending changes already: the change is refused"
        ),
        "the message states the queue's capacity"
    );
    assert_eq!(refused.pending(), MAX_PENDING_CHANGES);
    for block in 0_u8..5_u8 {
        assert_eq!(
            interleaved(refused.process()),
            interleaved(kept.process()),
            "block {block}: the refused change is not queued"
        );
    }
    assert_eq!(refused.pending(), 0, "every change acted within 256 frames");
}

#[test]
fn stamps_and_applies_a_full_queue_without_a_heap_operation() {
    for format in RenderFormat::ALL {
        let mut engine =
            Engine::<64>::new(SINE.as_bytes(), 96_000, format, Output::Raw).expect("valid patch");
        let frequency = engine
            .param(audio_core::NodeId(1), "frequency")
            .expect("osc~'s frequency");
        let operations = audio_testkit::heap_operations_during(|| {
            // Stamped from the last frame down, so that each goes to the queue's front.
            for stamp in (0..1_024_u64).rev() {
                assert_eq!(engine.change(frequency, stamp, 300.0, Some(50)), Ok(()));
            }
            assert_eq!(
                engine.change(frequency, 0, 300.0, None),
                Err(ChangeError::Full)
            );
            for _ in 0_u8..16_u8 {
                let _: Blocks<'_, 64> = engine.process();
            }
        });
        assert_eq!(operations, Ok(((), 0)), "{format}");
        assert_eq!(
            engine.pending(),
            0,
            "{format}: every change acted within 1,024 frames"
        );
    }
}
