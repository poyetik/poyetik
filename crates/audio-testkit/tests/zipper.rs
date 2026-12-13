//! Decision 5's zipper-noise measurement (`spec/measurements.md`, "Zipper noise"): the spur
//! level of a parameter's residual during a ramp, the frames the engine gives less the exact
//! ramp, against the threshold the per-frame bounds of "Ramps" imply; and the spur levels of
//! the wrong designs it names (a block staircase, a one-pole smoother, a ramp one frame late).
//!
//! A probe box outputs its driven value, so that the plan's output is the parameter itself;
//! it lives in this test target only, in no shipped graph.

#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::borrow::Cow;
    use alloc::collections::BTreeMap;
    use std::sync::LazyLock;

    use audio_core::host::Raw;
    use audio_core::{
        AlgorithmVersion, BLOCK_SIZE, Binary32, Binary64, Block, Capability, Change, Connection,
        Create, Driven, Driving, Node, NodeId, Object, ObjectSpec, ParamKind, ParamSpec, Patch,
        Plan, PortSpec, Sample, SampleRate, Spec, Values,
    };
    use audio_testkit::exact::{DoubleDouble, RAMP_REFERENCE_ERROR, exp, ln};
    use audio_testkit::matrix::sample_rates;
    use audio_testkit::measure::spectrum;

    /// The probe's port.
    const PORT: PortSpec = PortSpec {
        name: Cow::Borrowed("x"),
        description: Cow::Borrowed("test port"),
        kind: audio_core::PortKind::Signal,
    };

    /// The ramp every change of the test asks for, in microseconds: 20 ms, the built-in
    /// boxes' convention.
    const RAMP: u64 = 20_000;

    /// The ramp each continuous probe declares as its own, in microseconds: another than
    /// [`RAMP`], so that a plan ramping a change over its parameter's own ramp rather than
    /// the one the change asks for fails.
    const DECLARED: u64 = 5_000;

    /// The frame the change to the target acts at in the wrong designs' test.
    const CHANGE: u64 = 100;

    /// The frames the change to the target acts at, besides one that lands the ramp's last
    /// frame on a block's first ([`aligned`]): within a block (100), on a block's first frame
    /// (128) and on its last (191), the engine's blocks being [`BLOCK_SIZE`] frames.
    const CHANGES: [u64; 3] = [100, 128, 191];

    /// Outputs its parameter's value at every frame, as the plan drives it.
    #[derive(Debug)]
    struct Probe(f64);
    impl<S: Sample, const N: usize> Object<S, N> for Probe {
        fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
            for output in outputs {
                output.fill(S::from_binary64(Binary64::from_raw(self.0)));
            }
        }
    }
    impl<S: Sample, const N: usize> Driven<S, N, 1> for Probe {
        fn set(&mut self, values: Values<1>) {
            let [value] = values.get();
            self.0 = value.raw();
        }

        fn process_driven(
            &mut self,
            _inputs: &[Block<S, N>],
            outputs: &mut [Block<S, N>],
            driving: Driving<'_, N, 1>,
        ) {
            let [values] = driving.blocks();
            for output in outputs {
                for (sample, &value) in output.iter_mut().zip(values) {
                    *sample = S::from_binary64(value);
                }
            }
        }
    }

    /// The probes, one per kind of parameter: their names, the kind and range of their one
    /// parameter, and the ends of the ramp the test drives.
    macro_rules! probe {
        ($name:ident, $kind:expr, $default:expr, $minimum:expr, $maximum:expr) => {
            #[derive(Debug)]
            struct $name(Probe);
            impl<S: Sample, const N: usize> Object<S, N> for $name {
                fn process(&mut self, inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
                    Object::<S, N>::process(&mut self.0, inputs, outputs);
                }
            }
            impl<S: Sample, const N: usize> Driven<S, N, 1> for $name {
                fn set(&mut self, values: Values<1>) {
                    Driven::<S, N, 1>::set(&mut self.0, values);
                }

                fn process_driven(
                    &mut self,
                    inputs: &[Block<S, N>],
                    outputs: &mut [Block<S, N>],
                    driving: Driving<'_, N, 1>,
                ) {
                    Driven::<S, N, 1>::process_driven(&mut self.0, inputs, outputs, driving);
                }
            }
            impl Create<1> for $name {
                const BOX_MODE: audio_core::BoxMode = audio_core::BoxMode::LiveCapable;
                const PARAMS: &'static [ParamSpec; 1] = &[audio_core::param!(
                    "value", "value", $default, $minimum, $maximum, $kind
                )];

                fn create<S: Sample, const N: usize>(
                    _rate: SampleRate,
                    values: Values<1>,
                ) -> impl Driven<S, N, 1> + 'static {
                    let [value] = values.get();
                    Self(Probe(value.raw()))
                }
            }
        };
    }
    // Each default differs from the start of every ramp the test drives, so that a plan
    // dropping the start's change at frame 0 fails.
    probe!(Linear, ParamKind::linear(DECLARED), 0.0, -1.0, 1.0);
    probe!(
        Glide,
        ParamKind::exponential(DECLARED, None),
        1_000.0,
        20.0,
        20_000.0
    );
    probe!(
        Floor,
        ParamKind::exponential(DECLARED, Some(1.0e-4_f64)),
        0.25,
        0.0,
        1.0
    );
    probe!(Step, ParamKind::Stepped, 0.0, -1.0, 1.0);
    probe!(Trigger, ParamKind::Trigger, 0.0, -1.0, 1.0);

    /// Sends its two inlets to the engine output.
    #[derive(Debug)]
    struct Out;
    impl<S: Sample, const N: usize> Object<S, N> for Out {
        fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
    }
    impl Create<0> for Out {
        const BOX_MODE: audio_core::BoxMode = audio_core::BoxMode::LiveCapable;
        const PARAMS: &'static [ParamSpec; 0] = &[];

        fn create<S: Sample, const N: usize>(
            _rate: SampleRate,
            _: Values<0>,
        ) -> impl Driven<S, N, 0> + 'static {
            Self
        }
    }

    /// The probes and the output.
    static REGISTRY: LazyLock<Vec<Spec>> = LazyLock::new(|| {
        Vec::from([
            Spec::new(ObjectSpec::new::<Linear, 1>(
                "linear~",
                "probe",
                &[],
                &[PORT],
                &[],
                AlgorithmVersion::FIRST,
            )),
            Spec::new(ObjectSpec::new::<Glide, 1>(
                "glide~",
                "probe",
                &[],
                &[PORT],
                &[],
                AlgorithmVersion::FIRST,
            )),
            Spec::new(ObjectSpec::new::<Floor, 1>(
                "floor~",
                "probe",
                &[],
                &[PORT],
                &[],
                AlgorithmVersion::FIRST,
            )),
            Spec::new(ObjectSpec::new::<Step, 1>(
                "step~",
                "probe",
                &[],
                &[PORT],
                &[],
                AlgorithmVersion::FIRST,
            )),
            Spec::new(ObjectSpec::new::<Trigger, 1>(
                "trigger~",
                "probe",
                &[],
                &[PORT],
                &[],
                AlgorithmVersion::FIRST,
            )),
            Spec::new(ObjectSpec::new::<Out, 0>(
                "out~",
                "output",
                &[PORT, PORT],
                &[],
                &[Capability::AudioOutput],
                AlgorithmVersion::FIRST,
            )),
        ])
    });

    /// The frames of a ramp of [`RAMP`] at `hz`: `round(µs · hz / 10^6)`, a tie away from
    /// zero, counted here apart from the engine.
    fn ramp_frames(hz: u32) -> u64 {
        RAMP.checked_mul(u64::from(hz))
            .and_then(|product| product.checked_add(500_000))
            .expect("a product below 2^64")
            / 1_000_000
    }

    /// The frame a change acts at for its ramp of `length` frames to end on a block's first
    /// frame, the first such frame from 100 on: its last frame, `change + length − 1`, a
    /// multiple of [`BLOCK_SIZE`].
    fn aligned(length: u64) -> u64 {
        let block = u64::try_from(BLOCK_SIZE).expect("an engine block");
        let last = length
            .checked_add(99)
            .map(|last| last.div_ceil(block))
            .and_then(|blocks| blocks.checked_mul(block))
            .expect("a frame below 2^64");
        last.checked_add(1)
            .and_then(|end| end.checked_sub(length))
            .expect("a change at frame 100 or later")
    }

    /// The frames the plan of the probe `kind` gives, as binary64, from frame 0 to `frames`:
    /// the start set at frame 0 without a ramp, the target at `change` over [`RAMP`].
    fn render<S: Sample>(
        kind: &str,
        (start, target): (f64, f64),
        change: u64,
        rate: SampleRate,
        frames: u64,
    ) -> Vec<f64> {
        let nodes = vec![
            Node {
                id: NodeId(1),
                kind: String::from(kind),
                params: BTreeMap::new(),
            },
            Node {
                id: NodeId(2),
                kind: String::from("out~"),
                params: BTreeMap::new(),
            },
        ];
        let cable = Connection {
            from: NodeId(1),
            outlet: 0,
            to: NodeId(2),
            inlet: audio_core::Inlet::Port(0),
        };
        let patch = Patch::new(nodes, vec![cable]).expect("a patch");
        let mut plan = Plan::<S, Box<dyn audio_core::BoxInstance<S>>>::build(
            &patch,
            &REGISTRY,
            rate,
            audio_core::ExecutionMode::Offline,
        )
        .expect("a plan");
        let param = plan
            .param(NodeId(1), "value")
            .expect("the probe's parameter");
        let changes = [
            Change::at(0, param, start, Some(0)),
            Change::at(change, param, target, Some(RAMP)),
        ];
        let mut pending: &[Change] = &changes;
        let mut out = vec![[S::ZERO; BLOCK_SIZE]; plan.channels()];
        let mut samples = Vec::new();
        while u64::try_from(samples.len()).expect("a count") < frames {
            let taken = plan.process_changes(&mut out, pending);
            pending = pending.get(taken..).expect("taken");
            let [first, ..] = out.as_slice() else {
                panic!("an output channel");
            };
            samples.extend(first.iter().map(|&sample| sample.to_binary64().raw()));
        }
        samples.truncate(usize::try_from(frames).expect("frames"));
        samples
    }

    /// `u`, the unit roundoff of binary64: `2^-53`.
    const UNIT: f64 = f64::from_bits(0x3ca0_0000_0000_0000);

    /// The unit roundoff of binary32, `2^-24`: the rounding of a frame delivered in it.
    const UNIT_32: f64 = f64::from_bits(0x3e70_0000_0000_0000);

    /// The smallest normal binary32, `2^-126`: a parameter's value below it is a zero
    /// (decision 5, "Input domain"), so a frame there is off by at most that much.
    const FLUSH: f64 = f64::from_bits(0x3810_0000_0000_0000);

    /// The transform's own error on a point of the spectrum, relative to twice the
    /// residual's largest frame, the threshold's unit: at most `log2 M · 5 · 2^-53` of the
    /// norm of its input times `2√8 / 0.358` on a point relative to the root mean square
    /// (`spec/measurements.md`, "Error of the measurements", item 4), the root mean square at
    /// most the largest frame, with `log2 M ≤ 30` for every length the test measures.
    fn transform_error() -> f64 {
        30.0_f64 * 5.0_f64 * UNIT * 2.0_f64 * libm::sqrt(8.0_f64) / 0.358_f64
    }

    /// The floor of the `floor~` probe's curve.
    const FLOOR: f64 = 1.0e-4_f64;

    /// The ramps measured: the probe, its start and its target.
    const RAMPS: [(&str, f64, f64); 8] = [
        ("linear~", -0.5_f64, 0.5_f64),
        ("linear~", 0.25_f64, -1.0_f64),
        ("glide~", 440.0_f64, 20_000.0_f64),
        ("glide~", 20_000.0_f64, 20.0_f64),
        ("floor~", 0.5_f64, 0.0_f64),
        ("floor~", 0.0_f64, 0.5_f64),
        ("step~", -0.5_f64, 0.75_f64),
        ("trigger~", 0.75_f64, -0.5_f64),
    ];

    /// The frames after the ramp the measurement also reads, where the value holds.
    const AFTER: u64 = 100;

    /// The larger of two magnitudes, neither a zero of the other sign nor not a number.
    fn larger(first: f64, second: f64) -> f64 {
        if first < second { second } else { first }
    }

    /// `count`, below 2^53, as a binary64, exactly.
    fn binary64(count: u64) -> f64 {
        let high = u32::try_from(count >> 32_u32).expect("below 2^53");
        let low = u32::try_from(count & 0xffff_ffff).expect("32 bits");
        f64::from(high) * 4_294_967_296.0_f64 + f64::from(low)
    }

    /// `index / length` as a double-double, both below 2^53.
    fn fraction(index: u64, length: u64) -> DoubleDouble {
        DoubleDouble::from_f64(binary64(index)).over(DoubleDouble::from_f64(binary64(length)))
    }

    /// `base · exp(ln(end / base) · index / length)`, within `RAMP_REFERENCE_ERROR` of it, and the frame's
    /// bound (`spec/measurements.md`, "Ramps", exponential) relative to it.
    fn exponential(base: f64, end: f64, index: u64, length: u64) -> (DoubleDouble, f64) {
        let log_ratio = ln(end.abs())
            .expect("a positive end")
            .minus(ln(base.abs()).expect("a positive base"));
        let (value, scale) =
            exp(log_ratio.times(fraction(index, length))).expect("an argument within reach");
        let exact = value.times(DoubleDouble::from_f64(base)).scaled(scale);
        let share = binary64(index) / binary64(length);
        let bound = UNIT
            * (3.0_f64 + share * (1.0_f64 + 4.0_f64 * log_ratio.hi().abs()))
            * (1.0_f64 + f64::from_bits(0x3d70_0000_0000_0000));
        (exact, bound)
    }

    /// The exact value of ramp frame `k` (0 its start, `n` its target) of the probe `kind`
    /// from `start` to `target`, and the bound of the engine's frame there in binary64,
    /// absolute (the per-frame bounds of "Ramps", the flush, the reference's error), each
    /// computed from the exact value, never from the frame it bounds.
    fn exact_frame(kind: &str, start: f64, target: f64, length: u64, index: u64) -> (f64, f64) {
        let (exact, relative) = if index == 0 {
            (DoubleDouble::from_f64(start), 0.0_f64)
        } else if index >= length {
            (DoubleDouble::from_f64(target), 0.0_f64)
        } else {
            match (
                kind,
                start.to_bits() << 1_u32 == 0,
                target.to_bits() << 1_u32 == 0,
            ) {
                // No ramp: the target from the change's frame on, exactly.
                ("step~" | "trigger~", _, _) => (DoubleDouble::from_f64(target), 0.0_f64),
                ("linear~", _, _) => {
                    let width = DoubleDouble::from_f64(target).minus(DoubleDouble::from_f64(start));
                    let exact =
                        DoubleDouble::from_f64(start).plus(width.times(fraction(index, length)));
                    let share = binary64(index) / binary64(length);
                    let spread = (target - start).abs() * share;
                    // Absolute, as "Ramps" (linear, step 3) states it: u(|v̂| + 3(1 + u)|t − s|p),
                    // the frame's |v̂| at most (1 + 2u) times |v| and that much of the rest;
                    // the reference within 2^-96 of |s| + |t − s|p (`ramp_bound.rs`).
                    let bound = UNIT
                        * (1.0_f64 + 2.0_f64 * UNIT)
                        * (exact.hi().abs() + 3.0_f64 * (1.0_f64 + UNIT) * spread)
                        + f64::from_bits(0x39f0_0000_0000_0000) * (start.abs() + spread);
                    return (exact.hi(), bound + flush_of(exact.hi().abs()));
                }
                // To zero: from the start to the floor over frames 0 … n − 1, zero at n.
                (_, false, true) if index == length.saturating_sub(1) => {
                    (DoubleDouble::from_f64(FLOOR), 0.0_f64)
                }
                (_, false, true) => exponential(start, FLOOR, index, length.saturating_sub(1)),
                // From zero: the floor at frame 1, the target at frame n.
                (_, true, false) if index == 1 => (DoubleDouble::from_f64(FLOOR), 0.0_f64),
                (_, true, false) => exponential(
                    FLOOR,
                    target,
                    index.saturating_sub(1),
                    length.saturating_sub(1),
                ),
                _ => exponential(start, target, index, length),
            }
        };
        let magnitude = exact.hi().abs();
        (
            exact.hi(),
            magnitude * (relative + RAMP_REFERENCE_ERROR) + flush_of(magnitude),
        )
    }

    /// The flush a frame of magnitude `magnitude` may take: `2^-126` where the value lies
    /// within twice that of zero (decision 5, "Input domain"), none elsewhere.
    fn flush_of(magnitude: f64) -> f64 {
        if magnitude < FLUSH + FLUSH {
            FLUSH
        } else {
            0.0_f64
        }
    }

    /// The exact frames of a render of `frames` frames, its change at `change`, and their
    /// bounds in binary64.
    fn reference(
        kind: &str,
        (start, target): (f64, f64),
        change: u64,
        length: u64,
        frames: u64,
    ) -> Vec<(f64, f64)> {
        (0..frames)
            .map(|frame| {
                // The frame at change + j is ramp frame j + 1 (the frame before it, its 0).
                let index = if frame < change {
                    0
                } else {
                    frame.saturating_sub(change).saturating_add(1)
                };
                exact_frame(kind, start, target, length, index)
            })
            .collect()
    }

    /// The spur level of `frames` against `exact`: the peak of the residual's spectrum,
    /// relative to `scale`, in dB (minus infinity for a residual of zeros).
    fn spur_level(frames: &[f64], exact: &[(f64, f64)], rate: SampleRate, scale: f64) -> f64 {
        let residual: Vec<f64> = frames
            .iter()
            .zip(exact)
            .map(|(&frame, &(value, _))| {
                DoubleDouble::from_f64(frame)
                    .minus(DoubleDouble::from_f64(value))
                    .hi()
            })
            .collect();
        let peak = spectrum(&residual, rate).expect("a spectrum").peak();
        20.0_f64 * libm::log10(peak / scale)
    }

    /// The threshold the per-frame bounds imply, in dB relative to `scale`: a point of the
    /// spectrum is at most twice the residual's largest frame (a sine of amplitude `a`
    /// measures `a`, so a point is `2|Σ w r e| / Σ w`), the transform's own error
    /// ([`transform_error`]) on top.
    fn threshold(bounds: &[f64], scale: f64) -> f64 {
        let largest = bounds.iter().copied().fold(0.0_f64, larger);
        20.0_f64 * libm::log10(2.0_f64 * largest * (1.0_f64 + transform_error()) / scale)
    }

    /// The bounds of a binary32 render's frames, from those of binary64: the delivery
    /// rounds the binary64 frame, within `2^-24` of it, which lies within `bound` of the
    /// exact `value`, and a parameter's flush, `2^-126`.
    fn binary32_bounds(exact: &[(f64, f64)]) -> Vec<f64> {
        exact
            .iter()
            .map(|&(value, bound)| UNIT_32 * (value.abs() + bound) + bound + FLUSH)
            .collect()
    }

    /// Every ramp of [`RAMPS`] at every rate of the matrix, in both precisions, its change
    /// acting within a block, on a block's first and last frames and so that its last frame
    /// is a block's first: every frame within its bound, and the spur level of its residual
    /// within the threshold the bounds imply (`spec/measurements.md`, "Zipper noise").
    #[test]
    fn holds_every_ramp_below_its_spur_threshold() {
        for rate in sample_rates() {
            let length = ramp_frames(rate.hz());
            for change in CHANGES.into_iter().chain([aligned(length)]) {
                let frames = change + length + AFTER;
                for (kind, start, target) in RAMPS {
                    holds_below_its_threshold(kind, (start, target), change, rate, frames);
                }
            }
        }
    }

    /// The ramp of the probe `kind` between `ends`, its change at `change`, rendered over
    /// `frames` frames at `rate` in both precisions: every frame within its bound, the spur
    /// level within the threshold.
    fn holds_below_its_threshold(
        kind: &str,
        (start, target): (f64, f64),
        change: u64,
        rate: SampleRate,
        frames: u64,
    ) {
        let length = ramp_frames(rate.hz());
        let exact = reference(kind, (start, target), change, length, frames);
        let scale = larger(start.abs(), target.abs());
        for precision in [64_u32, 32_u32] {
            let rendered = if precision == 64 {
                render::<Binary64>(kind, (start, target), change, rate, frames)
            } else {
                render::<Binary32>(kind, (start, target), change, rate, frames)
            };
            let bounds: Vec<f64> = if precision == 64 {
                exact.iter().map(|&(_, bound)| bound).collect()
            } else {
                binary32_bounds(&exact)
            };
            for (index, ((&frame, &(value, _)), &bound)) in
                rendered.iter().zip(&exact).zip(&bounds).enumerate()
            {
                let error = DoubleDouble::from_f64(frame)
                    .minus(DoubleDouble::from_f64(value))
                    .hi()
                    .abs();
                assert!(
                    error <= bound,
                    "{kind} {start} → {target} at {} Hz from {change}, binary{precision}, \
                             frame {index}: {error:e} > {bound:e}",
                    rate.hz()
                );
            }
            let level = spur_level(&rendered, &exact, rate, scale);
            let allowed = threshold(&bounds, scale);
            assert!(
                level <= allowed,
                "{kind} {start} → {target} at {} Hz, binary{precision}: {level} dB > {allowed} dB",
                rate.hz()
            );
            // A stepped or trigger parameter has no ramp: every frame exact.
            if matches!(kind, "step~" | "trigger~") {
                assert_eq!(
                    level,
                    f64::NEG_INFINITY,
                    "{kind} at {} Hz, binary{precision}: a residual of zeros",
                    rate.hz()
                );
            }
        }
    }

    /// The wrong designs the measurement names, each from the exact ramp at 48 kHz in
    /// binary64: a ramp updated once per engine block (each block holding the exact value
    /// of its first frame, from the change's frame on), a one-pole smoother (decision 5,
    /// "Rejected"), and the exact ramp one frame late; a ramp's above the binary32 threshold
    /// too.
    #[test]
    fn names_the_spur_level_of_each_wrong_design() {
        let rate = SampleRate::new(48_000).expect("a rate");
        let length = ramp_frames(48_000);
        let frames = CHANGE + length + AFTER;
        let block = u64::try_from(BLOCK_SIZE).expect("an engine block");
        for (kind, start, target) in RAMPS {
            let exact = reference(kind, (start, target), CHANGE, length, frames);
            let scale = larger(start.abs(), target.abs());
            let bounds: Vec<f64> = exact.iter().map(|&(_, bound)| bound).collect();
            let allowed = threshold(&bounds, scale);
            let allowed_32 = threshold(&binary32_bounds(&exact), scale);
            let values: Vec<f64> = exact.iter().map(|&(value, _)| value).collect();
            let staircase: Vec<f64> = (0..frames)
                .map(|frame| {
                    let first = frame / block * block;
                    let held = if frame < CHANGE {
                        frame
                    } else if first < CHANGE {
                        CHANGE
                    } else {
                        first
                    };
                    values[usize::try_from(held).expect("a frame")]
                })
                .collect();
            let coefficient = 1.0_f64 - libm::exp(-5.0_f64 / binary64(length));
            let mut smoothed = start;
            let one_pole: Vec<f64> = (0..frames)
                .map(|frame| {
                    if frame >= CHANGE {
                        smoothed += (target - smoothed) * coefficient;
                    }
                    smoothed
                })
                .collect();
            let late: Vec<f64> = (0..frames)
                .map(|frame| values[usize::try_from(frame.saturating_sub(1)).expect("a frame")])
                .collect();
            // The least margin over the threshold each design takes, in dB, measured on
            // 2026-12-08 and rounded down to 10 dB: a ramp's (staircase 246.3, one-pole
            // 284.1, late 217.8) and a step's (one-pole 515.3, late 438.9), whose staircase is
            // the step itself.
            let stepped = matches!(kind, "step~" | "trigger~");
            let designs: [(&str, &[f64], f64); 3] = if stepped {
                [
                    ("one-pole", &one_pole, 510.0_f64),
                    ("late", &late, 430.0_f64),
                    ("staircase", &staircase, f64::NEG_INFINITY),
                ]
            } else {
                [
                    ("staircase", &staircase, 240.0_f64),
                    ("one-pole", &one_pole, 280.0_f64),
                    ("late", &late, 210.0_f64),
                ]
            };
            for (name, design, margin) in designs {
                let level = spur_level(design, &exact, rate, scale);
                if stepped && name == "staircase" {
                    assert_eq!(
                        level,
                        f64::NEG_INFINITY,
                        "{kind}: the staircase is the step"
                    );
                } else {
                    assert!(
                        level - allowed >= margin,
                        "{kind} {start} → {target}, {name}: {level} dB, {} dB over {allowed} dB",
                        level - allowed
                    );
                    assert!(
                        level > allowed_32,
                        "{kind} {start} → {target}, {name}: {level} dB, binary32's {allowed_32} dB"
                    );
                }
            }
        }
    }
}
