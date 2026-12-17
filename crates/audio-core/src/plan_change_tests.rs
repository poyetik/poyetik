//! Tests of the changes a plan applies to its boxes' parameters (#12 step 41): each at its
//! frame, ramped by its parameter's kind, the driven body only for a block where a value
//! changes. Each box here outputs, on its first outlet, the value it is driven by at each
//! frame, and on its second which body rendered the block (0 the steady body, 1 the driven
//! one), so that a render shows both.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use super::tests::SIGNAL;
use crate::host::Raw as _;
use crate::{
    AlgorithmVersion, Binary64, Block, BoxInstance, Capability, Change, Connection, Create,
    Dispatch, Driven, DrivenValues, Driving, EventQuantum, Inlet, Node, NodeId, Object, ObjectSpec,
    ParamKind, ParamRef, ParamSpec, ParamValues, Patch, Plan, Sample, SampleRate, Spec, Typed,
    Values,
};

/// The rate of these tests: a millisecond is 48 frames.
fn rate() -> SampleRate {
    SampleRate::new(48_000).expect("valid sample rate")
}

/// Outputs the value it is driven by, and which body rendered the block.
#[derive(Debug)]
struct Probe(Binary64);
impl<S: Sample, const N: usize> Object<S, N> for Probe {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        let mut outputs = outputs.iter_mut();
        if let Some(value) = outputs.next() {
            value.fill(S::from_binary64(self.0));
        }
        if let Some(body) = outputs.next() {
            body.fill(S::ZERO);
        }
    }
}
impl<S: Sample, const N: usize> Driven<S, N, 1> for Probe {
    fn set(&mut self, values: Values<1>) {
        let [value] = values.get();
        self.0 = value;
    }

    fn process_driven(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        driving: Driving<'_, N, 1>,
    ) {
        let [values] = driving.blocks();
        let mut outputs = outputs.iter_mut();
        if let Some(output) = outputs.next() {
            for (sample, &value) in output.iter_mut().zip(values) {
                *sample = S::from_binary64(value);
            }
        }
        if let Some(body) = outputs.next() {
            body.fill(S::from_binary64(Binary64::new(1.0)));
        }
    }
}

/// Outputs the two values it is driven by, one per outlet: a box type of two parameters
/// beside one of one, sharing the plan's scratch.
#[derive(Debug)]
struct Pair([Binary64; 2]);
impl<S: Sample, const N: usize> Object<S, N> for Pair {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for (output, &value) in outputs.iter_mut().zip(&self.0) {
            output.fill(S::from_binary64(value));
        }
    }
}
impl<S: Sample, const N: usize> Driven<S, N, 2> for Pair {
    fn set(&mut self, values: Values<2>) {
        self.0 = values.get();
    }

    fn process_driven(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        driving: Driving<'_, N, 2>,
    ) {
        for (output, values) in outputs.iter_mut().zip(driving.blocks()) {
            for (sample, &value) in output.iter_mut().zip(values) {
                *sample = S::from_binary64(value);
            }
        }
    }
}
struct PairType;
impl Create<2> for PairType {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 2] = &[
        crate::param!("left", "left", 1.0, -10.0, 10.0, ParamKind::Stepped),
        crate::param!("right", "right", 2.0, -10.0, 10.0, ParamKind::Stepped),
    ];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        values: Values<2>,
    ) -> impl Driven<S, N, 2> + 'static {
        Pair(values.get())
    }
}

/// Outputs the value it is driven by, and on its second outlet, from its steady body, how
/// many times it has been given its values (`set`), from its driven body -1: what shows
/// whether a plan gives a box its values only when they changed.
#[derive(Debug)]
struct Counted {
    /// The value it holds.
    value: Binary64,
    /// How many times it has been given its values.
    sets: u32,
}
impl<S: Sample, const N: usize> Object<S, N> for Counted {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        let mut outputs = outputs.iter_mut();
        if let Some(value) = outputs.next() {
            value.fill(S::from_binary64(self.value));
        }
        if let Some(sets) = outputs.next() {
            sets.fill(S::from_binary64(Binary64::new(f64::from(self.sets))));
        }
    }
}
impl<S: Sample, const N: usize> Driven<S, N, 1> for Counted {
    fn set(&mut self, values: Values<1>) {
        let [value] = values.get();
        self.value = value;
        self.sets = self.sets.saturating_add(1);
    }

    fn process_driven(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        driving: Driving<'_, N, 1>,
    ) {
        let [values] = driving.blocks();
        let mut outputs = outputs.iter_mut();
        if let Some(output) = outputs.next() {
            for (sample, &value) in output.iter_mut().zip(values) {
                *sample = S::from_binary64(value);
            }
        }
        if let Some(body) = outputs.next() {
            body.fill(S::from_binary64(Binary64::new(-1.0)));
        }
    }
}

/// The box type of [`Counted`]: one stepped parameter.
struct CountedType;
impl Create<1> for CountedType {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 1] = &[crate::param!(
        "value",
        "value",
        1.0,
        -10.0,
        10.0,
        ParamKind::Stepped
    )];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        values: Values<1>,
    ) -> impl Driven<S, N, 1> + 'static {
        let [value] = values.get();
        Counted { value, sets: 0 }
    }
}
const COUNT: ObjectSpec = ObjectSpec::new::<CountedType, 1>(
    "count~",
    "count",
    &[],
    &[SIGNAL, SIGNAL],
    &[],
    AlgorithmVersion::FIRST,
);

/// A probe box type `$name` of the parameter `$param`, and its spec `$spec` named `$kind`.
macro_rules! probe {
    ($name:ident, $spec:ident, $kind:literal, $param:expr) => {
        struct $name;
        impl Create<1> for $name {
            const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
            const PARAMS: &'static [ParamSpec; 1] = &[$param];

            fn create<S: Sample, const N: usize>(
                _rate: SampleRate,
                values: Values<1>,
            ) -> impl Driven<S, N, 1> + 'static {
                let [value] = values.get();
                Probe(value)
            }
        }
        const $spec: ObjectSpec = ObjectSpec::new::<$name, 1>(
            $kind,
            "probe",
            &[],
            &[SIGNAL, SIGNAL],
            &[],
            AlgorithmVersion::FIRST,
        );
    };
}

