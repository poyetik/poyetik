//! The laws of a driven box: its two bodies give the same bits.
//!
//! A box with parameters has two bodies, `audio_core::Object::process` for the blocks where
//! every parameter keeps one value and `audio_core::Driven::process_driven` for those where
//! one changes: nothing but these laws holds them together.

use core::fmt;

use audio_battery::{BLOCKS, param_sets, run_blocks, special_input, splitmix64};
use audio_core::host::{ParamBounds as _, Raw};
use audio_core::{
    BLOCK_SIZE, Binary32, Binary64, Block, BoxInstance, Dispatch, DrivenValues, ParamSpec,
    ParamValues, Precision, Sample, SampleRate, Spec,
};

use crate::heap_operations_during;
use crate::laws::{LawSample, Unlawful, check_heap, entry, shown, unbuilt, unlawful};
use crate::matrix::{PRECISIONS, sample_rates};

/// How a block of a run is rendered as the engine renders it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Body {
    /// By the driven body.
    Driven,
    /// By the steady body, given its values before it.
    Set,
    /// By the steady body, given nothing before it: after a block of the steady body, whose
    /// values stay, as `audio_core::Driven::set` lets a plan render it, never after a driven
    /// block, which a set follows.
    Kept,
}

/// Which blocks of a run are rendered by the steady body, the others by the driven one: none,
/// every other from the first or from the second, runs of both, so that each body follows
/// the other and itself, and steady blocks given no values after a steady one, so that the
/// steady body does not need values before each block.
const STEADY: [[Body; BLOCKS]; 5] = {
    use Body::{Driven, Kept, Set};
    [
        [Driven; BLOCKS],
        [Set, Driven, Set, Driven, Set, Driven, Set, Driven],
        [Driven, Set, Driven, Set, Driven, Set, Driven, Set],
        [Driven, Driven, Set, Set, Set, Driven, Set, Driven],
        [Set, Kept, Driven, Set, Kept, Kept, Driven, Set],
    ]
};

/// The frames of a block of `N` frames where the runs that change once per block
/// ([`Motion::Step`]) change: every frame of a block of [`BLOCK_SIZE`] frames or fewer, else
/// [`BLOCK_SIZE`] of them, spread from its first frame to its last ([`step_frame`]).
fn step_slots<const N: usize>() -> usize {
    N.min(BLOCK_SIZE)
}

/// How many runs change once per block in blocks of `N` frames: each of the [`BLOCKS`] blocks
/// of a run changes at a slot of its own ([`step_slots`]), so that over them every slot is one
/// where the values change, and a block of fewer frames than a run has blocks changes at its
/// first frame in each.
fn steps<const N: usize>() -> usize {
    step_slots::<N>().div_ceil(BLOCKS)
}

/// The frame where the block `block` of the run `first` of those that change once per block
/// changes, in blocks of `N` frames: its slot, `first` runs of [`BLOCKS`] blocks, then
/// `block`, the slots ([`step_slots`]) spread evenly from frame 0 to frame `N - 1`.
fn step_frame<const N: usize>(first: usize, block: usize) -> usize {
    let slots = step_slots::<N>();
    let slot = first
        .wrapping_mul(BLOCKS)
        .wrapping_add(block)
        .checked_rem(slots)
        .unwrap_or_default();
    slot.saturating_mul(N.saturating_sub(1))
        .checked_div(slots.saturating_sub(1))
        .unwrap_or_default()
}

/// How the parameters move over a run, frame by frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Motion {
    /// Not at all: one of the battery's parameter sets, by its place.
    Held(usize),
    /// From one end of the range to the other at each change, a parameter apart from the next.
    Ends,
    /// To a value drawn at each change.
    Random,
    /// Once per block, at a frame of its own in each ([`step_frame`]): the run of its first
    /// field, whose first block changes at the frame of its second.
    Step(usize, usize),
    /// Between the two zeros at each change, where the range accepts them.
    Zeros,
    /// To a value drawn at each change, for one parameter, the others staying at their default.
    Alone(usize),
}

