//! The oracle's plans of limited sines held to the real limiter: for every vector of
//! `spec/limited-settling-vectors.json`, the sine it describes is limited by
//! `audio_core`'s true-peak limiter in each render format, and every sample from the plan's
//! start on must lie within the plan's range and allowance of the limited sine
//! (`tooling/oracle/src/limited.ts`, `limitedPlan`; `spec/measurements.md`, "The true-peak
//! limiter", and "Limited-settling vectors" for the file's layout).
//!
//! The class it catches is a start derived too early for the real limiter, as the start
//! derived from the wrong error of the need was (finding B16-5 of the fourth deep review of
//! block 2): the oracle's own tests judge its plans against its model of the limiter
//! only, and the conformance corpus renders a handful of sines through the engine, none from
//! its peak, which `osc~` cannot start at. Here the sine is fed to the limiter directly, at
//! any phase.
//!
//! # The check, per sample
//!
//! A plan states that from its start on the limiter's gain `g` keeps the limited sine's
//! amplitude `g·|A|` between `lowest` and `highest`, and that each sample lies off the exact
//! limited sine `g·x[n - latency]` by at most `below` toward a lower amplitude and `above`
//! toward a higher one, `x` the ideal sine (the oracle's `allowance`, which counts the input
//! sine's own error, the need's, the ceiling's and each rounding of the gain and its
//! delivery). So each sample `y[n]`, its sign taken as that of `v = x[n - latency]`
//! (`w = y·sign v`), lies in `[lowest·|v|/|A| - below, highest·|v|/|A| + above]`. The
//! test's own arithmetic (the ideal sine, `libm::sin` within an ulp, its products and
//! quotient) errs by a few units of `2^-53·|A|`, which the allowance's input term, at least
//! `|A|·2^-48` in every format (`sineErrorBound`, which counts the oracle's own reference
//! computed the same way), holds.
//!
//! A vector of a sine summed from `cables` (its `amplitude` their count) is fed as one sine
//! of that amplitude: its error is within one sine's bound, at most the sum's in every format
//! for every count (but two cables in binary32, where one sine of amplitude 2 errs by twice a
//! cable, its product exact, which is the sum's bound; the oracle's `signal.test.ts` holds
//! both), which its plan's allowances count, so the check stays sound, if looser than for a
//! real sum; the engine's sum itself is held by the conformance corpus, whose case it plans.
//!
//! # Its law and its control
//!
//! For each vector and format, the frame from which every sample holds (`settled`: the frame
//! after the last that does not, the latency when none fails) is at most the plan's start;
//! the latency is the stage's own, and every sample before it is silence, `+0`. A start too
//! early fails the law. The control: for every detector, some vector's render settles after
//! its latency, so that a start at the latency, the earliest any plan could give, is refused
//! by this same check.

#![forbid(unsafe_code)]

#[cfg(test)]
/// The sweep, in a test module, where tests may `expect`.
mod tests {
    extern crate alloc;

    use alloc::collections::BTreeSet;
    use core::f64::consts::TAU;

    use audio_core::host::Raw;
    use audio_core::{
        Binary32, Binary64, Block, Detector, LimiterMode, LimiterSettings, OutputStage, Sample,
        SampleRate, TruePeakLimiter,
    };
    use audio_testkit::matrix;
    use serde_json::Value;

    /// The shared vectors: the oracle's plans of sines through the limiter.
    const VECTORS: &str = include_str!("../../../spec/limited-settling-vectors.json");

    /// A render format: the engine's precision and the output's.
    #[derive(Clone, Copy)]
    enum Format {
        /// Binary64 out as binary64.
        Binary64,
        /// Binary64 narrowed to binary32 at the output.
        Binary64AsBinary32,
        /// Binary32 out as binary32.
        Binary32,
    }

    impl Format {
        /// Every format, each rendered for every vector.
        const ALL: [Self; 3] = [Self::Binary64, Self::Binary64AsBinary32, Self::Binary32];