probe!(
    LinearType,
    LINEAR,
    "linear~",
    crate::param!("value", "value", 1.0, -10.0, 10.0, ParamKind::linear(1_000))
);
probe!(
    GlideType,
    GLIDE,
    "glide~",
    crate::param!(
        "value",
        "value",
        1.0,
        -10.0,
        10.0,
        ParamKind::exponential(1_000, None)
    )
);
probe!(
    FloorType,
    FLOOR,
    "floor~",
    crate::param!(
        "value",
        "value",
        1.0,
        0.0,
        10.0,
        ParamKind::exponential(1_000, Some(1.0e-3_f64))
    )
);
probe!(
    StillType,
    STILL,
    "still~",
    crate::param!("value", "value", 1.0, -10.0, 10.0, ParamKind::linear(0))
);
probe!(
    StepType,
    STEP,
    "step~",
    crate::param!("value", "value", 1.0, -10.0, 10.0, ParamKind::Stepped)
);
probe!(
    TriggerType,
    TRIGGER,
    "trigger~",
    crate::param!("value", "value", 1.0, -10.0, 10.0, ParamKind::Trigger)
);
probe!(
    AboveType,
    ABOVE,
    "above~",
    crate::param!("value", "value", 1.0, 0.0, 10.0, ParamKind::Stepped)
);
probe!(
    BelowType,
    BELOW,
    "below~",
    crate::param!("value", "value", -1.0, -10.0, -0.0, ParamKind::Stepped)
);

/// Takes its two inlets to the engine output.
#[derive(Debug)]
struct Sink;
impl<S: Sample, const N: usize> Object<S, N> for Sink {
    fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
}
impl Create<0> for Sink {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
    }
}
const SINK: ObjectSpec = ObjectSpec::new::<Sink, 0>(
    "out~",
    "output",
    &[SIGNAL, SIGNAL],
    &[],
    &[Capability::AudioOutput],
    AlgorithmVersion::FIRST,
);
const PAIR: ObjectSpec = ObjectSpec::new::<PairType, 2>(
    "pair~",
    "pair",
    &[],
    &[SIGNAL, SIGNAL],
    &[],
    AlgorithmVersion::FIRST,
);

/// The probe box types, one per kind and curve.
const KINDS: [&str; 6] = ["linear~", "glide~", "floor~", "still~", "step~", "trigger~"];

/// The box types of these tests, made anew at each call.
fn registry() -> [Spec; 11] {
    [
        Spec::new(LINEAR),
        Spec::new(GLIDE),
        Spec::new(FLOOR),
        Spec::new(STILL),
        Spec::new(STEP),
        Spec::new(TRIGGER),
        Spec::new(ABOVE),
        Spec::new(BELOW),
        Spec::new(COUNT),
        Spec::new(SINK),
        Spec::new(PAIR),
    ]
}

/// Creates the box types of these tests directly, in blocks of any size.
#[derive(Debug)]
struct Made<const N: usize>(Box<dyn BoxInstance<Binary64, N>>);
impl<const N: usize> Object<Binary64, N> for Made<N> {
    fn process(&mut self, inputs: &[Block<Binary64, N>], outputs: &mut [Block<Binary64, N>]) {
        self.0.process(inputs, outputs);
    }
}
impl<const N: usize> BoxInstance<Binary64, N> for Made<N> {
    fn receive(&mut self, values: &ParamValues) -> bool {
        self.0.receive(values)
    }

    fn run_driven(
        &mut self,
        inputs: &[Block<Binary64, N>],
        outputs: &mut [Block<Binary64, N>],
        values: &DrivenValues<N>,
    ) -> bool {
        self.0.run_driven(inputs, outputs, values)
    }
}
impl<const N: usize> Dispatch<Binary64, N> for Made<N> {
    fn create(rate: SampleRate, values: &ParamValues) -> Option<Self> {
        let spec = values.spec();
        let one = || values.params().array::<1>();
        let instance: Box<dyn BoxInstance<Binary64, N>> = match spec.name() {
            "linear~" => Box::new(Typed::new(
                spec,
                LinearType::create::<Binary64, N>(rate, one()?),
            )),
            "glide~" => Box::new(Typed::new(
                spec,
                GlideType::create::<Binary64, N>(rate, one()?),
            )),
            "floor~" => Box::new(Typed::new(
                spec,
                FloorType::create::<Binary64, N>(rate, one()?),
            )),
            "still~" => Box::new(Typed::new(
                spec,
                StillType::create::<Binary64, N>(rate, one()?),
            )),
            "step~" => Box::new(Typed::new(
                spec,
                StepType::create::<Binary64, N>(rate, one()?),
            )),
            "trigger~" => Box::new(Typed::new(
                spec,
                TriggerType::create::<Binary64, N>(rate, one()?),
            )),
            "above~" => Box::new(Typed::new(
                spec,
                AboveType::create::<Binary64, N>(rate, one()?),
            )),
            "below~" => Box::new(Typed::new(
                spec,
                BelowType::create::<Binary64, N>(rate, one()?),
            )),
            "count~" => Box::new(Typed::new(
                spec,
                CountedType::create::<Binary64, N>(rate, one()?),
            )),
            "pair~" => Box::new(Typed::new(
                spec,
                PairType::create::<Binary64, N>(rate, values.params().array::<2>()?),
            )),
            _ => Box::new(Typed::<_, 0>::new(
                spec,
                Sink::create::<Binary64, N>(rate, Values([])),
            )),
        };
        Some(Self(instance))
    }
}

fn node(id: u32, kind: &str) -> Node {
    Node {
        id: NodeId(id),
        kind: String::from(kind),
        params: BTreeMap::new(),
    }
}

fn wire(from: u32, outlet: usize, to: u32, inlet: u16) -> Connection {
    Connection {
        from: NodeId(from),
        outlet,
        to: NodeId(to),
        inlet: Inlet::Port(inlet),
    }
}

/// The patch of the probe `kind` (box 1) into the output (box 2).
fn probe_patch(kind: &str) -> Patch {
    Patch::new(
        vec![node(1, kind), node(2, "out~")],
        vec![wire(1, 0, 2, 0), wire(1, 1, 2, 1)],
    )
    .expect("valid patch")
}