impl fmt::Display for Motion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Held(set) => write!(f, "parameter set {set} held"),
            Self::Ends => f.write_str("every parameter from one end of its range to the other"),
            Self::Random => f.write_str("every parameter drawn"),
            Self::Step(_, frame) => {
                write!(f, "one change per block, from frame {frame} in the first")
            }
            Self::Zeros => f.write_str("every parameter from one zero to the other"),
            Self::Alone(index) => write!(f, "parameter {index} drawn alone"),
        }
    }
}

impl Motion {
    /// The motions that hold the values of the box type `spec`, one per parameter set of the
    /// battery, each with that set, which its instances are created with.
    fn held(spec: &Spec) -> Vec<(Self, ParamValues)> {
        param_sets(spec)
            .into_iter()
            .enumerate()
            .map(|(set, values)| (Self::Held(set), values))
            .collect()
    }

    /// The motions that move the values of the box type `spec` in blocks of `N` frames, each
    /// with the defaults, which its instances are created with.
    fn moving<const N: usize>(spec: &Spec) -> Vec<(Self, ParamValues)> {
        [Self::Ends, Self::Random]
            .into_iter()
            .chain((0..steps::<N>()).map(|first| Self::Step(first, step_frame::<N>(first, 0))))
            .chain([Self::Zeros])
            .chain((0..spec.params().len()).map(Self::Alone))
            .map(|motion| (motion, ParamValues::defaults(spec)))
            .collect()
    }

    /// The value of the parameter `param`, the `index`-th, at the change `change` of those
    /// every `R` frames, in blocks of `N` frames, with the next draws of `state`:
    /// [`ParamValues::within`] takes its parameter's default for a value its range refuses.
    fn value<const N: usize, const R: usize>(
        self,
        param: &ParamSpec,
        index: usize,
        change: usize,
        state: &mut u64,
    ) -> f64 {
        let (minimum, maximum) = (param.minimum(), param.maximum());
        let end = |upper: bool| if upper { maximum } else { minimum };
        let frame = change.wrapping_mul(R);
        let block = frame.checked_div(N).unwrap_or_default();
        match self {
            Self::Ends => end(change.wrapping_add(index).is_multiple_of(2)),
            Self::Random => drawn(minimum, maximum, state),
            Self::Step(first, _) => {
                let at = step_frame::<N>(first, block);
                let after = frame.checked_rem(N).unwrap_or_default() >= at;
                end(block.is_multiple_of(2) == after)
            }
            Self::Zeros if change.is_multiple_of(2) => 0.0_f64,
            Self::Zeros => -0.0_f64,
            Self::Alone(moving) if moving == index => drawn(minimum, maximum, state),
            Self::Held(_) | Self::Alone(_) => param.default_value(),
        }
    }
}

/// A value of `minimum` to `maximum`, drawn from `state` in steps of the range's width over
/// 2^53: with fewer bits, two formulas that round differently agree on every value drawn at
/// some rates (the probe of another formula is first refused at 8 kHz by these draws alone).
/// Rounded past an end, it is the parameter's default, as [`ParamValues::within`] takes it.
fn drawn(minimum: f64, maximum: f64, state: &mut u64) -> f64 {
    let [first, second, third, fourth, rest @ ..] = splitmix64(state).to_be_bytes();
    let high = f64::from(u32::from_be_bytes([first, second, third, fourth]));
    let low = f64::from(u32::from_be_bytes(rest).wrapping_shr(11));
    let part = (high * 2_097_152.0_f64 + low) / 9_007_199_254_740_992.0_f64;
    minimum * (1.0_f64 - part) + maximum * part
}

/// One block of `N` frames of a run, as each body is given it.
struct RunBlock<const N: usize> {
    /// How it is rendered as the engine renders it.
    body: Body,
    /// The values the steady body is given before it: those of its frames, in a steady block.
    set: ParamValues,
    /// The values the reference is given before each part of `R` frames, in order.
    parts: Vec<ParamValues>,
    /// The values of each frame, as the driven body takes them.
    driving: DrivenValues<N>,
}