        /// The key the vectors give this format's allowances under.
        const fn key(self) -> &'static str {
            match self {
                Self::Binary64 => "binary64",
                Self::Binary64AsBinary32 => "binary64-as-binary32",
                Self::Binary32 => "binary32",
            }
        }
    }

    /// A vector's sine and output stage.
    struct Case {
        /// Its name.
        name: String,
        /// Its rate.
        rate: SampleRate,
        /// Its frames.
        frames: usize,
        /// Its detector.
        detector: Detector,
        /// Its lookahead and maximum lookahead, in milliseconds.
        lookahead: f64,
        /// In hertz.
        frequency: f64,
        /// Peak value.
        amplitude: f64,
        /// In radians, at frame 0.
        phase: f64,
    }

    impl Case {
        /// The ideal sine at `frame`, as the oracle computes it (`ideal` in
        /// `tooling/oracle/src/signal.ts`): the phase reduced exactly first,
        /// `(frequency·frame) mod rate`.
        fn ideal(&self, frame: usize) -> f64 {
            let index = f64::from(u32::try_from(frame).expect("a frame below 2^32"));
            let hz = f64::from(self.rate.hz());
            self.amplitude * libm::sin(TAU * ((self.frequency * index) % hz) / hz + self.phase)
        }
    }

    /// A field of `value` that must be a number.
    fn number(value: &Value, key: &str) -> f64 {
        value[key]
            .as_f64()
            .unwrap_or_else(|| panic!("{key}: not a number in {value}"))
    }

    /// A field of `value` that must be a whole count.
    fn count(value: &Value, key: &str) -> usize {
        let whole = value[key]
            .as_u64()
            .unwrap_or_else(|| panic!("{key}: not a count in {value}"));
        usize::try_from(whole).expect("a count")
    }

    /// The detector named `name`.
    fn detector(name: &str) -> Detector {
        Detector::ALL
            .into_iter()
            .find(|detector| detector.name() == name)
            .unwrap_or_else(|| panic!("no detector {name}"))
    }

    /// The most cables a summed sine is summed from, as the vectors' file holds it: the
    /// oracle's `MAX_CABLES`, written there by its generator, whose reader holds the file to it,
    /// so that every reader of the vectors reads one source.
    fn most_cables() -> f64 {
        let root: Value = serde_json::from_str(VECTORS).expect("the vectors read");
        number(&root, "max_cables")
    }

    /// The count of cables of a vector's `input`, absent for one sine: read as the oracle's
    /// reader of the vectors reads it (`settling-vectors.test.ts`, `inputOf`), whole, from 2 to
    /// `most` (the file's, [`most_cables`]), its amplitude that count; the same two refusals, in
    /// the same words.
    ///
    /// # Errors
    ///
    /// When the cables are not a whole number from 2 to `most`, or the amplitude is not their
    /// count.
    fn cables_of(input: &Value, most: f64) -> Result<Option<f64>, String> {
        let Some(cables) = input.get("cables") else {
            return Ok(None);
        };
        let count = cables
            .as_f64()
            .filter(|&count| {
                (2.0_f64..=most).contains(&count) && libm::trunc(count).to_bits() == count.to_bits()
            })
            .ok_or_else(|| "a count of cables out of the parser's range".to_owned())?;
        let amplitude = number(input, "amplitude");
        if amplitude.to_bits() != count.to_bits() {
            return Err(format!(
                "a summed sine's amplitude, {amplitude}, is not its count of cables, {count}"
            ));
        }
        Ok(Some(count))
    }

    #[test]
    fn reads_a_summed_sines_cables_only_from_2_to_the_files_most_whole_its_amplitude_their_count() {
        let input = |amplitude: f64, cables: Value| serde_json::json!({ "amplitude": amplitude, "cables": cables });
        let most = most_cables();
        // The oracle's bound, which its own tests pin, read from the file; above the fixtures'.
        assert!(most >= 4.0_f64, "the file's most cables, {most}");
        assert_eq!(
            cables_of(&serde_json::json!({ "amplitude": 0.5_f64 }), most),
            Ok(None)
        );
        for whole in [2.0_f64, 4.0_f64, most] {
            assert_eq!(
                cables_of(&input(whole, whole.into()), most),
                Ok(Some(whole))
            );
        }
        for cables in [
            Value::from(1.0_f64),
            Value::from(most + 1.0_f64),
            Value::from(2.5_f64),
            Value::from("4"),
        ] {
            let amplitude = cables.as_f64().unwrap_or(4.0_f64);
            assert_eq!(
                cables_of(&input(amplitude, cables), most),
                Err("a count of cables out of the parser's range".to_owned())
            );
        }
        // The bound is the one given: one more, and one past the file's count reads.
        assert_eq!(
            cables_of(
                &input(most + 1.0_f64, (most + 1.0_f64).into()),
                most + 1.0_f64
            ),
            Ok(Some(most + 1.0_f64))
        );
        assert_eq!(
            cables_of(&input(3.0_f64, 4.0_f64.into()), most),
            Err("a summed sine's amplitude, 3, is not its count of cables, 4".to_owned())
        );
    }

    /// Every vector, its case and its plan, or its refusal.
    fn vectors() -> Vec<(Case, Value)> {
        let root: Value = serde_json::from_str(VECTORS).expect("the vectors read");
        assert_eq!(root["scheme"], "limited-settling/2", "the vectors' scheme");
        let most = most_cables();
        root["vectors"]
            .as_array()
            .expect("a list of vectors")
            .iter()
            .map(|vector| {
                let input = &vector["input"];
                let hz = u32::try_from(count(input, "rate")).expect("a rate");
                let case = Case {
                    name: vector["name"].as_str().expect("a name").to_owned(),
                    rate: SampleRate::new(hz).expect("a supported rate"),
                    frames: count(input, "frames"),
                    detector: detector(input["detector"].as_str().expect("a detector")),
                    lookahead: number(input, "lookahead_ms"),
                    frequency: number(input, "frequency"),
                    amplitude: number(input, "amplitude"),
                    phase: number(input, "phase"),
                };
                if let Err(error) = cables_of(input, most) {
                    panic!("{}: {error}", case.name);
                }
                (case, vector["plan"].clone())
            })
            .collect()
    }

    /// The protected limiter of `case`, computing in `S`: its lookahead its maximum too, the
    /// other settings the defaults, as the oracle's plans take them.
    fn limiter<S: Sample>(case: &Case) -> TruePeakLimiter<S> {
        let lookahead = Binary64::new(case.lookahead);
        let settings = LimiterSettings::DEFAULT
            .with_lookahead(lookahead)
            .expect("a lookahead in range");
        TruePeakLimiter::new(
            case.rate,
            1,
            lookahead,
            case.detector,
            settings,
            LimiterMode::Protected,
        )
        .expect("a limiter")
    }

    /// The block of `case`'s ideal sine from `frame` on, in `S`.
    fn block<S: Sample>(case: &Case, frame: usize) -> Block<S> {
        core::array::from_fn(|offset| {
            S::from_binary64(Binary64::new(case.ideal(frame.saturating_add(offset))))
        })
    }

    /// The limited render of `case` in `format`, every sample given widened to binary64, and
    /// the stage's latency.
    fn render(case: &Case, format: Format) -> (Vec<f64>, usize) {
        let mut out = Vec::with_capacity(case.frames);
        let mut frame = 0_usize;
        let latency;
        match format {
            Format::Binary64 => {
                let mut stage = OutputStage::<Binary64, f64>::limited(limiter(case));
                latency = stage.latency();
                while out.len() < case.frames {
                    let input = block::<Binary64>(case, frame);
                    let applied = stage.apply(|blocks| blocks.copy_from_slice(&[input]));
                    out.extend(applied.iter().flatten().map(|sample| sample.raw()));
                    frame = frame.saturating_add(input.len());
                }
            }
            Format::Binary64AsBinary32 => {
                let mut stage = OutputStage::<Binary64, f32>::limited(limiter(case));
                latency = stage.latency();
                while out.len() < case.frames {
                    let input = block::<Binary64>(case, frame);
                    let applied = stage.apply_narrowing(|blocks| blocks.copy_from_slice(&[input]));
                    out.extend(
                        applied
                            .iter()
                            .flatten()
                            .map(|sample| f64::from(sample.raw())),
                    );
                    frame = frame.saturating_add(input.len());
                }
            }
            Format::Binary32 => {
                let mut stage = OutputStage::<Binary32, f32>::limited(limiter(case));
                latency = stage.latency();
                while out.len() < case.frames {
                    let input = block::<Binary32>(case, frame);
                    let applied = stage.apply(|blocks| blocks.copy_from_slice(&[input]));
                    out.extend(
                        applied
                            .iter()
                            .flatten()
                            .map(|sample| f64::from(sample.raw())),
                    );
                    frame = frame.saturating_add(input.len());
                }
            }
        }
        out.truncate(case.frames);
        (out, latency)
    }

    /// Whether `sample` holds to the limited sine of `ideal`, `v`: signed as `v` is, between
    /// `lowest·|v| - below` and `highest·|v| + above`, `lowest` and `highest` the gains of
    /// the range's ends.
    fn holds(sample: f64, ideal: f64, gains: (f64, f64), allowed: (f64, f64)) -> bool {
        let signed = if ideal < 0.0_f64 { -sample } else { sample };
        signed >= gains.0 * ideal.abs() - allowed.0 && signed <= gains.1 * ideal.abs() + allowed.1
    }

    /// The frame from which every sample of `samples` holds to `plan` in `format` (the frame
    /// after the last that does not), `latency` when every one from it on does.
    fn settled(
        case: &Case,
        plan: &Value,
        format: Format,
        samples: &[f64],
        latency: usize,
    ) -> usize {
        let magnitude = case.amplitude.abs();
        let within = &plan["within"];
        let gains = (
            number(within, "lowest") / magnitude,
            number(within, "highest") / magnitude,
        );
        let allowance = &plan["allowances"][format.key()];
        let allowed = (number(allowance, "below"), number(allowance, "above"));
        samples
            .iter()
            .enumerate()
            .skip(latency)
            .rev()
            .find(|&(frame, sample)| {
                let ideal = case.ideal(frame.saturating_sub(latency));
                !holds(*sample, ideal, gains, allowed)
            })
            .map_or(latency, |(frame, _)| frame.saturating_add(1))
    }

    #[test]
    fn holds_a_sample_to_the_range_and_the_allowance_signed_as_the_sine() {
        // Gains 0.5 to 0.75 of a sine at 2 (so from 1 to 1.5), allowances 0.01 below and 0.02
        // above.
        let (gains, allowed) = ((0.5_f64, 0.75_f64), (0.01_f64, 0.02_f64));
        for (sample, ideal, held) in [
            (1.0_f64, 2.0_f64, true),
            (0.99_f64, 2.0_f64, true),
            (0.989_f64, 2.0_f64, false),
            (1.52_f64, 2.0_f64, true),
            (1.521_f64, 2.0_f64, false),
            (-1.0_f64, -2.0_f64, true),
            (-0.989_f64, -2.0_f64, false),
            (-1.521_f64, -2.0_f64, false),
            (1.0_f64, -2.0_f64, false),
            (0.02_f64, 0.0_f64, true),
            (-0.01_f64, 0.0_f64, true),
            (-0.011_f64, 0.0_f64, false),
            (0.021_f64, 0.0_f64, false),
        ] {
            assert_eq!(
                holds(sample, ideal, gains, allowed),
                held,
                "{sample} for {ideal}"
            );
        }
    }

    #[test]
    fn settles_by_the_start_of_each_plan_in_every_format_at_every_rate() {
        let vectors = vectors();
        let accepted: Vec<&(Case, Value)> = vectors
            .iter()
            .filter(|(_, plan)| plan.get("refused").is_none())
            .collect();
        // Every rate of the shared matrix, and every detector at each, is swept.
        let swept: BTreeSet<(u32, &str)> = accepted
            .iter()
            .map(|(case, _)| (case.rate.hz(), case.detector.name()))
            .collect();
        let wanted: BTreeSet<(u32, &str)> = matrix::sample_rates()
            .into_iter()
            .flat_map(|rate| Detector::ALL.map(|detector| (rate.hz(), detector.name())))
            .collect();
        assert_eq!(swept, wanted, "the rates and detectors swept");
        let mut failures = Vec::new();
        let mut late = BTreeSet::new();
        for (case, plan) in accepted {
            let start = count(plan, "start");
            for format in Format::ALL {
                let (samples, latency) = render(case, format);
                assert_eq!(
                    count(plan, "latency"),
                    latency,
                    "{}: the latency",
                    case.name
                );
                let silent = samples
                    .iter()
                    .take(latency)
                    .filter(|sample| sample.to_bits() != 0_u64)
                    .count();
                assert_eq!(
                    silent,
                    0,
                    "{} in {}: silence over the latency",
                    case.name,
                    format.key()
                );
                let settled = settled(case, plan, format, &samples, latency);
                if settled > start {
                    failures.push(format!(
                        "{} in {}: settles at frame {settled}, after its start {start}",
                        case.name,
                        format.key()
                    ));
                }
                if settled > latency {
                    let _ = late.insert(case.detector.name());
                }
            }
        }
        assert_eq!(
            failures,
            Vec::<String>::new(),
            "renders settled after their start"
        );
        // The control: a start at the latency would be refused for every detector.
        assert_eq!(
            late,
            Detector::ALL
                .map(Detector::name)
                .into_iter()
                .collect::<BTreeSet<_>>(),
            "the detectors whose renders settle after their latency"
        );
    }
}