/// A plan of the probe `kind` (box 1) into the output (box 2), in blocks of `N` frames.
fn probe<const N: usize>(kind: &str) -> Plan<Binary64, Made<N>, N> {
    quantized::<N>(kind, EventQuantum::FRAME)
}

/// [`probe`], its patch's changes acting on the grid of `quantum`.
fn quantized<const N: usize>(kind: &str, quantum: EventQuantum) -> Plan<Binary64, Made<N>, N> {
    let patch = probe_patch(kind).quantized(quantum);
    Plan::build(&patch, &registry(), rate(), crate::ExecutionMode::Offline).expect("a plan")
}

/// A change of `param` to `value` at `frame`, with the parameter's own ramp.
const fn at(frame: u64, param: ParamRef, value: f64) -> Change {
    Change::at(frame, param, value, None)
}

/// What `plan` outputs over `blocks` blocks, each channel's samples in a row, given the
/// changes `changes` (in order, sorted by frame), as a caller keeps its pending ones: the
/// changes each block took, then.
fn rendered<const N: usize>(
    plan: &mut Plan<Binary64, Made<N>, N>,
    changes: &[Change],
    blocks: usize,
) -> ([Vec<f64>; 2], Vec<usize>) {
    let mut channels = [Vec::new(), Vec::new()];
    let mut taken = Vec::new();
    let mut pending = changes;
    for _ in 0..blocks {
        let mut out = [[Binary64::new(99.0); N]; 2];
        let took = plan.process_changes(&mut out, pending);
        pending = pending.get(took..).expect("taken from the pending ones");
        taken.push(took);
        for (channel, block) in channels.iter_mut().zip(&out) {
            channel.extend(block.iter().map(|sample| sample.raw()));
        }
    }
    (channels, taken)
}

/// The bits of `values`, so that a comparison tells -0 from +0.
fn bits(values: &[f64]) -> Vec<u64> {
    values.iter().map(|value| value.to_bits()).collect()
}

/// The parameter `value` of box 1.
fn value_of<const N: usize>(plan: &Plan<Binary64, Made<N>, N>) -> ParamRef {
    plan.param(NodeId(1), "value")
        .expect("a parameter named value")
}

#[test]
fn finds_each_parameter_by_its_box_and_name() {
    let patch = Patch::new(
        vec![node(1, "step~"), node(3, "pair~"), node(2, "out~")],
        vec![wire(1, 0, 2, 0), wire(3, 0, 2, 1)],
    )
    .expect("valid patch");
    let plan = Plan::<Binary64, Made<64>, 64>::build(
        &patch,
        &registry(),
        rate(),
        crate::ExecutionMode::Offline,
    )
    .expect("a plan");
    let value = plan.param(NodeId(1), "value").expect("box 1's value");
    let left = plan.param(NodeId(3), "left").expect("box 3's left");
    let right = plan.param(NodeId(3), "right").expect("box 3's right");
    assert_eq!(
        plan.param(NodeId(1), "value"),
        Some(value),
        "the same handle again"
    );
    assert_ne!(left, right, "two parameters of one box");
    assert_ne!(value, left, "parameters of two boxes");
    assert_eq!(
        plan.param(NodeId(1), "left"),
        None,
        "a name of another box type"
    );
    assert_eq!(
        plan.param(NodeId(2), "value"),
        None,
        "a box without parameters"
    );
    assert_eq!(plan.param(NodeId(9), "value"), None, "no such box");
    // The handles set what they name.
    let mut plan = plan;
    let (channels, _) = rendered(&mut plan, &[at(0, value, 4.0), at(0, right, -3.0)], 1);
    assert_eq!(channels[0], vec![4.0_f64; 64], "box 1's value");
    assert_eq!(channels[1], vec![1.0_f64; 64], "box 3's left, unchanged");
}

#[test]
fn takes_the_changes_stamped_before_the_blocks_end_and_counts_its_frames() {
    let mut plan = probe::<64>("step~");
    let value = value_of(&plan);
    assert_eq!(plan.frame(), 0, "nothing rendered");
    let changes = [
        at(0, value, 2.0),
        at(63, value, 3.0),
        at(64, value, 4.0),
        at(200, value, 5.0),
    ];
    let (channels, taken) = rendered(&mut plan, &changes, 4);
    assert_eq!(taken, vec![2, 1, 0, 1], "per block");
    assert_eq!(plan.frame(), 256, "four blocks of 64 frames");
    assert_eq!(plan.late(), 0, "none late");
    let mut expected = vec![2.0_f64; 63];
    expected.push(3.0_f64);
    expected.extend([4.0_f64; 136]);
    expected.extend([5.0_f64; 56]);
    assert_eq!(channels[0], expected, "each at its frame");
}

/// An output channel beyond the patch's two is silence while the plan takes changes, as it
/// is without them; the patch's own channels take their change.
#[test]
fn silences_a_channel_beyond_the_patchs_while_it_takes_changes() {
    let mut plan = probe::<64>("step~");
    let value = value_of(&plan);
    let mut out = [[Binary64::new(99.0); 64]; 3];
    assert_eq!(plan.process_changes(&mut out, &[at(5, value, 2.0)]), 1);
    let [first, second, beyond] = out.map(|block| block.map(|sample| sample.raw().to_bits()));
    let mut expected = vec![1.0_f64; 5];
    expected.extend([2.0_f64; 59]);
    assert_eq!(first.to_vec(), bits(&expected), "the change at frame 5");
    assert_eq!(
        second.to_vec(),
        bits(&[1.0_f64; 64]),
        "the driven body's marker"
    );
    assert_eq!(
        beyond.to_vec(),
        bits(&[0.0_f64; 64]),
        "silence, +0 every frame"
    );
}

#[test]
fn steps_at_its_frame_by_the_driven_body_then_holds_by_the_steady_one() {
    for kind in ["step~", "trigger~", "still~"] {
        let mut plan = probe::<64>(kind);
        let value = value_of(&plan);
        let (channels, _) = rendered(&mut plan, &[at(10, value, 5.0)], 3);
        let mut expected = vec![1.0_f64; 10];
        expected.extend([5.0_f64; 182]);
        assert_eq!(channels[0], expected, "{kind}: at frame 10");
        let mut bodies = vec![1.0_f64; 64];
        bodies.extend([0.0_f64; 128]);
        assert_eq!(channels[1], bodies, "{kind}: driven, then steady");
    }
}