/// The parameters of one run in blocks of `N` frames: those the instances are created with,
/// then those of each block.
struct Run<const N: usize = BLOCK_SIZE> {
    /// How they move.
    motion: Motion,
    /// How each block is rendered as the engine renders it.
    steady: [Body; BLOCKS],
    /// The values the instances are created with.
    start: ParamValues,
    /// Its blocks, in order.
    blocks: Vec<RunBlock<N>>,
}

impl<const N: usize> Run<N> {
    /// The run of the box type `spec` by the motion of `driven` from its start values, whose
    /// values change every `R` frames at most: over a block of the steady body, they stay at the
    /// last ones.
    fn new<const R: usize>(
        spec: &Spec,
        driven: (Motion, ParamValues),
        steady: [Body; BLOCKS],
    ) -> Self {
        Self::made::<R>(spec, driven, steady)
    }

    /// [`Run::new`]'s body, a function of its own so that mutation testing reaches it:
    /// cargo-mutants never mutates a function named `new`.
    fn made<const R: usize>(
        spec: &Spec,
        (motion, start): (Motion, ParamValues),
        steady: [Body; BLOCKS],
    ) -> Self {
        let moves = !matches!(motion, Motion::Held(_));
        let mut state = 0_u64;
        let mut last = start.clone();
        let mut frame = 0_usize;
        let blocks = steady
            .iter()
            .map(|&body| {
                let held = body != Body::Driven;
                let set = last.clone();
                let mut frames = Vec::with_capacity(N);
                for _ in 0..N {
                    if moves && !held && frame.is_multiple_of(R) {
                        let change = frame.checked_div(R).unwrap_or_default();
                        let mut index = 0_usize;
                        last = ParamValues::within(spec, |param| {
                            let value = motion.value::<N, R>(param, index, change, &mut state);
                            index = index.wrapping_add(1);
                            value
                        });
                    }
                    frames.push(last.clone());
                    frame = frame.wrapping_add(1);
                }
                let driving = DrivenValues::<N>::within(spec, |index, param, at| {
                    let default = param.default_value();
                    frames
                        .get(at)
                        .and_then(|values| values.params().get(index).copied())
                        .map_or(default, Raw::raw)
                });
                RunBlock {
                    body,
                    set,
                    parts: frames.iter().step_by(R).cloned().collect(),
                    driving,
                }
            })
            .collect();
        Self {
            motion,
            steady,
            start,
            blocks,
        }
    }

    /// The values at `place`, as a law names them, for parts of `R` frames.
    fn values_at<const R: usize>(&self, place: Place) -> Vec<f64> {
        let part = place.frame.checked_div(R).unwrap_or_default();
        self.blocks
            .get(place.block)
            .and_then(|block| block.parts.get(part))
            .map(shown)
            .unwrap_or_default()
    }
}

impl<const N: usize> fmt::Display for Run<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let blocks = |rendered: fn(Body) -> bool| -> Vec<usize> {
            (0_usize..)
                .zip(self.steady)
                .filter_map(|(block, body)| rendered(body).then_some(block))
                .collect()
        };
        let steady = blocks(|body| body != Body::Driven);
        let kept = blocks(|body| body == Body::Kept);
        write!(f, "{}, steady blocks {steady:?}", self.motion)?;
        if kept.is_empty() {
            Ok(())
        } else {
            write!(f, ", {kept:?} given no values")
        }
    }
}

/// Where a sample of a run lies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    /// Its block.
    block: usize,
    /// Its outlet.
    outlet: usize,
    /// Its frame in its block.
    frame: usize,
}

impl Place {
    /// The place of the sample `index` of a run in blocks of `N` frames of a box of `outlets`
    /// outlets, which [`run_blocks`] gives block after block, outlet after outlet.
    fn of<const N: usize>(index: usize, outlets: usize) -> Self {
        let rendered = index.checked_div(N).unwrap_or_default();
        Self {
            block: rendered.checked_div(outlets).unwrap_or_default(),
            outlet: rendered.checked_rem(outlets).unwrap_or_default(),
            frame: index.checked_rem(N).unwrap_or_default(),
        }
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            block,
            outlet,
            frame,
        } = self;
        write!(f, "block {block}, outlet {outlet}, frame {frame}")
    }
}

