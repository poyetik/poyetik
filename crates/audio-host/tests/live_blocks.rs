//! The output stage's live commands across engine blocks (#24 step 120): a limiter set
//! live, a switchable stage switched to protected and back while its crossfade runs, and a
//! lookahead held pending while the limiter limits then taken at its rest, rendered by the
//! safe engine at every engine block a build offers and at 1 frame, in every render format,
//! at every rate of the matrix. A command of the output stage takes no frame: it acts from
//! the next block the engine processes, so a command given between blocks lands on a frame
//! that depends on the engine block. Each command is therefore given before a frame that
//! starts a block at every size (a multiple of the largest), where the engine-block law
//! (`spec/engine-design.md`, decision 2) holds across them: the same bits at every engine
//! block as in the largest. A host that splits engine blocks into buffers of its own and
//! gives commands between them is another path, #24 step 225.
//!
//! An integration test, so that no mutant of `audio-core` pays its renders; its cost is
//! recorded in `crates/xtask/README.md`.

#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    use audio_core::host::Raw;
    use audio_core::{Binary64, Detector, LimiterSettings, NodeId, RenderFormat};
    use audio_host::{Blocks, Engine, LimiterStage, Output};

    /// A sine of `rate × 50 / 1024` Hz on both channels at `rate`: 50 whole periods in each
    /// span of [`SPAN`] frames, its phase increment exactly 50/1024 in binary64 (the
    /// frequency and its quotient by the rate exact), so that its phase is exactly zero at the
    /// start of each span; full scale, above a ceiling of -20 dBTP at each period's peaks, so
    /// that the limiter limits; at most 18,750 Hz, at 384 kHz, within the oscillator's range.
    fn sine(rate: u32) -> String {
        let frequency = f64::from(rate) * 50.0_f64 / 1024.0_f64;
        format!(
            r#"{{"format":1,"nodes":[{{"id":1,"box":"osc~","params":{{"frequency":{frequency}}}}},
            {{"id":2,"box":"dac~"}}],"connections":[{{"from":[1,0],"to":[2,0]}},{{"from":[1,0],"to":[2,1]}}]}}"#
        )
    }

    /// The span between two frames where a command may be given: the largest engine block,
    /// so that each such frame starts a block at every engine block.
    const SPAN: usize = 1024;

    /// A live command of the output stage.
    #[derive(Debug, Clone, Copy)]
    enum Command {
        /// The limiter set to a ceiling, in dBTP, and a lookahead, in milliseconds; a release
        /// of 10 ms and an adaptivity of 0.5.
        Limiter(f64, f64),
        /// The stage switched to protected, or to raw.
        Protected(bool),
    }

    /// The commands, each with the span it is given before: the stage, built raw, switched
    /// to protected, so that its crossfade runs across the blocks; the limiter set as it
    /// limits, its ceiling taken at once, its shorter lookahead held pending; switched to raw
    /// and back while each crossfade runs; then its ceiling raised as the sine stops
    /// ([`SILENCE`]), after which it rests and takes the pending lookahead at a frame inside
    /// a block.
    const COMMANDS: [(usize, Command); 5] = [
        (1, Command::Protected(true)),
        (2, Command::Limiter(-14.0_f64, 1.0_f64)),
        (3, Command::Protected(false)),
        (4, Command::Protected(true)),
        (5, Command::Limiter(0.0_f64, 1.0_f64)),
    ];

    /// The span the last command is given before.
    const LAST: usize = 5;

    /// The frame the sine stops at: the start of the last command's span.
    const SILENCE: u64 = 5 * 1024;

    /// The frame the command setting the lookahead is given before.
    const SET: usize = 2 * SPAN;

    /// The frame by which the limiter, its ceiling raised a span earlier, is still short of
    /// the rest it takes at least 71 release time constants to certify: at least `71 /
    /// x` frames, `x = 1 / (10 ms × rate)` ([`frames`]), 5,680 at 8 kHz, the fewest, more
    /// than a span.
    const HELD: usize = (LAST + 1) * SPAN;

    /// The frames of the control's renders: through the span after the last command's.
    const CONTROL: usize = (LAST + 2) * SPAN;

    /// The lookahead the commands set, held pending from the span of the first that sets it
    /// until the limiter rests.
    const PENDING: f64 = 1.0_f64;

    /// The limiter's settings for `ceiling` and `lookahead`, a release of 10 ms and an
    /// adaptivity of 0.5.
    fn settings(ceiling: f64, lookahead: f64) -> LimiterSettings {
        LimiterSettings::new(
            Binary64::new(ceiling),
            Binary64::new(lookahead),
            Binary64::new(10.0_f64),
            Binary64::new(0.5_f64),
        )
        .expect("settings within their ranges")
    }

    /// The stage: switchable, built raw, with a maximum lookahead of 2 ms, the standard
    /// detector (the cheapest: the crossfade and the pending lookahead act on the reduction,
    /// whatever the detector), a ceiling of -20 dBTP and a lookahead of 1.5 ms.
    fn stage() -> Output {
        Output::Switchable(LimiterStage::new(
            Binary64::new(2.0_f64),
            Detector::Standard,
            settings(-20.0_f64, 1.5_f64),
        ))
    }

    /// The frames rendered at `rate`, in whole spans: the last command's span, then at least
    /// the frames the limiter takes to certify its rest after the ceiling is raised,
    /// computed apart from the engine, then a span more, for the lookahead taken and
    /// rendered after. The count is `round(71 / c) + 2`, `c = 1 - e^(-x)`, `x = 1 / (10 ms ×
    /// rate)` (as audio-host's
    /// `tells_a_lookahead_pending_while_it_limits_then_taken_at_the_rest_after` derives it),
    /// and `1 / c = 1 / x + 1/2 + x / 12 - …` (an alternating series past its first terms,
    /// `x ≤ 1/80`), so it is at most `71 × rate / 100 + 35.5 + 71 / 960 + 1/2 + 2`, below
    /// `⌈71 × rate / 100⌉ + 39`.
    fn frames(rate: u32) -> usize {
        let rest = usize::try_from(rate)
            .expect("a rate")
            .saturating_mul(71)
            .div_ceil(100)
            .saturating_add(39);
        (LAST + 2)
            .saturating_add(rest.div_ceil(SPAN))
            .saturating_mul(SPAN)
    }

    /// The bits of `blocks`, interleaved by channel, widened to 64 bits.
    fn interleaved<const N: usize>(blocks: &Blocks<'_, N>) -> Vec<u64> {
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

    /// A render and the lookahead pending after each of its blocks, with the frame that
    /// block ends at.
    struct Rendered {
        /// The samples, interleaved, widened to 64 bits.
        bits: Vec<u64>,
        /// The frame each block ends at, and the lookahead pending after it.
        pending: Vec<(usize, Option<Binary64>)>,
    }

    /// `total` frames of [`sine`] at `rate`, silent from [`SILENCE`] on, in `format`, in
    /// engine blocks of `N` frames, through [`stage`], given `commands` before the blocks of their spans.
    fn render<const N: usize>(
        format: RenderFormat,
        rate: u32,
        commands: &[(usize, Command)],
        total: usize,
    ) -> Rendered {
        let mut engine =
            Engine::<N>::new(sine(rate).as_bytes(), rate, format, stage()).expect("valid patch");
        // The sine stopped at the start of the last command's span, its phase exactly zero
        // there: silence from that frame on, so that the limiter rests.
        let frequency = engine
            .param(NodeId(1), "frequency")
            .expect("the sine's frequency");
        assert_eq!(
            engine.change(frequency, SILENCE, 0.0_f64, Some(0)),
            Ok(()),
            "the sine stopped"
        );
        let mut rendered = Rendered {
            bits: Vec::new(),
            pending: Vec::new(),
        };
        for block in 0..total.div_ceil(N) {
            let start = block.saturating_mul(N);
            for (span, command) in commands {
                if start == span.saturating_mul(SPAN) {
                    let applied = match *command {
                        Command::Limiter(ceiling, lookahead) => {
                            engine.set_limiter(settings(ceiling, lookahead))
                        }
                        Command::Protected(protected) => engine.set_protected(protected),
                    };
                    assert_eq!(applied, Ok(()), "{format}: {command:?} at {rate} Hz");
                }
            }
            rendered.bits.extend(interleaved(&engine.process()));
            rendered
                .pending
                .push((start.saturating_add(N), engine.pending_lookahead()));
        }
        rendered
    }

    /// The lookahead pending after each block of `rendered` is as the commands set it: none
    /// until the span of the one that sets it, then held while the limiter limits, through
    /// the last command's span and the next, then taken by the end.
    fn holds_the_pending_trace(rendered: &Rendered, label: &str) {
        let held = Some(Binary64::new(PENDING));
        for (end, pending) in &rendered.pending {
            if *end <= SET {
                assert_eq!(*pending, None, "{label}: none before it is set, at {end}");
            } else if *end <= HELD {
                assert_eq!(*pending, held, "{label}: pending while it limits, at {end}");
            }
        }
        assert_eq!(
            rendered.pending.last().map(|(_, pending)| *pending),
            Some(None),
            "{label}: taken at its rest"
        );
    }

    /// The frame the pending lookahead is taken at, from a render in blocks of 1 frame: the
    /// one frame of the first block after [`HELD`] that ends with none pending, the frame
    /// before that block's end.
    fn taken_at(rendered: &Rendered) -> usize {
        rendered
            .pending
            .iter()
            .find(|(end, pending)| *end > HELD && pending.is_none())
            .and_then(|(end, _)| end.checked_sub(1))
            .expect("taken by the end")
    }

    /// Every engine block a build offers, and blocks of 1 frame, render the commands as the
    /// largest does, and hold the pending trace; the lookahead is taken inside a block of the
    /// largest size, not at its start.
    fn alike_at_every_engine_block(format: RenderFormat, rate: u32) {
        assert_eq!(
            audio_core::ENGINE_BLOCKS,
            [16, 32, 64, 128, 256, 512, 1024],
            "every engine block a build offers, each rendered below"
        );
        let total = frames(rate);
        let largest = render::<1024>(format, rate, &COMMANDS, total);
        let label = format!("{format} at {rate} Hz");
        holds_the_pending_trace(&largest, &label);
        let single = render::<1>(format, rate, &COMMANDS, total);
        let taken = taken_at(&single);
        assert_ne!(
            taken % SPAN,
            0,
            "{label}: taken at frame {taken}, inside a block of {SPAN} frames"
        );
        let others = [
            (1_usize, single),
            (16_usize, render::<16>(format, rate, &COMMANDS, total)),
            (32_usize, render::<32>(format, rate, &COMMANDS, total)),
            (64_usize, render::<64>(format, rate, &COMMANDS, total)),
            (128_usize, render::<128>(format, rate, &COMMANDS, total)),
            (256_usize, render::<256>(format, rate, &COMMANDS, total)),
            (512_usize, render::<512>(format, rate, &COMMANDS, total)),
        ];
        for (size, rendered) in others {
            holds_the_pending_trace(&rendered, &format!("{label} in blocks of {size}"));
            assert!(
                rendered.bits == largest.bits,
                "{label}: blocks of {size} frames render the commands as blocks of 1024"
            );
        }
    }

    #[test]
    fn renders_live_commands_alike_at_every_engine_block_in_every_format_at_every_rate() {
        for format in RenderFormat::ALL {
            for rate in audio_testkit::matrix::sample_rates() {
                alike_at_every_engine_block(format, rate.hz());
            }
        }
    }

    #[test]
    fn each_command_changes_the_render_in_every_format_at_every_rate() {
        // The control: a command the engine ignored would leave the law above true. Each one
        // left out changes the bits, in every format at every rate, in blocks of 1024
        // frames, within the span after the last command: none needs the limiter's rest to
        // show.
        for (format, rate) in RenderFormat::ALL.into_iter().flat_map(|format| {
            audio_testkit::matrix::sample_rates()
                .into_iter()
                .map(move |rate| (format, rate))
        }) {
            let all = render::<1024>(format, rate.hz(), &COMMANDS, CONTROL);
            for (index, (span, command)) in COMMANDS.iter().enumerate() {
                let fewer: Vec<(usize, Command)> = COMMANDS
                    .iter()
                    .enumerate()
                    .filter(|(other, _)| *other != index)
                    .map(|(_, given)| *given)
                    .collect();
                let without = render::<1024>(format, rate.hz(), &fewer, CONTROL);
                assert!(
                    without.bits != all.bits,
                    "{format}: {command:?} at span {span}, {} Hz: changes the render",
                    rate.hz()
                );
            }
        }
    }
}