/// The bits a box's driven body gives for `value` held through a block, its instance
/// created with `created`: the bits the shortcut must give.
fn driven_bits<const N: usize>(kind: &str, created: f64, value: f64) -> Vec<u64> {
    let spec = registry()
        .into_iter()
        .find(|spec| spec.name() == kind)
        .expect("a probe box type");
    let values = ParamValues::of(&spec, &[Binary64::new(created)]).expect("in range");
    let mut instance = Made::<N>::create(rate(), &values).expect("created");
    let driving = DrivenValues::of(&spec, vec![[Binary64::new(value); N]]).expect("in range");
    let mut out = [[Binary64::new(99.0); N]; 2];
    assert!(
        instance.run_driven(&[], &mut out, &driving),
        "its own values"
    );
    bits(&out[0].map(crate::host::Raw::raw))
}

#[test]
fn renders_a_step_on_a_blocks_first_frame_by_the_steady_body_with_the_driven_bodys_bits() {
    for kind in KINDS {
        let mut plan = probe::<64>(kind);
        let value = value_of(&plan);
        let step = Change::at(64, value, 5.0, Some(0));
        let (channels, _) = rendered(&mut plan, &[step], 3);
        assert_eq!(
            bits(channels[0].get(64..128).expect("the second block")),
            driven_bits::<64>(kind, 1.0, 5.0),
            "{kind}: the driven body's bits"
        );
        assert_eq!(
            channels[1],
            vec![0.0_f64; 192],
            "{kind}: every block by the steady body"
        );
        assert_eq!(
            channels[0].get(128..),
            Some(&[5.0_f64; 64][..]),
            "{kind}: held after"
        );
        // One frame later, the block is driven.
        let mut later = probe::<64>(kind);
        let (driven, _) = rendered(&mut later, &[Change::at(65, value, 5.0, Some(0))], 2);
        let mut expected = vec![1.0_f64; 65];
        expected.extend([5.0_f64; 63]);
        assert_eq!(driven[0], expected, "{kind}: at frame 65");
        assert_eq!(
            driven[1].get(64..),
            Some(&[1.0_f64; 64][..]),
            "{kind}: by the driven body"
        );
    }
}

/// Frame `index` of a linear ramp from `start` to `target` over `frames` frames, by the
/// formula of `spec/measurements.md` ("Ramps"), each operation rounded once.
fn linear(start: f64, target: f64, index: u64, frames: u64) -> f64 {
    let width = target - start;
    let fraction = exact(index) / exact(frames);
    start + width * fraction
}

/// `count`, below 2^53, as the binary64 that holds it exactly: its two 32-bit halves, each
/// exact, and their sum, exact below 2^53.
fn exact(count: u64) -> f64 {
    let high = u32::try_from(count >> 32_u32).expect("below 2^64");
    let low = u32::try_from(count & 0xffff_ffff).expect("32 bits");
    f64::from(high) * 4_294_967_296.0_f64 + f64::from(low)
}

#[test]
fn ramps_a_continuous_parameter_from_its_value_at_its_frame_across_blocks() {
    let mut plan = probe::<64>("linear~");
    let value = value_of(&plan);
    let (channels, _) = rendered(&mut plan, &[at(30, value, 5.0)], 3);
    // 1 ms at 48 kHz: 48 frames, frames 30 to 77, the last one the target.
    let mut expected = vec![1.0_f64; 30];
    expected.extend((1..=48).map(|index| linear(1.0, 5.0, index, 48)));
    expected.extend([5.0_f64; 114]);
    assert_eq!(bits(&channels[0]), bits(&expected), "along the ramp");
    let mut bodies = vec![1.0_f64; 128];
    bodies.extend([0.0_f64; 64]);
    assert_eq!(channels[1], bodies, "driven while it ramps, then steady");
}

#[test]
fn ramps_along_each_curve_as_its_ramp_gives_it() {
    // Each curve's frames are its ramp's (`ramp_tests.rs` proves them against references):
    // the plan places them at their frames.
    let cases = [
        (
            "glide~",
            1.0_f64,
            4.0_f64,
            crate::Ramp::exponential(1.0, 4.0, 48, None),
        ),
        (
            "floor~",
            1.0_f64,
            0.0_f64,
            crate::Ramp::exponential(1.0, 0.0, 48, Some(1.0e-3_f64)),
        ),
        (
            "glide~",
            1.0_f64,
            -4.0_f64,
            crate::Ramp::exponential(1.0, -4.0, 48, None),
        ),
    ];
    for (kind, start, target, ramp) in cases {
        let ramp = ramp.expect("a ramp");
        let mut plan = probe::<64>(kind);
        let value = value_of(&plan);
        let (channels, _) = rendered(&mut plan, &[at(5, value, target)], 2);
        let mut expected = vec![start; 5];
        expected.extend((1..=48).map(|index| ramp.value(index)));
        expected.extend(vec![target; 75]);
        assert_eq!(bits(&channels[0]), bits(&expected), "{kind} to {target}");
    }
}

/// A change whose value is not finite is ignored, a running ramp included
/// (`spec/engine-design.md`, decision 5, "Input domain"): the ramp runs on to its target as
/// if no such change were stamped, along each curve. Freezing the ramp on one would make a
/// NaN a command to stop, which no other value is (decided 2026-12-07).
#[test]
fn runs_a_ramp_through_a_change_that_is_not_finite() {
    let cases = [
        (
            "linear~",
            4.0_f64,
            (1..=48)
                .map(|index| linear(1.0, 4.0, index, 48))
                .collect::<Vec<_>>(),
        ),
        ("glide~", 4.0_f64, {
            let ramp = crate::Ramp::exponential(1.0, 4.0, 48, None).expect("a ramp");
            (1..=48).map(|index| ramp.value(index)).collect::<Vec<_>>()
        }),
        ("floor~", 0.0_f64, {
            let ramp = crate::Ramp::exponential(1.0, 0.0, 48, Some(1.0e-3_f64)).expect("a ramp");
            (1..=48).map(|index| ramp.value(index)).collect::<Vec<_>>()
        }),
    ];
    for (kind, target, ramp) in cases {
        let mut plan = probe::<64>(kind);
        let value = value_of(&plan);
        let changes = [
            at(5, value, target),
            at(20, value, f64::NAN),
            at(30, value, f64::INFINITY),
            at(40, value, f64::NEG_INFINITY),
            at(52, value, f64::NAN),
            at(100, value, f64::INFINITY),
        ];
        let (channels, _) = rendered(&mut plan, &changes, 2);
        let mut expected = vec![1.0_f64; 5];
        expected.extend(ramp);
        expected.extend(vec![target; 75]);
        assert_eq!(
            bits(&channels[0]),
            bits(&expected),
            "{kind}: on to {target}"
        );
    }
}