/// The first sample of `rendered` whose bits are not those of `expected`, two runs of a box
/// of `outlets` outlets, with its place.
fn first<S: LawSample, const N: usize>(
    rendered: &[Block<S, N>],
    expected: &[Block<S, N>],
    outlets: usize,
) -> Option<(Place, S, S)> {
    rendered
        .iter()
        .flatten()
        .zip(expected.iter().flatten())
        .enumerate()
        .find(|&(_, (given, wanted))| given.bits() != wanted.bits())
        .map(|(index, (&given, &wanted))| (Place::of::<N>(index, outlets), given, wanted))
}

/// `sample` as a law names it: its value and its bits.
fn named<S: LawSample>(sample: S) -> String {
    format!("{:?} ({:#x})", sample.to_binary64().raw(), sample.bits())
}

/// `blocks` blocks of `N` values in `[-1, 1)`, drawn from a fixed seed.
fn random_input<S: LawSample, const N: usize>(blocks: usize) -> Vec<Block<S, N>> {
    let mut state = 1_u64;
    (0..blocks)
        .map(|_| {
            core::array::from_fn(|_| {
                S::from_binary64(Binary64::new(drawn(-1.0_f64, 1.0_f64, &mut state)))
            })
        })
        .collect()
}

/// What creates the instances of one instance type, in engine blocks of `N` frames: so that
/// the laws are compiled once per precision and block whatever the instance type, and each
/// of their paths is held by a box that breaks it.
type Creator<S, const N: usize> =
    fn(SampleRate, &ParamValues) -> Option<Box<dyn BoxInstance<S, N>>>;

/// An instance of the instance type `T` at `rate`, of `values`, as [`Dispatch::create`]
/// creates it, if it does.
fn creator<S: Sample, T: Dispatch<S, N> + 'static, const N: usize>(
    rate: SampleRate,
    values: &ParamValues,
) -> Option<Box<dyn BoxInstance<S, N>>> {
    T::create(rate, values).map(|instance| -> Box<dyn BoxInstance<S, N>> { Box::new(instance) })
}

/// An instance of `make`'s instance type, in engine blocks of `N` frames, at `rate`, of
/// `values`.
///
/// # Errors
///
/// Returns [`unbuilt`]'s refusal when `make` creates none.
pub(crate) fn create<S: Sample, const N: usize>(
    make: Creator<S, N>,
    rate: SampleRate,
    values: &ParamValues,
) -> Result<Box<dyn BoxInstance<S, N>>, String> {
    make(rate, values).ok_or_else(|| unbuilt(N))
}

/// Whether an instance took the values it was given, as many as its box type has parameters:
/// those `values` at frame `frame` of block `block`.
///
/// # Errors
///
/// Returns the refusal, naming them, unless `taken`.
fn taken(taken: bool, (block, frame): (usize, usize), values: &ParamValues) -> Result<(), String> {
    if taken {
        Ok(())
    } else {
        Err(format!(
            "refuses as many parameters as it has, {:?} at block {block}, frame {frame}",
            shown(values)
        ))
    }
}

/// What creates the instances of a run in one precision: as the engine does, in blocks of
/// `N` frames, and for the reference, in blocks of `R`.
struct Makers<S, const N: usize, const R: usize> {
    /// In blocks of `N` frames.
    engine: Creator<S, N>,
    /// In blocks of `R` frames.
    reference: Creator<S, R>,
}