#[test]
fn ramps_over_the_messages_own_duration() {
    let mut plan = probe::<64>("linear~");
    let value = value_of(&plan);
    // 500 µs: 24 frames; a step for 0.
    let changes = [
        Change::at(0, value, 3.0, Some(500)),
        Change::at(100, value, -2.0, Some(0)),
    ];
    let (channels, _) = rendered(&mut plan, &changes, 2);
    let mut expected: Vec<f64> = (1..=24).map(|index| linear(1.0, 3.0, index, 24)).collect();
    expected.extend([3.0_f64; 76]);
    expected.extend([-2.0_f64; 28]);
    assert_eq!(bits(&channels[0]), bits(&expected), "500 µs, then a step");
    // A ramp longer than the longest is the longest: it starts, and does not end soon.
    let mut long = probe::<64>("linear~");
    let longest = Change::at(0, value, 9.0, Some(u64::MAX));
    let (ramped, _) = rendered(&mut long, &[longest], 1);
    let frames = crate::ramp_frames(crate::MAX_RAMP_MICROSECONDS, rate()).expect("the longest");
    let first: Vec<f64> = (1..=64)
        .map(|index| linear(1.0, 9.0, index, frames))
        .collect();
    assert_eq!(bits(&ramped[0]), bits(&first), "the longest ramp");
}

#[test]
fn retargets_a_running_ramp_from_its_value_at_the_frame_before() {
    let mut plan = probe::<64>("linear~");
    let value = value_of(&plan);
    let (channels, _) = rendered(&mut plan, &[at(0, value, 5.0), at(20, value, -3.0)], 2);
    let mut expected: Vec<f64> = (1..=20).map(|index| linear(1.0, 5.0, index, 48)).collect();
    let before = linear(1.0, 5.0, 20, 48);
    expected.extend((1..=48).map(|index| linear(before, -3.0, index, 48)));
    expected.extend([-3.0_f64; 60]);
    assert_eq!(bits(&channels[0]), bits(&expected), "from frame 19's value");
}

/// Several changes at one frame, the last of them not finite: it is ignored, so the last
/// finite one wins, its ramp starting at that frame as if the last had never come, for a
/// continuous, a stepped and a trigger parameter (`plan.rs`, `Plan::process_changes`).
#[test]
fn takes_the_last_finite_change_of_a_frame() {
    for kind in ["linear~", "step~", "trigger~"] {
        for ignored in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut plan = probe::<64>(kind);
            let value = value_of(&plan);
            let changes = [at(8, value, 3.0), at(8, value, 7.0), at(8, value, ignored)];
            let (channels, _) = rendered(&mut plan, &changes, 2);
            let mut expected = vec![1.0_f64; 8];
            if kind == "linear~" {
                expected.extend((1..=48).map(|index| linear(1.0, 7.0, index, 48)));
                expected.extend([7.0_f64; 72]);
            } else {
                expected.extend([7.0_f64; 120]);
            }
            assert_eq!(
                bits(&channels[0]),
                bits(&expected),
                "{kind}: 7, then {ignored} ignored"
            );
        }
    }
}

#[test]
fn takes_the_last_change_of_a_frame_from_the_value_before_it() {
    for kind in ["linear~", "step~"] {
        let mut plan = probe::<64>(kind);
        let value = value_of(&plan);
        let changes = [at(8, value, 3.0), at(8, value, 7.0)];
        let (channels, _) = rendered(&mut plan, &changes, 2);
        let mut expected = vec![1.0_f64; 8];
        if kind == "linear~" {
            expected.extend((1..=48).map(|index| linear(1.0, 7.0, index, 48)));
            expected.extend([7.0_f64; 72]);
        } else {
            expected.extend([7.0_f64; 120]);
        }
        assert_eq!(bits(&channels[0]), bits(&expected), "{kind}: 7, from 1");
    }
}

#[test]
fn applies_a_late_change_at_the_blocks_first_frame_and_counts_it() {
    let mut plan = probe::<64>("step~");
    let value = value_of(&plan);
    let (_, _) = rendered(&mut plan, &[], 1);
    // Stamped at frame 3, given for the block at 64; and one before a change given earlier.
    let changes = [at(3, value, 2.0), at(70, value, 6.0), at(66, value, 4.0)];
    let (channels, taken) = rendered(&mut plan, &changes, 1);
    assert_eq!(taken, vec![3], "all three");
    assert_eq!(plan.late(), 1, "one late");
    let mut expected = vec![2.0_f64; 6];
    expected.extend([4.0_f64; 58]);
    assert_eq!(channels[0], expected, "at 64, then 4 at 70, after 6");
}

#[test]
fn takes_a_value_at_the_parameters_boundary() {
    let mut plan = probe::<64>("step~");
    let value = value_of(&plan);
    let changes = [
        at(1, value, f64::NAN),
        at(2, value, f64::INFINITY),
        at(3, value, f64::NEG_INFINITY),
        at(4, value, 99.0),
        at(5, value, -1.0e300),
        at(6, value, 1.0e-310),
        at(7, value, -1.0e-40),
        at(8, value, 2.5),
    ];
    let (channels, _) = rendered(&mut plan, &changes, 1);
    let mut expected = vec![
        1.0_f64, 1.0_f64, 1.0_f64, 1.0_f64, 10.0_f64, -10.0_f64, 0.0_f64, -0.0_f64,
    ];
    expected.extend([2.5_f64; 56]);
    assert_eq!(
        bits(&channels[0]),
        bits(&expected),
        "held, clamped, flushed"
    );
}

/// The same frames at every engine block, changes acting on a block's first and last frames
/// and within one, those that are not finite among them (ignored alike wherever they fall).
#[test]
fn renders_the_same_frames_at_every_engine_block() {
    /// What a probe of `kind` outputs over 192 frames in blocks of `N`, given changes
    /// across block boundaries.
    fn frames<const N: usize>(kind: &str) -> Vec<u64> {
        let mut plan = probe::<N>(kind);
        let value = value_of(&plan);
        let changes = [
            at(0, value, 3.0),
            at(63, value, -2.0),
            at(64, value, 6.0),
            at(64, value, f64::NAN),
            at(65, value, 0.5),
            at(100, value, f64::INFINITY),
            at(127, value, 8.0),
            at(128, value, f64::NEG_INFINITY),
            at(150, value, 0.0),
            at(151, value, f64::NAN),
        ];
        let blocks = 192_usize.div_ceil(N);
        let (channels, _) = rendered(&mut plan, &changes, blocks);
        bits(channels[0].get(..192).expect("192 frames"))
    }
    for kind in KINDS {
        let reference = frames::<1>(kind);
        assert_eq!(frames::<7>(kind), reference, "{kind}: blocks of 7");
        assert_eq!(frames::<64>(kind), reference, "{kind}: blocks of 64");
        assert_eq!(frames::<192>(kind), reference, "{kind}: one block");
    }
}

#[test]
fn ignores_a_parameter_of_another_plans_box() {
    let other = probe::<64>("step~");
    let foreign = value_of(&other);
    // Box 5 at the same place, box 1 nowhere.
    let patch = Patch::new(
        vec![node(5, "step~"), node(2, "out~")],
        vec![wire(5, 0, 2, 0), wire(5, 1, 2, 1)],
    )
    .expect("valid patch");
    let mut plan = Plan::<Binary64, Made<64>, 64>::build(
        &patch,
        &registry(),
        rate(),
        crate::ExecutionMode::Offline,
    )
    .expect("a plan");
    let (channels, taken) = rendered(&mut plan, &[at(0, foreign, 5.0)], 1);
    assert_eq!(taken, vec![1], "taken");
    assert_eq!(channels[0], vec![1.0_f64; 64], "unchanged");
    assert_eq!(channels[1], vec![0.0_f64; 64], "by the steady body");
}

#[test]
fn drives_boxes_of_several_parameter_counts_through_one_scratch() {
    let patch = Patch::new(
        vec![node(1, "linear~"), node(3, "pair~"), node(2, "out~")],
        vec![wire(1, 0, 2, 0), wire(3, 1, 2, 1)],
    )
    .expect("valid patch");
    let mut plan = Plan::<Binary64, Made<64>, 64>::build(
        &patch,
        &registry(),
        rate(),
        crate::ExecutionMode::Offline,
    )
    .expect("a plan");
    let value = value_of(&plan);
    let right = plan.param(NodeId(3), "right").expect("box 3's right");
    let (channels, _) = rendered(&mut plan, &[at(16, right, -4.0), at(32, value, 3.0)], 2);
    let mut first = vec![1.0_f64; 32];
    first.extend((1..=48).map(|index| linear(1.0, 3.0, index, 48)));
    first.extend([3.0_f64; 48]);
    assert_eq!(bits(&channels[0]), bits(&first), "box 1's ramp");
    let mut second = vec![2.0_f64; 16];
    second.extend([-4.0_f64; 112]);
    assert_eq!(channels[1], second, "box 3's right");
}

#[test]
fn gives_a_change_its_frame() {
    let plan = probe::<64>("step~");
    let value = value_of(&plan);
    for frame in [2, 70, u64::MAX] {
        assert_eq!(
            Change::at(frame, value, 0.5, None).frame(),
            frame,
            "at {frame}"
        );
    }
}

/// What box 1 of the plan of `kind` gives its second outlet, each block's first frame,
/// over `blocks` blocks of 64 frames, given `changes` of its parameter `value` at
/// `(frame, value)`.
fn bodies(kind: &str, changes: &[(u64, f64)], blocks: usize) -> Vec<f64> {
    let mut plan = probe::<64>(kind);
    let value = value_of(&plan);
    let changes: Vec<Change> = changes
        .iter()
        .map(|&(frame, to)| at(frame, value, to))
        .collect();
    let (channels, _) = rendered(&mut plan, &changes, blocks);
    channels[1].iter().step_by(64).copied().collect()
}

#[test]
fn gives_a_box_its_values_once_after_they_change_and_never_while_they_hold() {
    assert_eq!(
        bodies("count~", &[], 4),
        vec![0.0_f64; 4],
        "never given, nothing changed"
    );
    // Driven at frame 10, given its values before the next block, which holds; a step on
    // the third block's first frame given before it, rendered by the steady body; then
    // nothing more.
    assert_eq!(
        bodies("count~", &[(10, 5.0_f64), (128, 6.0_f64)], 6),
        vec![-1.0_f64, 1.0_f64, 2.0_f64, 2.0_f64, 2.0_f64, 2.0_f64],
        "once per change"
    );
}

#[test]
fn takes_a_zero_of_either_sign_at_a_zero_bound_as_given() {
    // The zeros are equal: either is within a range one of whose bounds is a zero, and is
    // kept with its sign (decision 5, "Input domain": a finite value within the range).
    for (kind, given) in [
        ("above~", -0.0_f64),
        ("above~", 0.0_f64),
        ("below~", 0.0_f64),
        ("below~", -0.0_f64),
    ] {
        let mut plan = probe::<64>(kind);
        let value = value_of(&plan);
        let (channels, _) = rendered(&mut plan, &[at(0, value, given)], 1);
        assert_eq!(
            bits(&channels[0]),
            bits(&[given; 64]),
            "{kind}: {given:?} kept"
        );
    }
}

#[test]
fn ramps_over_two_frames_from_a_duration_that_gives_two() {
    assert_eq!(
        crate::ramp_frames(42, rate()),
        Ok(2),
        "42 us at 48 kHz: 2.016 frames"
    );
    let mut plan = probe::<64>("linear~");
    let value = value_of(&plan);
    let (channels, _) = rendered(&mut plan, &[Change::at(5, value, 5.0, Some(42))], 1);
    let mut expected = vec![1.0_f64; 5];
    expected.push(linear(1.0, 5.0, 1, 2));
    expected.extend([5.0_f64; 58]);
    assert_eq!(
        bits(&channels[0]),
        bits(&expected),
        "halfway, then the target"
    );
}