/// The reference: the run by the steady body alone, in blocks of `R` frames, each given its
/// values before it.
///
/// # Errors
///
/// Returns [`unbuilt`]'s refusal when `make` creates no instance, and [`taken`]'s when the
/// instance refuses its values.
fn reference<S: LawSample, const N: usize, const R: usize>(
    make: Creator<S, R>,
    spec: &Spec,
    rate: SampleRate,
    input: &[Block<S, N>],
    run: &Run<N>,
) -> Result<Vec<Block<S, N>>, String> {
    let mut object = create(make, rate, &run.start)?;
    let mut blocks = run.blocks.iter().enumerate();
    run_blocks(spec, input, BLOCKS, entry(), |given, outputs| {
        blocks.next().into_iter().try_for_each(|(at, block)| {
            for (part, values) in block.parts.iter().enumerate() {
                let frame = part.wrapping_mul(R);
                taken(object.receive(values), (at, frame), values)?;
                let inputs: Vec<[S; R]> = given
                    .iter()
                    .filter_map(|whole| whole.as_chunks::<R>().0.get(part).copied())
                    .collect();
                let mut rendered = vec![[S::ZERO; R]; outputs.len()];
                object.process(&inputs, &mut rendered);
                for (output, chunk) in outputs.iter_mut().zip(&rendered) {
                    for place in output.as_chunks_mut::<R>().0.iter_mut().skip(part).take(1) {
                        *place = *chunk;
                    }
                }
            }
            Ok(())
        })
    })
}

/// The run as the engine renders it, in blocks of `N` frames: by the steady body
/// the blocks where its values stay, given them before it unless they are kept
/// ([`Body::Kept`]), by the driven body the others. The outputs are set to a NaN before
/// each block, which a sample left unwritten keeps. Also returns the heap operations.
///
/// # Errors
///
/// Returns [`unbuilt`]'s refusal when `make` creates no instance, [`taken`]'s when the
/// instance refuses its values or its blocks of values (the first of them named), and why the
/// heap operations cannot be counted.
fn driven<S: LawSample, const N: usize>(
    make: Creator<S, N>,
    spec: &Spec,
    rate: SampleRate,
    input: &[Block<S, N>],
    run: &Run<N>,
) -> Result<(Vec<Block<S, N>>, usize), String> {
    let mut object = create(make, rate, &run.start)?;
    let mut operations = 0_usize;
    let mut blocks = run.blocks.iter().enumerate();
    let rendered = run_blocks(spec, input, BLOCKS, entry(), |given, outputs| {
        blocks.next().into_iter().try_for_each(|(at, block)| {
            let render = || match block.body {
                Body::Set => {
                    let took = object.receive(&block.set);
                    object.process(given, outputs);
                    took
                }
                Body::Kept => {
                    object.process(given, outputs);
                    true
                }
                Body::Driven => object.run_driven(given, outputs, &block.driving),
            };
            let (took, count) = heap_operations_during(render)?;
            operations = operations.saturating_add(count);
            let values = block.parts.first().unwrap_or(&block.set);
            taken(took, (at, 0), values)
        })
    })?;
    Ok((rendered, operations))
}

/// Checks one run on one input.
///
/// # Errors
///
/// Returns the errors of [`reference()`] and [`driven`], then the first sample of the run as the
/// engine renders it whose bits are not the reference's, with its place, both and the values
/// there, then the first broken law of the samples, with its place, and of the heap.
fn check_run<S: LawSample, const N: usize, const R: usize>(
    makers: &Makers<S, N, R>,
    spec: &Spec,
    rate: SampleRate,
    input: &[Block<S, N>],
    run: &Run<N>,
) -> Result<(), String> {
    let expected = reference(makers.reference, spec, rate, input, run)?;
    let (rendered, operations) = driven(makers.engine, spec, rate, input, run)?;
    let outlets = spec.signal_outlets();
    if let Some((place, given, wanted)) = first(&rendered, &expected, outlets) {
        let wanted = named(wanted);
        let values = run.values_at::<R>(place);
        let left = given.bits() == entry::<S>().bits();
        return Err(if left {
            format!(
                "the run as the engine renders it leaves a sample unwritten, for {wanted}, at \
                 {place}, with parameters {values:?}"
            )
        } else {
            format!(
                "the run as the engine renders it gives other bits than the reference, {} for \
                 {wanted}, at {place}, with parameters {values:?}",
                named(given)
            )
        });
    }
    if let Some((index, sample, cause)) = unlawful(&rendered) {
        let place = Place::of::<N>(index, outlets);
        let what = match cause {
            Unlawful::NotFinite => "not finite",
            Unlawful::Subnormal => "subnormal",
        };
        return Err(format!(
            "a sample is {what}, {} at {place}, with parameters {:?}",
            named(sample),
            run.values_at::<R>(place)
        ));
    }
    check_heap(operations, spec.mode())
}

/// Checks that an instance created with `values` renders as one created with the defaults,
/// then given `values`, by the steady body: the reference gives values before every block, so
/// it does not see what an instance is created with.
///
/// # Errors
///
/// Returns [`unbuilt`]'s refusal when `make` creates no instance, [`taken`]'s when the instance
/// refuses `values`, then the first sample that differs, with its place and both.
fn check_created<S: LawSample, const N: usize>(
    make: Creator<S, N>,
    spec: &Spec,
    rate: SampleRate,
    input: &[Block<S, N>],
    values: &ParamValues,
) -> Result<(), String> {
    let mut created = create(make, rate, values)?;
    let mut given = create(make, rate, &ParamValues::defaults(spec))?;
    taken(given.receive(values), (0, 0), values)?;
    let render = |object: &mut Box<dyn BoxInstance<S, N>>| {
        run_blocks(spec, input, BLOCKS, entry(), |inputs, outputs| {
            object.process(inputs, outputs);
            Ok::<(), String>(())
        })
    };
    let (created, given) = (render(&mut created)?, render(&mut given)?);
    first(&created, &given, spec.signal_outlets()).map_or(Ok(()), |(place, sample, wanted)| {
        Err(format!(
            "an instance created with its values gives other bits than one created with the \
                 defaults, then given them, {} for {}, at {place}, with parameters {:?}",
            named(sample),
            named(wanted),
            shown(values)
        ))
    })
}

/// Checks every run at every sample rate of the [`crate::matrix`], computing in `S`, then
/// that each set of values held renders the same whether an instance is created with it or
/// given it.
///
/// # Errors
///
/// Returns the first error of [`check_run`] or [`check_created`], prefixed by the rate, the
/// input and the run.
fn check_precision<S: LawSample, const N: usize, const R: usize>(
    makers: &Makers<S, N, R>,
    spec: &Spec,
    runs: &[Run<N>],
    held: &[(Motion, ParamValues)],
) -> Result<(), String> {
    let blocks = BLOCKS.saturating_mul(spec.signal_inlets());
    let inputs = [
        ("special inputs", special_input::<S, N>(blocks)),
        ("random inputs", random_input::<S, N>(blocks)),
    ];
    for rate in sample_rates() {
        for (name, input) in &inputs {
            for run in runs {
                check_run(makers, spec, rate, input, run)
                    .map_err(|problem| format!("at {} Hz: {name}, {run}: {problem}", rate.hz()))?;
            }
            for (motion, values) in held {
                check_created(makers.engine, spec, rate, input, values).map_err(|problem| {
                    format!("at {} Hz: {name}, {motion}: {problem}", rate.hz())
                })?;
            }
        }
    }
    Ok(())
}