#[test]
fn leaves_a_box_untouched_by_a_parameter_its_type_lacks() {
    // Box 1 of a pair's plan, at the same place as box 1 of this one: its second parameter
    // names one this box type does not have.
    let pair = Patch::new(
        vec![node(1, "pair~"), node(2, "out~")],
        vec![wire(1, 0, 2, 0), wire(1, 1, 2, 1)],
    )
    .expect("valid patch");
    let pair = Plan::<Binary64, Made<64>, 64>::build(
        &pair,
        &registry(),
        rate(),
        crate::ExecutionMode::Offline,
    )
    .expect("a plan");
    let right = pair.param(NodeId(1), "right").expect("box 1's right");
    let mut plan = probe::<64>("count~");
    let (channels, taken) = rendered(&mut plan, &[at(0, right, 5.0)], 2);
    assert_eq!(taken, vec![1, 0], "taken");
    assert_eq!(channels[0], vec![1.0_f64; 128], "unchanged");
    assert_eq!(channels[1], vec![0.0_f64; 128], "never given its values");
}

/// A grid of `frames` frames, which these tests give above 0.
fn grid(frames: u64) -> EventQuantum {
    EventQuantum::of(frames).expect("a grid above 0 frames")
}

#[test]
fn acts_on_the_first_frame_of_its_grid_at_or_after_its_stamp() {
    assert_eq!(EventQuantum::of(0), None, "no grid of 0 frames");
    assert_eq!(EventQuantum::of(1), Some(EventQuantum::FRAME), "one frame");
    assert_eq!(EventQuantum::default(), EventQuantum::FRAME, "the default");
    assert_eq!(EventQuantum::FRAME.frames(), 1, "one frame");
    assert_eq!(grid(100).frames(), 100, "its frames");
    let cases: [(u64, [(u64, u64); 6]); 4] = [
        (
            1,
            [
                (0, 0),
                (1, 1),
                (63, 63),
                (64, 64),
                (65, 65),
                (u64::MAX, u64::MAX),
            ],
        ),
        (
            7,
            [
                (0, 0),
                (1, 7),
                (6, 7),
                (7, 7),
                (8, 14),
                (u64::MAX - 1, u64::MAX - 1),
            ],
        ),
        (
            64,
            [(0, 0), (1, 64), (63, 64), (64, 64), (65, 128), (191, 192)],
        ),
        (
            u64::MAX,
            [
                (0, 0),
                (1, u64::MAX),
                (2, u64::MAX),
                (u64::MAX - 1, u64::MAX),
                (u64::MAX, u64::MAX),
                (100, u64::MAX),
            ],
        ),
    ];
    for (frames, stamps) in cases {
        for (stamp, acting) in stamps {
            assert_eq!(
                grid(frames).acting(stamp),
                acting,
                "{stamp} on a grid of {frames}"
            );
        }
    }
    // 2^64 - 2 is a multiple of 7 (2^63 - 1 is, as 2^3 is 1 past one). 2^64 - 1 is 5 past
    // a multiple of 10: its next multiple is beyond the last frame.
    assert_eq!(
        grid(10).acting(u64::MAX - 3),
        u64::MAX,
        "the last frame at most"
    );
    assert_eq!(
        grid(10).acting(u64::MAX - 5),
        u64::MAX - 5,
        "on the grid, the largest"
    );
}

#[test]
fn holds_its_quantum_in_its_patch_one_frame_unless_given() {
    let patch = probe_patch("step~");
    assert_eq!(patch.quantum(), EventQuantum::FRAME, "one frame by default");
    let quantized = patch.clone().quantized(grid(100));
    assert_eq!(quantized.quantum(), grid(100), "the grid given");
    assert!(quantized.nodes().eq(patch.nodes()), "the same boxes");
    assert!(
        quantized.connections().eq(patch.connections()),
        "the same cables"
    );
    assert_ne!(quantized, patch, "another patch");
    assert_eq!(
        quantized.quantized(EventQuantum::FRAME),
        patch,
        "back to one frame"
    );
}

/// Changes of box 1's `value` at frames on both sides of the blocks of 7, 64 and 192
/// frames, each of its own value, in order: what [`quantizes_every_change_to_its_grid_at_every_engine_block`]
/// stamps on each grid.
const STAMPS: [(u64, f64); 8] = [
    (0, 3.0),
    (5, -2.0),
    (63, 6.0),
    (64, 0.5),
    (65, 8.0),
    (99, -1.5),
    (127, 2.5),
    (150, 0.25),
];

/// The frames the changes of [`STAMPS`] act at on each grid, worked by hand: the first
/// multiple of the grid at or after each stamp.
const ACTING: [(u64, [u64; 8]); 4] = [
    (1, [0, 5, 63, 64, 65, 99, 127, 150]),
    (7, [0, 7, 63, 70, 70, 105, 133, 154]),
    (64, [0, 64, 64, 64, 128, 128, 128, 192]),
    (100, [0, 100, 100, 100, 100, 100, 200, 200]),
];

/// What a probe of `kind` on the grid of `quantum` outputs over 256 frames in blocks of
/// `N`, given the changes `stamps` of its `value`.
fn on_grid<const N: usize>(kind: &str, quantum: EventQuantum, stamps: &[(u64, f64)]) -> Vec<u64> {
    let mut plan = quantized::<N>(kind, quantum);
    let value = value_of(&plan);
    let changes: Vec<Change> = stamps
        .iter()
        .map(|&(frame, given)| at(frame, value, given))
        .collect();
    let (channels, _) = rendered(&mut plan, &changes, 256_usize.div_ceil(N));
    bits(channels[0].get(..256).expect("256 frames"))
}

/// [`STAMPS`] moved to the frames of `acting`, as a plan of one frame's grid must render
/// them for a grid's plan to be right.
fn restamped(acting: [u64; 8]) -> Vec<(u64, f64)> {
    acting
        .iter()
        .zip(STAMPS)
        .map(|(&frame, (_, given))| (frame, given))
        .collect()
}