/// Checks that the two bodies of a box type give the same bits, in both precisions and at
/// every sample rate.
///
/// The steady body alone (`audio_core::Object::process`), in blocks of `R` frames, each given
/// its values before it (`audio_core::Driven::set`), is the reference. The same values are
/// then rendered as the engine does, in blocks of
/// [`audio_core::BLOCK_SIZE`] frames (every engine block of the matrix:
/// [`check_driven_laws_at`]), by the driven body
/// (`audio_core::Driven::process_driven`) and by the steady one in the blocks where they
/// stay: the same bits, for
/// - **values that stay**, each block by either body, so that neither forgets a state the
///   other keeps;
/// - **values that change at any frame**: drawn at each frame, from one end of the range to
///   the other, once per block at each frame of a block, between the two zeros, each
///   parameter alone; with constant values alone, a body reading the first frame of each
///   block would pass;
/// - **back and forth**: driven blocks, the last values set, then steady ones, some given
///   no values after a steady block, as a plan may render them;
/// - **values an instance is created with**: each parameter set held, by the steady body
///   alone, from an instance created with it and from one created with the defaults then
///   given it, since the reference, given values before every block, does not see them.
///
/// It holds because a render does not depend on the engine block (`spec/engine-design.md`,
/// decision 2): a box that breaks that fails too. The outputs are a NaN on entry, the samples
/// are finite and never subnormal, and a live-capable box uses no heap.
///
/// `W64` and `W32` are the instance types at [`audio_core::BLOCK_SIZE`] frames in each
/// precision, `F64` and `F32` those at `R` frames, which divides it (it does not compile
/// otherwise). With `R` at 1,
/// every frame is checked: the engine's `audio_boxes::BuiltIn` creates a built-in box there,
/// and a box type known by its own type is created by `audio_core::Create::create`.
///
/// A box type without parameters has one body: nothing is checked. What these laws do not
/// see, each with the step that treats it:
/// - **a box type known only by its spec** (its factory): its smallest engine block is the
///   first of [`audio_core::ENGINE_BLOCKS`], so with `R` at that one the values change
///   every `R` frames only, and a body wrong inside them passes (any box type loaded at run
///   time: roadmap #12 step 48);
/// - **a box with parameters and no outlet**: its bits are read by the plan, so there is
///   nothing to compare: it is refused, until what it answers with can be read (roadmap #12
///   step 15);
/// - **a box that answers with messages**: only its signals are compared (roadmap #12
///   step 15);
/// - **a box in a module**: not created here; a module receives its parameters' changes while
///   it processes with roadmap #12 step 48;
/// - **the largest engine block of the matrix** ([`audio_core::MAX_ENGINE_BLOCK`]): a run is
///   [`BLOCKS`] blocks, too long to render there; [`check_driven_laws_at`] takes every other
///   engine block of the matrix, as the plan's engine-block law does;
/// - **a box that locks or waits**: only the heap is counted;
/// - **a difference the values tried do not show**: [`BLOCKS`] blocks of
///   [`audio_core::BLOCK_SIZE`] frames a run, at the rates of the matrix. The values of
///   parameters are binary64 in both precisions, drawn over their range in steps of its width
///   over 2^53: the closer to zero, the fewer of a value's own bits are
///   drawn. The random inputs are drawn alike, then rounded to the 24 bits of binary32 in a
///   binary32 render, where a difference below the last bit of the outputs shows only once
///   the box's state has grown it. Two formulas that agree on all of these pass: that a box
///   has one arithmetic for both bodies is for its review;
/// - **an error both bodies share**: the laws hold the bodies to each other only, and a box's
///   own tests and conformance see such an error only where they render it; osc~'s frequency
///   changing while it renders is measured against an exact reference by its test
///   `stays_exact_under_a_frequency_changed_at_any_frame_at_every_rate`.
///
/// # Errors
///
/// Fails when [`crate::CountingAllocator`] is not installed, since the no-heap law could not
/// be checked, then when the box type has parameters and no outlet. Otherwise returns the
/// first broken law, prefixed by the precision, the sample rate, the input and the run: an
/// instance type that creates no instance, an instance that refuses its values or its blocks
/// of values, a run whose bits differ from the reference's or that leaves an output
/// unwritten, a sample that is not finite or is subnormal, a live-capable box that uses the
/// heap, and an instance created with its values that renders otherwise than one given them;
/// values refused are named with their block and frame, and a sample refused with its block,
/// outlet and frame, its value and bits, those wanted, and the parameters there.
pub fn check_driven_laws<W64, F64, W32, F32, const R: usize>(spec: &Spec) -> Result<(), String>
where
    W64: Dispatch<Binary64> + 'static,
    F64: Dispatch<Binary64, R> + 'static,
    W32: Dispatch<Binary32> + 'static,
    F32: Dispatch<Binary32, R> + 'static,
{
    check_driven_laws_at::<W64, F64, W32, F32, BLOCK_SIZE, R>(spec, DrivenCases::Every)
}

/// The cases of the driven laws a check runs ([`check_driven_laws_at`]), so that a crate's
/// tests may put the dearer ones in the slow group of its mutation runs, which still runs
/// them, last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrivenCases {
    /// The values that move: from one end of the range to the other, drawn, once per block
    /// at a frame of its own, between the zeros, each parameter alone; each by every order of
    /// the bodies.
    Moving,
    /// The values that stay: each parameter set of the battery held, by every order of the
    /// bodies, then rendered from an instance created with it and from one given it.
    Held,
    /// Both.
    Every,
}

impl DrivenCases {
    /// Whether the motions that move the values are checked.
    const fn moving(self) -> bool {
        matches!(self, Self::Moving | Self::Every)
    }

    /// Whether the parameter sets held are checked.
    const fn held(self) -> bool {
        matches!(self, Self::Held | Self::Every)
    }
}

/// [`check_driven_laws`] in engine blocks of `N` frames, for the cases `cases`.
///
/// The run as the engine renders it is in blocks of `N` frames, `W64` and `W32` the instance
/// types at that engine block, `R` dividing it (it does not compile otherwise). Each block of a run is a
/// block of `N` frames, so a run lasts [`BLOCKS`] times `N` frames, and the motion that
/// changes once per block changes at every frame of a block of up to
/// [`audio_core::BLOCK_SIZE`] frames, else at as many frames, spread from its first to its
/// last.
///
/// # Errors
///
/// As [`check_driven_laws`]; an instance type that does not create its box type at `N`
/// frames is refused by the refusal a plan gives it.
pub fn check_driven_laws_at<W64, F64, W32, F32, const N: usize, const R: usize>(
    spec: &Spec,
    cases: DrivenCases,
) -> Result<(), String>
where
    W64: Dispatch<Binary64, N> + 'static,
    F64: Dispatch<Binary64, R> + 'static,
    W32: Dispatch<Binary32, N> + 'static,
    F32: Dispatch<Binary32, R> + 'static,
{
    laws_of::<N, R>(
        spec,
        &Makers {
            engine: creator::<Binary64, W64, N>,
            reference: creator::<Binary64, F64, R>,
        },
        &Makers {
            engine: creator::<Binary32, W32, N>,
            reference: creator::<Binary32, F32, R>,
        },
        cases,
    )
}

/// [`check_driven_laws_at`] of the instance types `binary64` and `binary32` create, in each
/// precision.
///
/// # Errors
///
/// As [`check_driven_laws`].
fn laws_of<const N: usize, const R: usize>(
    spec: &Spec,
    binary64: &Makers<Binary64, N, R>,
    binary32: &Makers<Binary32, N, R>,
    cases: DrivenCases,
) -> Result<(), String> {
    const {
        assert!(
            R != 0 && N.is_multiple_of(R),
            "the reference's block divides the engine block"
        );
    }
    let ((), _) = heap_operations_during(|| ())?;
    if spec.params().is_empty() {
        return Ok(());
    }
    if spec.outlets().is_empty() {
        return Err("has parameters and no outlet: nothing to compare".to_owned());
    }
    let held = if cases.held() {
        Motion::held(spec)
    } else {
        Vec::new()
    };
    let moving = if cases.moving() {
        Motion::moving::<N>(spec)
    } else {
        Vec::new()
    };
    let mut runs = Vec::new();
    for motion in held.iter().cloned().chain(moving) {
        for steady in STEADY {
            runs.push(Run::<N>::new::<R>(spec, motion.clone(), steady));
        }
    }
    for precision in PRECISIONS {
        match precision {
            Precision::Binary64 => check_precision(binary64, spec, &runs, &held),
            Precision::Binary32 => check_precision(binary32, spec, &runs, &held),
        }
        .map_err(|problem| format!("binary{}, {problem}", precision.bits()))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "driven_tests.rs"]
mod tests;