#[test]
fn quantizes_every_change_to_its_grid_at_every_engine_block() {
    // Every kind, ramps included, on every grid, in blocks of 1, 7, 64 and 192 frames: the
    // same bits as a plan of one frame's grid given each change at its grid frame, worked by
    // hand, which the grid of one frame leaves where it is.
    for kind in KINDS {
        for (frames, acting) in ACTING {
            let expected = on_grid::<1>(kind, EventQuantum::FRAME, &restamped(acting));
            let quantum = grid(frames);
            assert_eq!(
                on_grid::<1>(kind, quantum, &STAMPS),
                expected,
                "{kind} on {frames}: blocks of 1"
            );
            assert_eq!(
                on_grid::<7>(kind, quantum, &STAMPS),
                expected,
                "{kind} on {frames}: blocks of 7"
            );
            assert_eq!(
                on_grid::<64>(kind, quantum, &STAMPS),
                expected,
                "{kind} on {frames}: blocks of 64"
            );
            assert_eq!(
                on_grid::<192>(kind, quantum, &STAMPS),
                expected,
                "{kind} on {frames}: blocks of 192"
            );
        }
    }
}

#[test]
fn refuses_a_plan_quantizing_to_its_engine_block() {
    // The cheat: a plan acting at the first frame of an engine block at or after each
    // stamp, which gives a grid's bits only where the grid is the block. Its renders differ
    // from the grid's at the grids of 7 and 100 frames, so the law above refuses it.
    let by_block: [(usize, [u64; 8]); 2] = [
        (7, [0, 7, 63, 70, 70, 105, 133, 154]),
        (64, [0, 64, 64, 64, 128, 128, 128, 192]),
    ];
    for kind in KINDS {
        for (block, cheat) in by_block {
            let cheating = on_grid::<1>(kind, EventQuantum::FRAME, &restamped(cheat));
            for (frames, acting) in ACTING {
                let right = on_grid::<1>(kind, EventQuantum::FRAME, &restamped(acting));
                let same = u64::try_from(block).is_ok_and(|block| block == frames);
                assert_eq!(
                    cheating == right,
                    same,
                    "{kind} on {frames}, blocks of {block}"
                );
            }
        }
    }
}

#[test]
fn delays_a_change_to_its_grid_frame_and_counts_it_late_only_past_it() {
    let mut plan = quantized::<64>("step~", grid(100));
    let value = value_of(&plan);
    let (_, _) = rendered(&mut plan, &[], 1);
    // Given for the block at 64, stamped before it but acting at 100, within it: delayed,
    // not late; one acting at 200 waits for its block.
    let (delayed, delayed_taken) = rendered(
        &mut plan,
        &[at(10, value, 2.0), at(50, value, 4.0), at(120, value, 6.0)],
        1,
    );
    assert_eq!(delayed_taken, vec![2], "the two acting at 100");
    assert_eq!(plan.late(), 0, "none late");
    let mut at_100 = vec![1.0_f64; 36];
    at_100.extend([4.0_f64; 28]);
    assert_eq!(delayed[0], at_100, "the last of frame 100 from it on");
    let (waiting, waiting_taken) = rendered(&mut plan, &[at(120, value, 6.0)], 2);
    assert_eq!(waiting_taken, vec![0, 1], "at 200, in the block at 192");
    let mut at_200 = vec![4.0_f64; 72];
    at_200.extend([6.0_f64; 56]);
    assert_eq!(waiting[0], at_200, "from 200 on");
    assert_eq!(plan.late(), 0, "none late");
    // Given at 256, stamped at 150, acting at 200, already processed: late, at 256.
    let (late, late_taken) = rendered(&mut plan, &[at(150, value, 9.0)], 1);
    assert_eq!(late_taken, vec![1], "taken");
    assert_eq!(plan.late(), 1, "late");
    assert_eq!(late[0], vec![9.0_f64; 64], "at the block's first frame");
}

/// What `plan` outputs over `blocks` blocks, its channels' bits in a row, and the changes
/// each block took, given `changes` through [`Plan::process_with`] with no host event, as
/// [`rendered`] gives them through [`Plan::process_changes`].
fn rendered_with<const N: usize>(
    plan: &mut Plan<Binary64, Made<N>, N>,
    changes: &[Change],
    blocks: usize,
) -> ([Vec<f64>; 2], Vec<usize>) {
    let mut channels = [Vec::new(), Vec::new()];
    let mut taken = Vec::new();
    let mut pending = changes;
    for _ in 0..blocks {
        let mut out = [[Binary64::new(99.0); N]; 2];
        let took = plan.process_with(&mut out, pending, &[]).changes;
        pending = pending.get(took..).expect("taken from the pending ones");
        taken.push(took);
        for (channel, block) in channels.iter_mut().zip(&out) {
            channel.extend(block.iter().map(|sample| sample.raw()));
        }
    }
    (channels, taken)
}

#[test]
fn takes_and_renders_the_same_changes_with_host_events_or_without() {
    // The two entry points split a block's changes alike: given no host event,
    // `process_with` takes and renders what `process_changes` does, block by block, bit for
    // bit, for changes late, at the block's end, past it and out of order, on the frame's
    // grid and a coarser one, by a step and a ramp.
    for quantum in [EventQuantum::FRAME, EventQuantum::of(24).expect("a grid")] {
        for kind in ["step~", "linear~"] {
            let mut alone = quantized::<64>(kind, quantum);
            let mut beside = quantized::<64>(kind, quantum);
            let value = value_of(&alone);
            let changes = [
                at(0, value, 2.0),
                at(63, value, 3.0),
                at(64, value, 4.0),
                at(40, value, 5.0),
                at(130, value, 6.0),
                at(129, value, 7.0),
                at(300, value, 8.0),
            ];
            let (expected, expected_taken) = rendered(&mut alone, &changes, 6);
            let (channels, taken) = rendered_with(&mut beside, &changes, 6);
            assert_eq!(taken, expected_taken, "{kind} on {quantum:?}: taken");
            for (channel, wanted) in channels.iter().zip(&expected) {
                assert_eq!(
                    bits(channel),
                    bits(wanted),
                    "{kind} on {quantum:?}: rendered"
                );
            }
            assert_eq!(beside.late(), alone.late(), "{kind} on {quantum:?}: late");
            // The regime the test is for: a change taken late, after an earlier block.
            assert!(alone.late() > 0, "{kind} on {quantum:?}: one late");
        }
    }
}
