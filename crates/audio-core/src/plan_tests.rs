//! Tests of plan building and execution, using test-only boxes, each run in both precisions
//! (`in_both_precisions!`): every instantiation of the generic plan is covered on its own.

use crate::tests::in_both_precisions;
use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

use super::Feed;
use crate::host::{Delivered, Raw};
use crate::{
    AlgorithmVersion, BLOCK_SIZE, Binary32, Binary64, Block, BoxInstance, Capability, Connection,
    CoreError, Create, Driven, Driving, Inlet, Node, NodeId, Object, ObjectSpec, ParamSpec, Patch,
    Plan, PortKind, PortSpec, Precision, Renderer, Sample, SampleRate, Spec, Typed, Values,
};

/// How these tests' plans hold their box instances: every box type through its virtual
/// table (`audio-core` cannot name `audio_boxes::BuiltIn`, whose plans the plan laws
/// of `audio-testkit` run).
type Virtual<S> = Box<dyn BoxInstance<S>>;

/// A signal port, shared by the plan's test modules.
pub(super) const SIGNAL: PortSpec = PortSpec {
    name: Cow::Borrowed("x"),
    description: Cow::Borrowed("test signal"),
    kind: PortKind::Signal,
};

/// The samples these tests read the bits of, in either precision, rendered as their own
/// floats.
trait Bits: Raw<Float: Delivered<Self> + PartialEq + core::fmt::Debug> {}
impl Bits for Binary64 {}
impl Bits for Binary32 {}

/// `value`, a literal, in the precision `S`.
fn of<S: Sample>(value: f64) -> S {
    S::from_binary64(Binary64::new(value))
}

/// Outputs a constant value: its parameter, in the precision of the render.
#[derive(Debug)]
struct Const(Binary64);
impl<S: Sample, const N: usize> Object<S, N> for Const {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for output in outputs {
            output.fill(S::from_binary64(self.0));
        }
    }
}
impl<S: Sample, const N: usize> Driven<S, N, 1> for Const {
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
        for output in outputs {
            for (sample, &value) in output.iter_mut().zip(values) {
                *sample = S::from_binary64(value);
            }
        }
    }
}
/// A box type creating [`Const`] instances, `$name`, of the parameters `$params`.
macro_rules! constant {
    ($name:ident, $params:expr) => {
        /// Creates a [`Const`] of its parameter.
        struct $name;
        impl Create<1> for $name {
            const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
            const PARAMS: &'static [ParamSpec; 1] = $params;

            fn create<S: Sample, const N: usize>(
                _rate: SampleRate,
                values: Values<1>,
            ) -> impl Driven<S, N, 1> + 'static {
                let [value] = values.get();
                Const(value)
            }
        }
    };
}
constant!(
    ConstValue,
    &[crate::param!("value", "value", 1.0, -10.0, 10.0)]
);
constant!(
    ConstLevel,
    &[crate::param!("level", "level", 1.0e-45, 0.0, 1.0)]
);
constant!(
    ConstAbove,
    &[crate::param!("value", "value", 1.0, 1.0, 2.0)]
);
const CONST: ObjectSpec = ObjectSpec::new::<ConstValue, 1>(
    "const~",
    "constant",
    &[],
    &[SIGNAL],
    &[],
    AlgorithmVersion::FIRST,
);

/// Outputs 0, 1, 2… continuing across blocks: checks that state is kept.
#[derive(Debug)]
struct Ramp(f64);
impl<S: Sample, const N: usize> Object<S, N> for Ramp {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for output in outputs {
            for sample in output.iter_mut() {
                *sample = of::<S>(self.0);
                self.0 += 1.0_f64;
            }
        }
    }
}
impl Create<0> for Ramp {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self(0.0)
    }
}
const RAMP: ObjectSpec = ObjectSpec::new::<Ramp, 0>(
    "ramp~",
    "ramp",
    &[],
    &[SIGNAL],
    &[],
    AlgorithmVersion::FIRST,
);

/// Outputs on outlet 0 the sum of its inlets, and on outlet 1 ten times that sum.
#[derive(Debug)]
struct Add;
impl<S: Sample, const N: usize> Object<S, N> for Add {
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "S is f32 or f64: IEEE 754 arithmetic, which neither overflows nor panics"
    )]
    fn process(&mut self, inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        let mut sum = [S::ZERO; N];
        for input in inputs {
            for (total, sample) in sum.iter_mut().zip(input) {
                *total += *sample;
            }
        }
        let mut outs = outputs.iter_mut();
        if let Some(first) = outs.next() {
            *first = sum;
        }
        if let Some(second) = outs.next() {
            for (scaled, summed) in second.iter_mut().zip(sum) {
                *scaled = summed * of::<S>(10.0);
            }
        }
    }
}
impl Create<0> for Add {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
    }
}
const ADD: ObjectSpec = ObjectSpec::new::<Add, 0>(
    "add~",
    "sum",
    &[SIGNAL, SIGNAL],
    &[SIGNAL, SIGNAL],
    &[],
    AlgorithmVersion::FIRST,
);

/// An output box doing nothing, whose inlets are the render's channels, shared by the plan's
/// test modules.
#[derive(Debug)]
pub(super) struct Out;
impl<S: Sample, const N: usize> Object<S, N> for Out {
    fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
}
impl Create<0> for Out {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
    }
}
const OUT: ObjectSpec = ObjectSpec::new::<Out, 0>(
    "out~",
    "output",
    &[SIGNAL, SIGNAL],
    &[],
    &[Capability::AudioOutput],
    AlgorithmVersion::FIRST,
);

/// A mono output, to check the channel count.
const MONO_OUT: ObjectSpec = ObjectSpec::new::<Out, 0>(
    "mono~",
    "mono output",
    &[SIGNAL],
    &[],
    &[Capability::AudioOutput],
    AlgorithmVersion::FIRST,
);

/// Records the sample rate it was created with on its outlet.
#[derive(Debug)]
struct Rate(f64);
impl<S: Sample, const N: usize> Object<S, N> for Rate {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for output in outputs {
            output.fill(of::<S>(self.0));
        }
    }
}
impl Create<0> for Rate {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self(f64::from(rate.hz() / 10))
    }
}
const RATE: ObjectSpec = ObjectSpec::new::<Rate, 0>(
    "rate~",
    "sample rate",
    &[],
    &[SIGNAL],
    &[],
    AlgorithmVersion::FIRST,
);

/// Copies its inlet to its outlet, bit for bit.
#[derive(Debug)]
struct Pass;
impl<S: Sample, const N: usize> Object<S, N> for Pass {
    fn process(&mut self, inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for (output, input) in outputs.iter_mut().zip(inputs) {
            *output = *input;
        }
    }
}
impl Create<0> for Pass {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
    }
}
const PASS: ObjectSpec = ObjectSpec::new::<Pass, 0>(
    "pass~",
    "identity",
    &[SIGNAL],
    &[SIGNAL],
    &[],
    AlgorithmVersion::FIRST,
);

/// An event port, shared by the plan's test modules.
pub(super) const EVENTS: PortSpec = PortSpec {
    name: Cow::Borrowed("e"),
    description: Cow::Borrowed("test events"),
    kind: PortKind::Event,
};

/// A box of an event inlet and an event outlet, whose cables a plan refuses until it delivers
/// events.
const RELAY: ObjectSpec = ObjectSpec::new::<Pass, 0>(
    "relay~",
    "events",
    &[EVENTS],
    &[EVENTS],
    &[],
    AlgorithmVersion::FIRST,
);

/// A box of an event inlet before its signal inlet and an event outlet before its signal
/// outlet, copying its one signal block: an event port has no block.
const MIXED: ObjectSpec = ObjectSpec::new::<Pass, 0>(
    "mixed~",
    "signal and events",
    &[EVENTS, SIGNAL],
    &[EVENTS, SIGNAL],
    &[],
    AlgorithmVersion::FIRST,
);

/// Outputs its level, which cannot be negative, with the smallest subnormal as default: a
/// spec no real box should have, to show that defaults are flushed too.
const LEVEL: ObjectSpec = ObjectSpec::new::<ConstLevel, 1>(
    "level~",
    "a constant level",
    &[],
    &[SIGNAL],
    &[],
    AlgorithmVersion::FIRST,
);

/// A constant whose range excludes zero: a subnormal written for it is refused.
const ABOVE: ObjectSpec = ObjectSpec::new::<ConstAbove, 1>(
    "above~",
    "constant",
    &[],
    &[SIGNAL],
    &[],
    AlgorithmVersion::FIRST,
);

/// Outputs 1 at every frame of each block but three: a NaN at frame 1, +∞ at frame 2 and
/// -∞ at frame 3; a defect no real box should have, for the output stage to replace.
#[derive(Debug)]
struct NonFinite;
impl<S: Sample, const N: usize> Object<S, N> for NonFinite {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for output in outputs {
            output.fill(of::<S>(1.0));
            output[1] = of::<S>(f64::NAN);
            output[2] = of::<S>(f64::INFINITY);
            output[3] = of::<S>(f64::NEG_INFINITY);
        }
    }
}
impl Create<0> for NonFinite {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
    }
}
const NON_FINITE: ObjectSpec = ObjectSpec::new::<NonFinite, 0>(
    "nonfinite~",
    "non-finite samples",
    &[],
    &[SIGNAL],
    &[],
    AlgorithmVersion::FIRST,
);

/// Outputs the largest binary64 value at frames 2 and 5 of each block, its opposite at frame
/// 6, and 1 elsewhere: finite, but infinite once rounded to binary32.
#[derive(Debug)]
struct Huge;
impl<S: Sample, const N: usize> Object<S, N> for Huge {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for output in outputs {
            output.fill(of::<S>(1.0));
            output[2] = of::<S>(f64::MAX);
            output[5] = of::<S>(f64::MAX);
            output[6] = of::<S>(-f64::MAX);
        }
    }
}
impl Create<0> for Huge {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
    }
}
const HUGE: ObjectSpec = ObjectSpec::new::<Huge, 0>(
    "huge~",
    "finite samples beyond binary32",
    &[],
    &[SIGNAL],
    &[],
    AlgorithmVersion::FIRST,
);

/// Outputs 1, but the largest binary64, beyond binary32, at the frames of [`HUGE_FRAMES`]
/// counted from its first, whatever the engine block.
#[derive(Debug)]
struct HugeAt(u64);
impl<S: Sample, const N: usize> Object<S, N> for HugeAt {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for output in outputs {
            for sample in output.iter_mut() {
                *sample = of::<S>(if HUGE_FRAMES.contains(&self.0) {
                    f64::MAX
                } else {
                    1.0
                });
                self.0 = self.0.saturating_add(1);
            }
        }
    }
}
impl Create<0> for HugeAt {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self(0)
    }
}
const HUGE_AT: ObjectSpec = ObjectSpec::new::<HugeAt, 0>(
    "huge-at~",
    "finite samples beyond binary32 at fixed frames",
    &[],
    &[SIGNAL],
    &[],
    AlgorithmVersion::FIRST,
);

/// The frames where `huge-at~` gives a finite sample beyond binary32: one in the first
/// block of every engine block of the tests but 1, and two at the end of a render of 72.
const HUGE_FRAMES: [u64; 3] = [2, 69, 70];

/// The blocks every `count~` box processed, in each precision apart: what shows that a
/// patch without output still runs its boxes. Only the test of patches without output
/// creates `count~` boxes, once per precision.
static COUNTED: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

/// The counter of `count~` boxes computing in `S`.
fn counted<S: Sample>() -> &'static AtomicUsize {
    match S::PRECISION {
        Precision::Binary64 => &COUNTED[0],
        Precision::Binary32 => &COUNTED[1],
    }
}

/// Counts the blocks it processes ([`COUNTED`]), and has no outlet: a box no output reads.
#[derive(Debug)]
struct Count;
impl<S: Sample, const N: usize> Object<S, N> for Count {
    fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {
        let _: usize = counted::<S>().fetch_add(1, Ordering::Relaxed);
    }
}
impl Create<0> for Count {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
    }
}
const COUNT: ObjectSpec = ObjectSpec::new::<Count, 0>(
    "count~",
    "counts its blocks",
    &[],
    &[],
    &[],
    AlgorithmVersion::FIRST,
);

/// Outputs 0.5 everywhere, declared offline-only: what a live plan refuses.
#[derive(Debug)]
struct Heavy;
impl<S: Sample, const N: usize> Object<S, N> for Heavy {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        output_all(outputs, of::<S>(0.5));
    }
}
impl Create<0> for Heavy {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::OfflineOnly;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
    }
}
const HEAVY: ObjectSpec = ObjectSpec::new::<Heavy, 0>(
    "heavy~",
    "0.5, offline only",
    &[],
    &[SIGNAL],
    &[],
    AlgorithmVersion::FIRST,
);

/// The box types these tests' plans are built from, made anew at each call.
fn registry() -> [Spec; 15] {
    [
        Spec::new(HEAVY),
        Spec::new(COUNT),
        Spec::new(CONST),
        Spec::new(RAMP),
        Spec::new(ADD),
        Spec::new(OUT),
        Spec::new(MONO_OUT),
        Spec::new(RATE),
        Spec::new(PASS),
        Spec::new(RELAY),
        Spec::new(MIXED),
        Spec::new(LEVEL),
        Spec::new(NON_FINITE),
        Spec::new(HUGE),
        Spec::new(HUGE_AT),
    ]
}

fn rate() -> SampleRate {
    SampleRate::new(48_000).expect("valid sample rate")
}

/// A box `kind` of id `id` and no parameter set, shared by the plan's test modules.
pub(super) fn node(id: u32, kind: &str) -> Node {
    Node {
        id: NodeId(id),
        kind: String::from(kind),
        params: BTreeMap::new(),
    }
}

/// `target` with `value`, a binary32 one as patch format version 1 reads them, widened
/// exactly to the binary64 a patch holds.
fn with_param(target: Node, name: &str, value: f32) -> Node {
    with_param64(target, name, f64::from(value))
}

/// `target` with `value`, in the binary64 a patch holds.
fn with_param64(mut target: Node, name: &str, value: f64) -> Node {
    let _: Option<f64> = target.params.insert(String::from(name), value);
    target
}

/// A cable from outlet `outlet` of box `from` to inlet `inlet` of box `to`, shared by the
/// plan's test modules.
pub(super) fn wire(from: u32, outlet: usize, to: u32, inlet: u16) -> Connection {
    Connection {
        from: NodeId(from),
        outlet,
        to: NodeId(to),
        inlet: Inlet::Port(inlet),
    }
}

/// A cable from outlet `outlet` of box `from` into the parameter `name` of box `to`.
fn into_param(from: u32, outlet: usize, to: u32, name: &str) -> Connection {
    Connection {
        from: NodeId(from),
        outlet,
        to: NodeId(to),
        inlet: Inlet::Param(Box::from(name)),
    }
}

fn build<S: Sample>(
    nodes: Vec<Node>,
    connections: Vec<Connection>,
) -> Result<Plan<S, Virtual<S>>, CoreError> {
    Patch::new(nodes, connections).and_then(|patch| {
        Plan::<S, Virtual<S>>::build(&patch, &registry(), rate(), crate::ExecutionMode::Offline)
    })
}

fn run<S: Sample>(plan: &mut Plan<S, Virtual<S>>, channels: usize) -> Vec<Block<S>> {
    let mut out = vec![[of::<S>(99.0); BLOCK_SIZE]; channels];
    plan.process(&mut out);
    out
}

fn block<S: Sample>(value: f64) -> Block<S> {
    [of::<S>(value); BLOCK_SIZE]
}

/// `values`, in the precision `S`, as its renders give them.
fn samples<S: Bits>(values: &[f64]) -> Vec<S::Float> {
    values.iter().map(|&value| of::<S>(value).raw()).collect()
}

/// The bits of `value`, a binary32 parameter, as a box computing in `S` outputs it.
fn bits_of<S: Bits>(value: f32) -> u64 {
    of::<S>(f64::from(value)).bits()
}

fn routes_a_box_to_the_output<S: Bits>() {
    let mut plan = build::<S>(
        vec![with_param(node(1, "const~"), "value", 0.5), node(2, "out~")],
        vec![wire(1, 0, 2, 0)],
    )
    .expect("valid patch");
    assert_eq!(plan.channels(), 2, "out~ has two inlets");
    assert_eq!(
        run(&mut plan, 2),
        vec![block::<S>(0.5), S::SILENCE],
        "unconnected inlet is silent"
    );
}

fn uses_parameter_defaults<S: Bits>() {
    let mut plan = build::<S>(
        vec![node(1, "const~"), node(2, "out~")],
        vec![wire(1, 0, 2, 1)],
    )
    .expect("valid");
    assert_eq!(
        run(&mut plan, 2),
        vec![S::SILENCE, block::<S>(1.0)],
        "default value is 1"
    );
}

fn sums_cables_into_an_inlet_and_fans_out<S: Bits>() {
    let mut plan = build::<S>(
        vec![
            with_param(node(1, "const~"), "value", 0.25),
            with_param(node(2, "const~"), "value", 0.5),
            node(3, "out~"),
        ],
        vec![wire(1, 0, 3, 0), wire(2, 0, 3, 0), wire(2, 0, 3, 1)],
    )
    .expect("valid patch");
    assert_eq!(
        run(&mut plan, 2),
        vec![block::<S>(0.75), block::<S>(0.5)],
        "fan-in sums, fan-out copies"
    );
}

fn chains_boxes_and_reads_every_outlet<S: Bits>() {
    let mut plan = build::<S>(
        vec![
            with_param(node(5, "const~"), "value", 2.0),
            with_param(node(4, "const~"), "value", 3.0),
            node(3, "add~"),
            node(2, "add~"),
            node(1, "out~"),
        ],
        vec![
            wire(5, 0, 3, 0),
            wire(4, 0, 3, 1),
            wire(3, 1, 2, 0),
            wire(3, 0, 2, 1),
            wire(2, 0, 1, 0),
            wire(2, 1, 1, 1),
        ],
    )
    .expect("valid patch");
    assert_eq!(
        plan.execution_order().collect::<Vec<_>>(),
        vec![NodeId(4), NodeId(5), NodeId(3), NodeId(2), NodeId(1)],
        "dependencies first, smallest id first among ready boxes"
    );
    assert_eq!(
        run(&mut plan, 2),
        vec![block::<S>(55.0), block::<S>(550.0)],
        "(2 + 3) * 10 + (2 + 3) = 55 on outlet 0, ten times that on outlet 1"
    );
}

fn orders_independent_nodes_by_id<S: Bits>() {
    let plan = build::<S>(
        vec![
            node(9, "ramp~"),
            node(3, "ramp~"),
            node(7, "out~"),
            node(1, "ramp~"),
        ],
        vec![wire(9, 0, 7, 0), wire(1, 0, 7, 1)],
    )
    .expect("valid patch");
    assert_eq!(
        plan.execution_order().collect::<Vec<_>>(),
        vec![NodeId(1), NodeId(3), NodeId(9), NodeId(7)],
        "deterministic order"
    );
}

fn keeps_box_state_across_blocks<S: Bits>() {
    let mut plan = build::<S>(
        vec![node(1, "ramp~"), node(2, "mono~")],
        vec![wire(1, 0, 2, 0)],
    )
    .expect("valid");
    let first = run(&mut plan, 1);
    let second = run(&mut plan, 1);
    assert_eq!(first[0][0], of::<S>(0.0), "starts at zero");
    assert_eq!(
        first[0][BLOCK_SIZE - 1],
        of::<S>(63.0),
        "counts within a block"
    );
    assert_eq!(second[0][0], of::<S>(64.0), "continues in the next block");
}

fn passes_the_sample_rate_to_boxes<S: Bits>() {
    // Every rate of the shared test matrix: a plan that hands boxes a fixed rate fails at
    // all of them but one.
    let rates: Vec<u32> = crate::tests::rates()
        .into_iter()
        .map(SampleRate::hz)
        .collect();
    assert_eq!(
        rates,
        [
            8_000, 11_025, 16_000, 22_050, 44_100, 48_000, 96_000, 384_000
        ],
        "every rate of the matrix"
    );
    for hz in rates {
        let patch = Patch::new(
            vec![node(1, "rate~"), node(2, "mono~")],
            vec![wire(1, 0, 2, 0)],
        )
        .expect("valid patch");
        let rate = SampleRate::new(hz).expect("a supported rate");
        let mut plan =
            Plan::<S, Virtual<S>>::build(&patch, &registry(), rate, crate::ExecutionMode::Offline)
                .expect("valid plan");
        let tenth = f64::from(u16::try_from(hz / 10).expect("small"));
        assert_eq!(run(&mut plan, 1), vec![block::<S>(tenth)], "{hz} Hz / 10");
    }
}

fn sums_several_outputs_and_uses_the_widest_channel_count<S: Bits>() {
    let mut plan = build::<S>(
        vec![
            with_param(node(1, "const~"), "value", 0.5),
            node(2, "mono~"),
            node(3, "out~"),
        ],
        vec![wire(1, 0, 2, 0), wire(1, 0, 3, 0), wire(1, 0, 3, 1)],
    )
    .expect("valid patch");
    assert_eq!(plan.channels(), 2, "widest output");
    assert_eq!(
        run(&mut plan, 2),
        vec![block::<S>(1.0), block::<S>(0.5)],
        "outputs are summed"
    );
}

fn adapts_to_the_output_slice_length<S: Bits>() {
    let mut plan = build::<S>(
        vec![with_param(node(1, "const~"), "value", 0.5), node(2, "out~")],
        vec![wire(1, 0, 2, 0), wire(1, 0, 2, 1)],
    )
    .expect("valid patch");
    assert_eq!(
        run(&mut plan, 1),
        vec![block::<S>(0.5)],
        "extra channels are dropped"
    );
    assert_eq!(
        run(&mut plan, 3),
        vec![block::<S>(0.5), block::<S>(0.5), S::SILENCE],
        "extra slots are silent"
    );
    assert_eq!(
        run(&mut plan, 0),
        Vec::<Block<S>>::new(),
        "no output slice is fine"
    );
}

fn has_no_channel_without_an_output_box<S: Bits>() {
    let mut plan = build::<S>(vec![node(1, "ramp~")], vec![]).expect("valid patch");
    assert_eq!(plan.channels(), 0, "no output box");
    assert_eq!(run(&mut plan, 1), vec![S::SILENCE], "nothing is written");
    let mut empty = build::<S>(vec![], vec![]).expect("empty patch is valid");
    assert_eq!(
        run(&mut empty, 2),
        vec![S::SILENCE, S::SILENCE],
        "empty patch is silent"
    );
}

fn rejects_duplicate_nodes<S: Bits>() {
    assert_eq!(
        build::<S>(vec![node(1, "ramp~"), node(1, "out~")], vec![]).map(|_| ()),
        Err(CoreError::DuplicateNode(NodeId(1))),
        "ids are unique"
    );
}

fn rejects_unknown_boxes_and_parameters<S: Bits>() {
    assert_eq!(
        build::<S>(vec![node(1, "nope~")], vec![]).map(|_| ()),
        Err(CoreError::UnknownObject {
            node: NodeId(1),
            kind: String::from("nope~")
        }),
        "unknown box"
    );
    assert_eq!(
        build::<S>(vec![with_param(node(2, "const~"), "level", 1.0)], vec![]).map(|_| ()),
        Err(CoreError::UnknownParam {
            node: NodeId(2),
            name: String::from("level")
        }),
        "unknown parameter"
    );
}

fn rejects_out_of_range_parameters<S: Bits>() {
    for value in [10.5_f32, -10.5_f32, f32::INFINITY] {
        assert_eq!(
            build::<S>(vec![with_param(node(1, "const~"), "value", value)], vec![]).map(|_| ()),
            Err(CoreError::ParamOutOfRange {
                node: NodeId(1),
                name: String::from("value"),
                value: f64::from(value).to_bits(),
                minimum: (-10.0_f64).to_bits(),
                maximum: 10.0_f64.to_bits(),
            }),
            "{value} is out of range"
        );
    }
    let nan = build::<S>(
        vec![with_param(node(1, "const~"), "value", f32::NAN)],
        vec![],
    );
    assert_eq!(
        nan.map(|_| ())
            .map_err(|refused| alloc::format!("{refused}")),
        Err(String::from(
            "box 1: parameter \"value\": NaN (0x7FF8000000000000) is not within [-10.0, 10.0]"
        )),
        "NaN is rejected"
    );
    for value in [10.0_f32, -10.0_f32] {
        assert!(
            build::<S>(vec![with_param(node(1, "const~"), "value", value)], vec![]).is_ok(),
            "{value} is within range"
        );
    }
}

fn treats_subnormal_parameters_as_zero<S: Bits>() {
    // What a box is given, by bits, for a parameter written as `value`.
    let given = |kind: &str, name: &str, value: Option<f32>| {
        let source = node(1, kind);
        let source = match value {
            Some(value) => with_param(source, name, value),
            None => source,
        };
        let mut plan = build::<S>(vec![source, node(2, "mono~")], vec![wire(1, 0, 2, 0)])
            .expect("valid patch");
        run::<S>(&mut plan, 1)[0][0].bits()
    };
    // Subnormals of both signs, from the smallest to the largest, 1e-40 among them: a zero
    // of their sign (decisions 5 and 11 of spec/engine-design.md).
    for bits in [0x0000_0001_u32, 0x0001_16c2, 0x007f_ffff] {
        for sign in [0_u32, 0x8000_0000] {
            assert_eq!(
                given("const~", "value", Some(f32::from_bits(sign | bits))),
                bits_of::<S>(f32::from_bits(sign)),
                "{:#010x}",
                sign | bits
            );
        }
    }
    // From the smallest normal on, and zeros, the value is kept as written.
    for bits in [0x0080_0000_u32, 0x8080_0000, 0x3f80_0000, 0, 0x8000_0000] {
        assert_eq!(
            given("const~", "value", Some(f32::from_bits(bits))),
            bits_of::<S>(f32::from_bits(bits)),
            "{bits:#010x}"
        );
    }
    // A negative subnormal is a zero, within a range that starts at 0: accepted.
    assert_eq!(
        given("level~", "level", Some(-1.0e-40)),
        bits_of::<S>(-0.0),
        "-1e-40 is -0"
    );
    // A subnormal default is flushed too.
    assert_eq!(given("level~", "level", None), 0, "the default 1e-45 is +0");
    // A subnormal outside the range once flushed is refused, reported as written.
    let patch = Patch::new(
        vec![with_param(node(1, "above~"), "value", 1.0e-40)],
        vec![],
    )
    .expect("a valid patch");
    assert_eq!(
        Plan::<S, Virtual<S>>::build(
            &patch,
            &[Spec::new(ABOVE)],
            rate(),
            crate::ExecutionMode::Offline
        )
        .map(|_| ()),
        Err(CoreError::ParamOutOfRange {
            node: NodeId(1),
            name: String::from("value"),
            value: f64::from(1.0e-40_f32).to_bits(),
            minimum: 1.0_f64.to_bits(),
            maximum: 2.0_f64.to_bits(),
        }),
        "zero is below the range"
    );
}

fn keeps_binary64_parameters_exactly<S: Bits>() {
    // What a box is given, by bits, for a parameter written as `value` in binary64.
    let given = |value: f64| {
        let mut plan = build::<S>(
            vec![
                with_param64(node(1, "const~"), "value", value),
                node(2, "mono~"),
            ],
            vec![wire(1, 0, 2, 0)],
        )
        .expect("valid patch");
        run::<S>(&mut plan, 1)[0][0].bits()
    };
    // 0.1 and 1 + 2^-52 hold bits no binary32 holds: kept whole, then delivered in the
    // precision of the render (a binary32 render rounds them once, at its own step).
    for value in [0.1_f64, 1.0_f64 + f64::EPSILON, -9.999_999_999_999_998_f64] {
        assert_eq!(given(value), of::<S>(value).bits(), "{value:e}");
    }
    // The smallest normal binary32, 2^-126, is kept; a binary64 just below it is a zero of
    // its sign, never rounded up to it first (decisions 5 and 11 of
    // spec/engine-design.md): 2^-126 - 2^-150 would read as 2^-126 in binary32.
    let normal = f64::from(f32::MIN_POSITIVE);
    // 2^-150, its exponent field 1023 - 150 and no fraction.
    let below = normal - f64::from_bits((1023 - 150) << 52);
    for sign in [1.0_f64, -1.0_f64] {
        assert_eq!(
            given(sign * normal),
            of::<S>(sign * normal).bits(),
            "{sign} 2^-126"
        );
        assert_eq!(
            given(sign * below),
            of::<S>(sign * 0.0_f64).bits(),
            "{sign} (2^-126 - 2^-150)"
        );
        assert_eq!(
            given(sign * f64::MIN_POSITIVE),
            of::<S>(sign * 0.0_f64).bits(),
            "{sign} the smallest normal binary64"
        );
    }
    // A binary64 out of range is refused with its own bits, never rounded to binary32
    // first: 10 + 2^-49 rounds to 10 in binary32, which the range holds.
    // 2^-49, its exponent field 1023 - 49: 10's unit in the last place in binary64.
    let above = 10.0_f64 + f64::from_bits((1023 - 49) << 52);
    assert_eq!(
        above.next_down(),
        10.0_f64,
        "10 + 2^-49 is the binary64 after 10"
    );
    assert!(
        above - 10.0_f64 < (f64::from(10.0_f32.next_up()) - 10.0_f64) / 2.0_f64,
        "10 + 2^-49 is within half a binary32 step of 10, so it rounds to 10 in binary32"
    );
    assert_eq!(
        build::<S>(
            vec![with_param64(node(1, "const~"), "value", above)],
            vec![]
        )
        .map(|_| ()),
        Err(CoreError::ParamOutOfRange {
            node: NodeId(1),
            name: String::from("value"),
            value: above.to_bits(),
            minimum: (-10.0_f64).to_bits(),
            maximum: 10.0_f64.to_bits(),
        }),
        "10 + 2^-49 is out of range"
    );
}

fn rejects_invalid_connections<S: Bits>() {
    let nodes = || vec![node(1, "const~"), node(2, "out~")];
    assert_eq!(
        build::<S>(nodes(), vec![wire(3, 0, 2, 0)]).map(|_| ()),
        Err(CoreError::UnknownNode(NodeId(3))),
        "unknown source"
    );
    assert_eq!(
        build::<S>(nodes(), vec![wire(1, 0, 4, 0)]).map(|_| ()),
        Err(CoreError::UnknownNode(NodeId(4))),
        "unknown destination"
    );
    assert_eq!(
        build::<S>(nodes(), vec![wire(1, 1, 2, 0)]).map(|_| ()),
        Err(CoreError::InvalidOutlet {
            node: NodeId(1),
            outlet: 1
        }),
        "const~ has one outlet"
    );
    assert_eq!(
        build::<S>(nodes(), vec![wire(1, 0, 2, 2)]).map(|_| ()),
        Err(CoreError::InvalidInlet {
            node: NodeId(2),
            inlet: 2
        }),
        "out~ has two inlets"
    );
    // A parameter is named: one its box type lacks is refused as unknown, as a value would be.
    let into = || {
        vec![
            node(1, "const~"),
            node(2, "const~"),
            node(3, "relay~"),
            node(4, "pass~"),
        ]
    };
    assert_eq!(
        build::<S>(into(), vec![into_param(3, 0, 2, "level")]).map(|_| ()),
        Err(CoreError::UnknownParam {
            node: NodeId(2),
            name: String::from("level")
        }),
        "const~ has no parameter named level"
    );
    // A cable joins two ports of one kind, a parameter being an event inlet: a signal into
    // events or events into a signal is refused, naming both kinds.
    let kinds = |cable: Connection, outlet, inlet| {
        (
            cable.clone(),
            Err(CoreError::KindMismatch {
                connection: cable,
                outlet,
                inlet,
            }),
        )
    };
    for (cable, refused) in [
        kinds(
            into_param(1, 0, 2, "value"),
            PortKind::Signal,
            PortKind::Event,
        ),
        kinds(wire(1, 0, 3, 0), PortKind::Signal, PortKind::Event),
        kinds(wire(3, 0, 4, 0), PortKind::Event, PortKind::Signal),
        (wire(3, 0, 3, 0), Err(CoreError::Cycle(vec![NodeId(3)]))),
    ] {
        assert_eq!(
            build::<S>(into(), vec![cable.clone()]).map(|_| ()),
            refused,
            "{cable}"
        );
    }
}

fn rejects_cycles<S: Bits>() {
    assert_eq!(
        build::<S>(
            vec![
                node(1, "add~"),
                node(2, "add~"),
                node(3, "out~"),
                node(4, "ramp~")
            ],
            vec![
                wire(1, 0, 2, 0),
                wire(2, 0, 1, 0),
                wire(2, 0, 3, 0),
                wire(4, 0, 1, 1)
            ],
        )
        .map(|_| ()),
        Err(CoreError::Cycle(vec![NodeId(1), NodeId(2), NodeId(3)])),
        "the cycle and what depends on it"
    );
    assert_eq!(
        build::<S>(vec![node(1, "add~")], vec![wire(1, 0, 1, 0)]).map(|_| ()),
        Err(CoreError::Cycle(vec![NodeId(1)])),
        "a box feeding itself"
    );
}

fn renders_interleaved_frames_offline<S: Bits>() {
    let mut renderer = Renderer::new(
        build::<S>(
            vec![
                node(1, "ramp~"),
                with_param(node(2, "const~"), "value", -1.0),
                node(3, "out~"),
            ],
            vec![wire(1, 0, 3, 0), wire(2, 0, 3, 1)],
        )
        .expect("valid patch"),
    );
    let interleaved: Vec<S::Float> = renderer.render(130).expect("small render");
    assert_eq!(interleaved.len(), 260, "130 frames of 2 channels");
    assert_eq!(
        &interleaved[..6],
        samples::<S>(&[0.0_f64, -1.0_f64, 1.0_f64, -1.0_f64, 2.0_f64, -1.0_f64]),
        "interleaved left, right"
    );
    assert_eq!(
        &interleaved[256..],
        samples::<S>(&[128.0_f64, -1.0_f64, 129.0_f64, -1.0_f64]),
        "continues across blocks"
    );
    let next: Vec<S::Float> = renderer.render(1).expect("small render");
    assert_eq!(
        next,
        samples::<S>(&[130.0_f64, -1.0_f64]),
        "the next render continues exactly where the previous one stopped"
    );
}

fn renders_through_a_limited_stage_delayed_by_its_latency<S: Bits>() {
    // A quiet constant, below the ceiling: the limited stage gives it delayed, bit for bit.
    let quiet = || {
        build::<S>(
            vec![
                with_param(node(1, "const~"), "value", 0.25),
                node(2, "out~"),
            ],
            vec![wire(1, 0, 2, 0)],
        )
        .expect("valid patch")
    };
    let raw = Renderer::<_, _, S::Float>::new(quiet());
    assert_eq!(raw.latency(), 0, "raw: no latency");
    let stage_limiter = crate::tests::limiter(2);
    let mut through = Renderer::with_stage(quiet(), crate::OutputStage::limited(stage_limiter))
        .expect("a limiter of the plan's two channels");
    let latency = through.latency();
    assert_eq!(latency, 24 + 6, "0.5 ms at 48 kHz and the standard delay");
    let delayed: Vec<S::Float> = through.render(200).expect("small render");
    let mut straight = Renderer::new(quiet());
    let undelayed: Vec<S::Float> = straight
        .render(200_usize.saturating_sub(latency))
        .expect("small render");
    // Two channels per frame: the output box's two inlets.
    let lead = latency.saturating_mul(through.channels());
    assert_eq!(&delayed[lead..], &undelayed[..], "delayed, bit for bit");
    assert_eq!(
        &delayed[..lead],
        samples::<S>(&vec![0.0_f64; lead]),
        "silence first"
    );
}

/// A renderer of `plan` through a stage limited by `limiter`, giving `D`.
fn through<D: Delivered<Binary64>>(
    plan: Plan<Binary64, Virtual<Binary64>>,
    limiter: crate::TruePeakLimiter<Binary64>,
) -> Renderer<Binary64, Virtual<Binary64>, D> {
    Renderer::with_stage(plan, crate::OutputStage::limited(limiter))
        .expect("the plan's two channels")
}

/// Two ceilings of the limited renders, in dBTP and as amplitudes in binary64 computed
/// apart: at -20 dBTP, `exp(-20 × fl(ln 10 / 20))` rounds 2 ulps below 0.1; -1 dBTP, the
/// default.
const CEILINGS: [(f64, f64); 2] = [
    (-20.0_f64, 0.099_999_999_999_999_98_f64),
    (-1.0_f64, 0.891_250_938_133_745_6_f64),
];

/// A ramp rising from 0 by 1 a frame on the left of an output box, in binary64.
fn ramp() -> Plan<Binary64, Virtual<Binary64>> {
    build::<Binary64>(
        vec![node(1, "ramp~"), node(2, "out~")],
        vec![wire(1, 0, 2, 0)],
    )
    .expect("valid patch")
}

/// The bits of `samples`, each widened to binary64, which keeps every binary32 apart.
fn widened_bits<F: Copy + Into<f64>>(samples: &[F]) -> Vec<u64> {
    samples
        .iter()
        .map(|sample| (*sample).into().to_bits())
        .collect()
}

#[test]
fn settles_a_constant_at_its_exact_gain_whichever_way_it_is_given() {
    // A constant of 1 through a limited stage, rendered in binary64 and given either way,
    // settles at its exact gain ([`crate::tests::exact_steady`]) at -20 and -1 dBTP (their
    // amplitudes in binary64 computed apart): two seconds, past the release (100 ms) of the
    // need its first frames ring to; a gain the renderer lost or changed fails, where the
    // half of the ceiling the limited ramp is held above cannot see a decibel.
    for (decibels, ceiling) in CEILINGS {
        let parts = || {
            let plan = build::<Binary64>(
                vec![node(1, "const~"), node(2, "out~")],
                vec![wire(1, 0, 2, 0)],
            )
            .expect("valid patch");
            let limiter = crate::tests::limiter_at(2, decibels);
            (plan, limiter)
        };
        let render = |narrow: bool| {
            let (plan, limiter) = parts();
            if narrow {
                through::<f32>(plan, limiter)
                    .render(96_000)
                    .expect("small render")
                    .into_iter()
                    .map(f64::from)
                    .collect::<Vec<f64>>()
            } else {
                through::<f64>(plan, limiter)
                    .render(96_000)
                    .expect("small render")
            }
        };
        let (wide, narrow) = (render(false), render(true));
        // 0.5 ms at 48 kHz, the maximum lookahead in frames; the constant on the left.
        let (settled, within) =
            crate::tests::exact_steady(ceiling, crate::Detector::Standard, 24, 1.0_f64);
        for (given, last) in [
            ("binary64", wide[wide.len().saturating_sub(2)]),
            ("binary32", narrow[narrow.len().saturating_sub(2)]),
        ] {
            assert!(
                (last - settled).abs() <= within,
                "{decibels} dBTP, given as {given}: {last}, {settled} expected within {within}"
            );
        }
    }
}

#[test]
fn rounds_its_ceiling_in_binary32_when_a_binary64_render_is_given_so() {
    // A ramp rising from 0 by 1 a frame, limited: its binary64 output keeps landing next to
    // the binary64 ceiling, the nearest binary32 of which can lie above it; given as binary32,
    // every sample stays at or below the ceiling (its amplitude in binary64 computed apart:
    // at -20 dBTP, `exp(-20 × fl(ln 10 / 20))` rounds 2 ulps below 0.1), its binary64 render
    // too.
    for (decibels, ceiling) in CEILINGS {
        let render = |narrow: bool| -> f64 {
            let (plan, limiter) = (ramp(), crate::tests::limiter_at(2, decibels));
            let magnitudes: Vec<f64> = if narrow {
                let given: Vec<f32> = through(plan, limiter).render(4_096).expect("a render");
                given.iter().map(|sample| f64::from(sample.abs())).collect()
            } else {
                let given: Vec<f64> = through(plan, limiter).render(4_096).expect("a render");
                given.iter().map(|sample| sample.abs()).collect()
            };
            magnitudes.into_iter().fold(0.0_f64, crate::tests::larger)
        };
        for narrow in [false, true] {
            let peak = render(narrow);
            let context = alloc::format!("{decibels} dBTP, given as binary32: {narrow}");
            assert!(peak <= ceiling, "{context}: {peak} above {ceiling}");
            assert!(peak > ceiling / 2.0_f64, "{context}: {peak}, silenced");
        }
        // The renderer gives the bits the stage gives a host through `apply_narrowing`, its
        // ceiling rounded in binary32 alike (a ceiling left in binary64 changes the gains).
        let limited = || crate::OutputStage::limited(crate::tests::limiter_at(2, decibels));
        let blocks = 4_096 / BLOCK_SIZE;
        let rendered: Vec<f32> = Renderer::with_stage(ramp(), limited())
            .expect("the plan's two channels")
            .render(blocks * BLOCK_SIZE)
            .expect("small render");
        let (mut plan, mut stage) = (ramp(), limited());
        let mut by_block = Vec::new();
        for _ in 0..blocks {
            let given = stage.apply_narrowing(|out| plan.process(out));
            for (left, right) in given[0].iter().zip(&given[1]) {
                by_block.extend([left.raw(), right.raw()]);
            }
        }
        assert_eq!(
            widened_bits(&rendered),
            widened_bits(&by_block),
            "{decibels} dBTP: the stage's bits"
        );
    }
}

#[test]
fn keeps_its_ceiling_in_binary64_when_a_binary64_render_is_given_so() {
    // The limited ramp of the binary32 test, given as binary64: the renderer gives the bits
    // the stage gives through `apply`, its ceiling left in binary64 (one rounded in binary32
    // changes the gains at -20 dBTP).
    for decibels in [-20.0_f64, -1.0_f64] {
        let limited = || crate::OutputStage::limited(crate::tests::limiter_at(2, decibels));
        let blocks = 4_096 / BLOCK_SIZE;
        let rendered: Vec<f64> = Renderer::with_stage(ramp(), limited())
            .expect("the plan's two channels")
            .render(blocks * BLOCK_SIZE)
            .expect("small render");
        let (mut plan, mut stage) = (ramp(), limited());
        let mut applied = Vec::new();
        for _ in 0..blocks {
            let out = stage.apply(|out| plan.process(out));
            for (left, right) in out[0].iter().zip(&out[1]) {
                applied.extend([left.raw(), right.raw()]);
            }
        }
        assert_eq!(
            widened_bits(&rendered),
            widened_bits(&applied),
            "{decibels} dBTP: the stage's bits"
        );
    }
}

fn refuses_a_stage_of_another_channel_count_or_already_used<S: Bits>() {
    // Two channels: the output box's two inlets.
    let plan = || {
        build::<S>(
            vec![
                with_param(node(1, "const~"), "value", 0.25),
                node(2, "out~"),
            ],
            vec![wire(1, 0, 2, 0)],
        )
        .expect("valid patch")
    };
    let limited = |channels: u16| {
        crate::OutputStage::<S, S::Float>::limited(crate::tests::limiter(usize::from(channels)))
    };
    for channels in [1_u16, 3] {
        let refused = Renderer::with_stage(plan(), limited(channels)).map(|_| ());
        assert_eq!(
            refused,
            Err(CoreError::StageChannels {
                plan: 2,
                stage: usize::from(channels)
            }),
            "a limiter of {channels} channels for a plan of 2"
        );
    }
    for channels in [0, 1, 3] {
        let refused =
            Renderer::with_stage(plan(), crate::OutputStage::<S, S::Float>::new(channels))
                .map(|_| ());
        assert_eq!(
            refused,
            Err(CoreError::StageChannels {
                plan: 2,
                stage: channels
            }),
            "a raw stage of {channels} channels for a plan of 2"
        );
    }
    let renderer = Renderer::with_stage(plan(), limited(2)).expect("the plan's two channels");
    assert_eq!(renderer.channels(), 2, "two channels");
    let raw = Renderer::with_stage(plan(), crate::OutputStage::<S, S::Float>::new(2))
        .expect("a raw stage");
    assert_eq!(raw.channels(), 2, "a raw stage of the plan's count");
    let mut used = limited(2);
    let _ = used.apply_computed(|_| ());
    assert_eq!(
        Renderer::with_stage(plan(), used).map(|_| ()),
        Err(CoreError::UsedStage),
        "a limited stage that applied a block"
    );
    let mut used_raw = crate::OutputStage::<S, S::Float>::new(2);
    let _ = used_raw.apply_computed(|_| ());
    assert_eq!(
        Renderer::with_stage(plan(), used_raw).map(|_| ()),
        Err(CoreError::UsedStage),
        "a raw stage that applied a block"
    );
}

fn replaces_and_reports_non_finite_samples_before_delivery<S: Bits>() {
    let mut renderer = Renderer::new(
        build::<S>(
            vec![node(1, "nonfinite~"), node(2, "ramp~"), node(3, "out~")],
            vec![wire(1, 0, 3, 0), wire(2, 0, 3, 1)],
        )
        .expect("valid patch"),
    );
    assert_eq!(
        renderer.replaced(),
        crate::Replaced::default(),
        "nothing replaced before a render"
    );
    let frames = BLOCK_SIZE + 4;
    let interleaved: Vec<S::Float> = renderer.render(frames).expect("small render");
    let left: Vec<S::Float> = interleaved.iter().step_by(2).copied().collect();
    let right: Vec<S::Float> = interleaved.iter().skip(1).step_by(2).copied().collect();
    let one = of::<S>(1.0).raw();
    let zero = of::<S>(0.0).raw();
    assert_eq!(
        &left[..5],
        &[one, zero, zero, zero, one],
        "NaN, +∞ and -∞ given as +0, their neighbors kept"
    );
    assert_eq!(
        &left[BLOCK_SIZE..],
        &[one, zero, zero, zero],
        "in every block"
    );
    assert_eq!(
        right,
        (0..u16::try_from(frames).expect("a short render"))
            .map(|value| of::<S>(f64::from(value)).raw())
            .collect::<Vec<_>>(),
        "the finite channel bit for bit"
    );
    assert_eq!(
        renderer.replaced(),
        crate::Replaced::new(
            6,
            Some(crate::FirstReplaced {
                frame: 1,
                channel: 0
            })
        )
        .expect("a count and a first sample that agree"),
        "three per block, the first at frame 1 of channel 0"
    );
    let mut more = vec![zero; 2 * BLOCK_SIZE];
    assert_eq!(renderer.render_into(&mut more), Ok(()), "no end");
    assert_eq!(
        renderer.replaced().count(),
        6 + 3,
        "the third block computed, for its first frames: counted when computed"
    );
}

#[test]
fn replaces_what_a_narrower_format_makes_infinite_as_it_is_given() {
    let plan = || {
        build::<Binary64>(
            vec![node(1, "ramp~"), node(2, "huge~"), node(3, "out~")],
            vec![wire(1, 0, 3, 0), wire(2, 0, 3, 1)],
        )
        .expect("valid patch")
    };
    let mut narrow = Renderer::new(plan());
    let given: Vec<f32> = narrow.render(BLOCK_SIZE + 8).expect("small render");
    let right: Vec<f32> = given.iter().skip(1).step_by(2).copied().collect();
    assert_eq!(
        &right[..8],
        &[1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0],
        "the samples beyond binary32 given as +0, the others kept"
    );
    assert_eq!(&right[BLOCK_SIZE..], &right[..8], "in every block");
    assert!(
        right.iter().all(|sample| sample.is_finite()),
        "no infinity given"
    );
    let left: Vec<f32> = given.iter().step_by(2).copied().collect();
    assert_eq!(left[BLOCK_SIZE + 7], 71.0, "the other channel kept");
    assert_eq!(
        narrow.replaced(),
        crate::Replaced::new(
            6,
            Some(crate::FirstReplaced {
                frame: 2,
                channel: 1
            })
        )
        .expect("a count and a first sample that agree"),
        "three per block given, from the frame they were given at"
    );
    // Given in its own precision, nothing is replaced: binary64 holds them.
    let mut wide = Renderer::new(plan());
    let kept: Vec<f64> = wide.render(8).expect("small render");
    assert_eq!(kept[5], f64::MAX, "kept in binary64");
    assert_eq!(wide.replaced(), crate::Replaced::default());
}

fn renders_nothing_for_zero_frames_or_channels<S: Bits>() {
    let mut renderer = Renderer::new(
        build::<S>(
            vec![node(1, "ramp~"), node(2, "mono~")],
            vec![wire(1, 0, 2, 0)],
        )
        .expect("valid patch"),
    );
    assert_eq!(
        renderer.render(0),
        Ok(Vec::<S::Float>::new()),
        "zero frames"
    );
    assert_eq!(
        renderer.render(64).expect("small render"),
        (0..64_u16)
            .map(|value| of::<S>(f64::from(value)).raw())
            .collect::<Vec<_>>(),
        "nothing was processed before"
    );
}

fn runs_every_box_of_a_patch_without_output<S: Bits>() {
    // No output channel: no sample to give, but time advances and every box runs, block by
    // block, as in the WebAssembly engine (decision 1's consequences, #12 step 11).
    let mut silent =
        Renderer::new(build::<S>(vec![node(1, "count~")], vec![]).expect("valid patch"));
    assert_eq!(silent.channels(), 0, "no output channel");
    let before = counted::<S>().load(Ordering::Relaxed);
    let ran = || {
        counted::<S>()
            .load(Ordering::Relaxed)
            .saturating_sub(before)
    };
    assert_eq!(silent.render(0), Ok(Vec::<S::Float>::new()), "zero frames");
    assert_eq!(ran(), 0, "no frame, no block");
    assert_eq!(silent.render(1), Ok(Vec::<S::Float>::new()), "one frame");
    assert_eq!(ran(), 1, "the first block, for its first frame");
    assert_eq!(
        silent.render(BLOCK_SIZE - 1),
        Ok(Vec::<S::Float>::new()),
        "the rest of it"
    );
    assert_eq!(ran(), 1, "within the first block");
    assert_eq!(
        silent.render(BLOCK_SIZE + 1),
        Ok(Vec::<S::Float>::new()),
        "on"
    );
    assert_eq!(ran(), 3, "a whole block and the first frame of the next");
    let mut none: [S::Float; 0] = [];
    assert_eq!(silent.render_into(&mut none), Ok(()), "no end");
    assert_eq!(ran(), 3, "nothing to write and no frame said: nothing runs");
    // The rest of a render of a known length, without output: its frames advance all the
    // same, the next block only once a frame of it is due.
    let mut lasting = Renderer::lasting(
        build::<S>(vec![node(1, "count~")], vec![]).expect("valid patch"),
        crate::OutputStage::<S, S::Float>::new(0),
        u64::try_from(BLOCK_SIZE + 1).expect("small"),
    )
    .expect("no channel");
    assert_eq!(
        lasting.render(1),
        Ok(Vec::<S::Float>::new()),
        "its first frame"
    );
    assert_eq!(ran(), 4, "its first block");
    assert_eq!(lasting.render_rest(), Vec::<S::Float>::new(), "its rest");
    assert_eq!(ran(), 5, "its second block, for its last frame");
    assert_eq!(
        lasting.render(1),
        Err(CoreError::PastTheEnd {
            length: u64::try_from(BLOCK_SIZE + 1).expect("small")
        }),
        "at its end"
    );
}

fn refuses_renders_too_long_for_memory<S: Bits>() {
    let mut renderer = Renderer::<_, _, S::Float>::new(
        build::<S>(
            vec![node(1, "ramp~"), node(2, "out~")],
            vec![wire(1, 0, 2, 0)],
        )
        .expect("valid patch"),
    );
    // Its two channels first: a render of a plan without output only advances, over every
    // frame asked, which these lengths would make endless.
    assert_eq!(renderer.channels(), 2, "out~'s two channels");
    // The count asked, whatever the width of the host running the tests.
    let asked = |frames: usize| u64::try_from(frames).expect("64 bits at most");
    assert_eq!(
        renderer.render(usize::MAX),
        Err(CoreError::RenderTooLong(asked(usize::MAX))),
        "frames times channels overflows"
    );
    assert_eq!(
        renderer.render(usize::MAX / 4),
        Err(CoreError::RenderTooLong(asked(usize::MAX / 4))),
        "fits the arithmetic, not the memory"
    );
    assert_eq!(
        renderer.render(2).expect("small render"),
        samples::<S>(&[0.0_f64, 0.0_f64, 1.0_f64, 0.0_f64]),
        "nothing was rendered by the refused calls"
    );
}

#[expect(
    clippy::arithmetic_side_effects,
    reason = "S is f32 or f64: IEEE 754 addition, which neither overflows nor panics"
)]
fn sums_cables_in_source_order_whatever_the_document_order<S: Bits>() {
    // Float addition is not associative: with these values, (1 + e) + e = 1 while
    // e + (e + 1) and (e + e) + 1 give the next float above 1. The sum must follow
    // the source ids (1, then 2, then 3) for every order of the cables. `e` is between a
    // quarter and half an ulp of 1, in the precision of the render: 3e-8 in binary32,
    // 3 · 2^-55 in binary64 (a binary32 parameter too).
    let tiny = match S::PRECISION {
        Precision::Binary64 => 8.326_673e-17_f32,
        Precision::Binary32 => 3.0e-8_f32,
    };
    let nodes = || {
        vec![
            with_param(node(1, "const~"), "value", 1.0),
            with_param(node(2, "const~"), "value", tiny),
            with_param(node(3, "const~"), "value", tiny),
            node(4, "mono~"),
        ]
    };
    let (one, small) = (of::<S>(1.0), of::<S>(f64::from(tiny)));
    // The reduction order (decision 28) of the terms 1, e, e: lane 0 (1) with lane 2 (e),
    // then lane 1 (e).
    let in_order = (one + small) + small;
    assert_eq!(in_order.bits(), one.bits(), "(1 + e) + e = 1");
    assert_ne!(
        in_order.bits(),
        ((small + small) + one).bits(),
        "the values do reveal the order"
    );
    let cables = [wire(1, 0, 4, 0), wire(2, 0, 4, 0), wire(3, 0, 4, 0)];
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let mut plan = build::<S>(nodes(), order.iter().map(|&i| cables[i].clone()).collect())
            .expect("valid patch");
        let out = run(&mut plan, 1);
        assert_eq!(
            out[0][0].bits(),
            in_order.bits(),
            "cables listed as {order:?}"
        );
    }
}

#[expect(
    clippy::arithmetic_side_effects,
    reason = "counts of boxes near the patch limits, 2^16, far from overflowing u32"
)]
fn accepts_patches_up_to_the_limits_only<S: Bits>() {
    /// The four cables joining both outlets of `from` to both inlets of `to`.
    fn all_ports(from: u32, to: u32) -> [Connection; 4] {
        [
            wire(from, 0, to, 0),
            wire(from, 0, to, 1),
            wire(from, 1, to, 0),
            wire(from, 1, to, 1),
        ]
    }
    let adders = |count: u32| -> Vec<Node> { (0..count).map(|id| node(id, "add~")).collect() };
    let max_nodes = u32::try_from(Patch::MAX_NODES).expect("fits u32");
    assert_eq!(
        Patch::new(adders(max_nodes + 1), vec![]).map(|_| ()),
        Err(CoreError::TooManyNodes(Patch::MAX_NODES + 1)),
        "one box too many"
    );
    let too_many = Patch::MAX_CONNECTIONS + 1;
    assert_eq!(
        Patch::new(vec![], vec![wire(1, 0, 2, 0); too_many]).map(|_| ()),
        Err(CoreError::TooManyConnections(too_many)),
        "one cable too many, refused before looking for repetitions"
    );

    // The largest patch: a chain of 65,535 add~ boxes joined port to port, an output
    // fed by the last one, and one shortcut: exactly 65,536 boxes and 262,144 cables.
    let last = max_nodes - 2;
    let mut nodes = adders(max_nodes - 1);
    nodes.push(node(u32::MAX, "out~"));
    let mut cables: Vec<Connection> = (0..last).flat_map(|id| all_ports(id, id + 1)).collect();
    cables.extend([
        wire(last, 0, u32::MAX, 0),
        wire(last, 0, u32::MAX, 1),
        wire(last, 1, u32::MAX, 0),
        wire(last, 1, u32::MAX, 1),
    ]);
    cables.extend(all_ports(0, 2));
    assert_eq!(cables.len(), Patch::MAX_CONNECTIONS, "exactly the limit");
    let patch = Patch::new(nodes, cables).expect("within the limits");
    let plan =
        Plan::<S, Virtual<S>>::build(&patch, &registry(), rate(), crate::ExecutionMode::Offline)
            .expect("valid plan");
    assert_eq!(
        plan.execution_order().count(),
        Patch::MAX_NODES,
        "every box"
    );
    assert_eq!(
        plan.execution_order().last(),
        Some(NodeId(u32::MAX)),
        "the output runs last"
    );
    assert_eq!(
        Renderer::<_, _, S::Float>::new(plan)
            .render(1)
            .map(|rendered| rendered.len()),
        Ok(2),
        "renders"
    );
}

fn rejects_repeated_cables<S: Bits>() {
    assert_eq!(
        build::<S>(
            vec![node(1, "ramp~"), node(2, "out~")],
            vec![wire(1, 0, 2, 0), wire(1, 0, 2, 1), wire(1, 0, 2, 0)]
        )
        .map(|_| ()),
        Err(CoreError::DuplicateConnection(wire(1, 0, 2, 0))),
        "the same cable twice"
    );
}

fn renders_into_a_buffer_continuing_like_render<S: Bits>() {
    let patch = || {
        Renderer::new(
            build::<S>(
                vec![
                    node(1, "ramp~"),
                    with_param(node(2, "const~"), "value", -1.0),
                    node(3, "out~"),
                ],
                vec![wire(1, 0, 3, 0), wire(2, 0, 3, 1)],
            )
            .expect("valid patch"),
        )
    };
    let mut whole = patch();
    let expected: Vec<S::Float> = whole.render(100).expect("small render");
    let mut parts = patch();
    let mut first = [of::<S>(7.0).raw(); 61];
    assert_eq!(parts.render_into(&mut first), Ok(()), "no end");
    assert_eq!(
        first[60],
        of::<S>(7.0).raw(),
        "the sample after the last whole frame is untouched"
    );
    let mut rest: Vec<S::Float> = parts.render(70).expect("small render");
    let mut actual = first[..60].to_vec();
    actual.append(&mut rest);
    assert_eq!(
        actual, expected,
        "30 frames into a buffer, then 70 rendered"
    );

    let mut silent =
        Renderer::new(build::<S>(vec![node(1, "ramp~")], vec![]).expect("valid patch"));
    let mut untouched = [of::<S>(7.0).raw(); 4];
    assert_eq!(silent.render_into(&mut untouched), Ok(()), "no end");
    assert_eq!(
        untouched,
        [of::<S>(7.0).raw(); 4],
        "no output: nothing written"
    );
}

/// The bit patterns of every sample of `blocks`.
fn block_bits<S: Bits>(blocks: &[Block<S>]) -> Vec<u64> {
    blocks
        .iter()
        .flatten()
        .map(|sample| sample.bits())
        .collect()
}

fn a_single_cable_passes_its_samples_bit_for_bit<S: Bits>() {
    // -0.0 through one cable into a box, then through one cable to the output: unchanged.
    // Summing onto silence would turn it into +0.0 (+0.0 + -0.0 = +0.0).
    let chain = || {
        build::<S>(
            vec![
                with_param(node(1, "const~"), "value", -0.0),
                node(2, "pass~"),
                node(3, "mono~"),
            ],
            vec![wire(1, 0, 2, 0), wire(2, 0, 3, 0)],
        )
        .expect("valid patch")
    };
    let negative_zero = bits_of::<S>(-0.0);
    assert_eq!(
        block_bits(&run(&mut chain(), 1)),
        vec![negative_zero; BLOCK_SIZE],
        "-0.0 at the inlet of pass~ and at the output, through process"
    );
    let rendered: Vec<u64> = Renderer::new(chain())
        .render(BLOCK_SIZE + 3)
        .expect("small render")
        .iter()
        .map(|sample| S::from_raw(*sample).bits())
        .collect();
    assert_eq!(
        rendered,
        vec![negative_zero; BLOCK_SIZE + 3],
        "and through render"
    );
}

fn several_cables_are_summed_starting_from_the_first<S: Bits>() {
    let sum = |first: f32, second: f32| {
        let mut plan = build::<S>(
            vec![
                with_param(node(1, "const~"), "value", first),
                with_param(node(2, "const~"), "value", second),
                node(3, "mono~"),
            ],
            vec![wire(1, 0, 3, 0), wire(2, 0, 3, 0)],
        )
        .expect("valid patch");
        block_bits(&run(&mut plan, 1))
    };
    assert_eq!(
        sum(-0.0, -0.0),
        vec![bits_of::<S>(-0.0); BLOCK_SIZE],
        "-0.0 + -0.0 = -0.0"
    );
    assert_eq!(sum(-0.0, 0.0), vec![0; BLOCK_SIZE], "-0.0 + +0.0 = +0.0");
}

fn several_output_boxes_are_summed_starting_from_the_first<S: Bits>() {
    // Two outputs, a mono one and a stereo one, each fed -0.0: channel 0 sums both
    // (-0.0 + -0.0), channel 1 comes from the stereo one alone; a third slot is silent.
    let mut plan = build::<S>(
        vec![
            with_param(node(1, "const~"), "value", -0.0),
            node(2, "mono~"),
            node(3, "out~"),
        ],
        vec![wire(1, 0, 2, 0), wire(1, 0, 3, 0), wire(1, 0, 3, 1)],
    )
    .expect("valid patch");
    let out = run(&mut plan, 3);
    assert_eq!(
        block_bits(&out[..2]),
        vec![bits_of::<S>(-0.0); 2 * BLOCK_SIZE],
        "both channels keep -0.0"
    );
    assert_eq!(block_bits(&out[2..]), vec![0; BLOCK_SIZE], "+0.0 beyond");
    // A stereo output fed on its second inlet only: its first channel is silence, +0.0.
    let mut half = build::<S>(
        vec![
            with_param(node(1, "const~"), "value", -0.0),
            node(2, "out~"),
        ],
        vec![wire(1, 0, 2, 1)],
    )
    .expect("valid patch");
    assert_eq!(
        block_bits(&run(&mut half, 2)),
        [vec![0; BLOCK_SIZE], vec![bits_of::<S>(-0.0); BLOCK_SIZE]].concat(),
        "an unconnected inlet is +0.0, a connected one is passed as is"
    );
}

#[expect(
    clippy::arithmetic_side_effects,
    reason = "S is f32 or f64: IEEE 754 addition, which neither overflows nor panics"
)]
fn sums_output_boxes_in_box_id_order_whatever_the_execution_order<S: Bits>() {
    // Output boxes 1, 2 and 3 fed by constants 9 (e), 4 (1) and 5 (e): they run in the
    // order 2, 3, 1 (each after its source, the smallest ready id first), but a channel sums
    // them by box id, like buses: terms e, 1, e, so (e + e) + 1 in the reduction order, the
    // float just above 1, where the execution order's (1 + e) + e is 1. `e` is between a
    // quarter and half an ulp of 1, in the precision of the render.
    let tiny = match S::PRECISION {
        Precision::Binary64 => 8.326_673e-17_f32,
        Precision::Binary32 => 3.0e-8_f32,
    };
    let mut plan = build::<S>(
        vec![
            node(1, "mono~"),
            node(2, "mono~"),
            node(3, "mono~"),
            with_param(node(4, "const~"), "value", 1.0),
            with_param(node(5, "const~"), "value", tiny),
            with_param(node(9, "const~"), "value", tiny),
        ],
        vec![wire(9, 0, 1, 0), wire(4, 0, 2, 0), wire(5, 0, 3, 0)],
    )
    .expect("valid patch");
    assert_eq!(
        plan.execution_order().collect::<Vec<_>>(),
        [4, 2, 5, 3, 9, 1].map(NodeId),
        "the outputs run in the order 2, 3, 1"
    );
    let (one, small) = (of::<S>(1.0), of::<S>(f64::from(tiny)));
    let by_id = (small + small) + one;
    assert_ne!(
        by_id.bits(),
        ((one + small) + small).bits(),
        "the values reveal the order"
    );
    assert_eq!(run(&mut plan, 1)[0][0].bits(), by_id.bits(), "by box id");
}

fn delivers_a_binary64_render_rounded_to_binary32<S: Bits>()
where
    f32: Delivered<S>,
{
    // 0.1 in binary64, given to a host that takes binary32: rounded once, correctly; a
    // binary32 render given as binary32 is the same samples.
    let mut renderer = Renderer::new(
        build::<S>(
            vec![
                with_param(node(1, "const~"), "value", 0.1),
                node(2, "mono~"),
            ],
            vec![wire(1, 0, 2, 0)],
        )
        .expect("valid patch"),
    );
    let delivered: Vec<f32> = renderer.render(3).expect("small render");
    let mut more = [0.0_f32; 2];
    assert_eq!(renderer.render_into(&mut more), Ok(()), "no end");
    let expected = 0.1_f32.to_bits();
    assert!(
        delivered
            .iter()
            .chain(&more)
            .all(|sample| sample.to_bits() == expected),
        "{delivered:?} {more:?}"
    );
}

fn flushes_the_subnormals_of_sums_at_delivery<S: Bits>()
where
    f32: Delivered<S>,
{
    // The plan's sums do not flush, delivery does (decision 11): ±1.5 · 2^-126 and ∓2^-126,
    // both normal, sum exactly to ±2^-127, a binary32 subnormal, summed into one inlet or
    // onto one channel from two output boxes. Given as binary32, in both precisions, it is
    // a zero of its sign; a binary64 render given as binary64 keeps it, a normal binary64
    // value (bits 0x3800_0000_0000_0000), which shows the sum itself was not flushed.
    for (high, low, zero, wide) in [
        (
            0x00c0_0000_u32,
            0x8080_0000_u32,
            0_u32,
            0x3800_0000_0000_0000_u64,
        ),
        (0x80c0_0000, 0x0080_0000, 0x8000_0000, 0xb800_0000_0000_0000),
    ] {
        let consts = || {
            vec![
                with_param(node(1, "const~"), "value", f32::from_bits(high)),
                with_param(node(2, "const~"), "value", f32::from_bits(low)),
            ]
        };
        let into_one_inlet = || {
            build::<S>(
                [consts(), vec![node(3, "mono~")]].concat(),
                vec![wire(1, 0, 3, 0), wire(2, 0, 3, 0)],
            )
            .expect("valid patch")
        };
        let onto_one_channel = || {
            build::<S>(
                [consts(), vec![node(3, "mono~"), node(4, "mono~")]].concat(),
                vec![wire(1, 0, 3, 0), wire(2, 0, 4, 0)],
            )
            .expect("valid patch")
        };
        for (plan, place) in [
            (into_one_inlet(), "into one inlet"),
            (onto_one_channel(), "onto one channel"),
        ] {
            let delivered: Vec<f32> = Renderer::new(plan).render(2).expect("small render");
            assert_eq!(
                delivered
                    .iter()
                    .map(|sample| sample.to_bits())
                    .collect::<Vec<_>>(),
                [zero; 2],
                "{high:#x} + {low:#x} summed {place}, given as binary32"
            );
        }
        for (plan, place) in [
            (into_one_inlet(), "into one inlet"),
            (onto_one_channel(), "onto one channel"),
        ] {
            let own: Vec<S::Float> = Renderer::new(plan).render(2).expect("small render");
            let bits: Vec<u64> = own
                .into_iter()
                .map(|float| S::from_raw(float).bits())
                .collect();
            let expected = match S::PRECISION {
                Precision::Binary64 => wide,
                Precision::Binary32 => u64::from(zero),
            };
            assert_eq!(
                bits, [expected; 2],
                "{high:#x} + {low:#x} summed {place}, given in its own precision"
            );
        }
    }
}

fn flushes_in_place_only_the_channels_that_are_sums<S: Bits>() {
    // Channel 0 sums two cables into one inlet, channel 1 reads one cable: given blocks
    // holding the smallest negative subnormal of the precision, only channel 0 becomes -0;
    // channel 1 and a block beyond the plan's channels are left as they are.
    let plan = build::<S>(
        vec![
            with_param(node(1, "const~"), "value", 0.5),
            with_param(node(2, "const~"), "value", 0.25),
            node(3, "out~"),
        ],
        vec![wire(1, 0, 3, 0), wire(2, 0, 3, 0), wire(1, 0, 3, 1)],
    )
    .expect("valid patch");
    let (subnormal, zero) = match S::PRECISION {
        Precision::Binary64 => (0x8000_0000_0000_0001_u64, 0x8000_0000_0000_0000_u64),
        Precision::Binary32 => (0x8000_0001, 0x8000_0000),
    };
    let smallest = match S::PRECISION {
        Precision::Binary64 => f64::from_bits(subnormal),
        Precision::Binary32 => f64::from(f32::from_bits(0x8000_0001)),
    };
    let mut out = vec![[of::<S>(smallest); BLOCK_SIZE]; 3];
    plan.flush_sums(&mut out);
    let bits: Vec<Vec<u64>> = out
        .iter()
        .map(|block| block.iter().map(|sample| sample.bits()).collect())
        .collect();
    assert_eq!(
        bits,
        [
            vec![zero; BLOCK_SIZE],
            vec![subnormal; BLOCK_SIZE],
            vec![subnormal; BLOCK_SIZE]
        ],
        "only the sum flushed"
    );
}

fn decides_which_channels_are_sums_when_built<S: Bits>() {
    // A channel is a sum when it reads several output boxes or one inlet fed by several
    // cables; one cable, an unconnected inlet (silence) and a channel beyond the plan's are
    // not.
    let sums = |nodes: Vec<Node>, wires: Vec<Connection>| {
        let plan = build::<S>(nodes, wires).expect("valid patch");
        (0..4)
            .map(|channel| plan.channel_is_sum(channel))
            .collect::<Vec<_>>()
    };
    let one = || with_param(node(1, "const~"), "value", 0.5);
    let two = || with_param(node(2, "const~"), "value", 0.25);
    assert_eq!(
        sums(vec![one(), node(3, "out~")], vec![wire(1, 0, 3, 0)]),
        [false; 4],
        "one cable into the left inlet, the right one unconnected"
    );
    assert_eq!(
        sums(
            vec![one(), two(), node(3, "out~")],
            vec![wire(1, 0, 3, 0), wire(2, 0, 3, 0), wire(2, 0, 3, 1)]
        ),
        [true, false, false, false],
        "two cables into the left inlet, one into the right"
    );
    assert_eq!(
        sums(
            vec![one(), node(3, "out~"), node(4, "mono~")],
            vec![wire(1, 0, 3, 1)]
        ),
        [true, false, false, false],
        "two output boxes on the left channel, even unconnected; one on the right"
    );
    assert_eq!(sums(vec![one()], vec![]), [false; 4], "no channel");
}

/// Outputs `a × a - 1` through the math layer's `mul_then_add`, with `a` chosen per
/// precision where one rounding and two differ (`1 + 2^-27`, `1 + 2^-12`): what the
/// arithmetic mode of the build makes of a box's product then sum.
#[derive(Debug)]
struct ProductThenSum;
impl<S: Sample, const N: usize> Object<S, N> for ProductThenSum {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        let near_one = match S::PRECISION {
            Precision::Binary64 => of::<S>(f64::from_bits(0x3ff0_0000_0200_0000)),
            Precision::Binary32 => of::<S>(f64::from(f32::from_bits(0x3f80_0800))),
        };
        output_all(outputs, near_one.mul_then_add(near_one, of::<S>(-1.0)));
    }
}
impl Create<0> for ProductThenSum {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
    }
}

/// Fills every output with `value`.
fn output_all<S: Sample, const N: usize>(outputs: &mut [Block<S, N>], value: S) {
    for output in outputs {
        output.fill(value);
    }
}

/// The bits of `a × a - 1` in each precision, product and sum rounded apart (the strict
/// mode): 2^-26 in binary64, 2^-11 in binary32, worked out in `math_tests.rs`.
#[cfg(not(poyetik_math = "fused"))]
const PRODUCT_THEN_SUM: [u64; 2] = [0x3e50_0000_0000_0000, 0x3a00_0000];

/// The same with one rounding, in xtask's fused test build: 2^-26 + 2^-54, 2^-11 + 2^-24.
#[cfg(poyetik_math = "fused")]
const PRODUCT_THEN_SUM: [u64; 2] = [0x3e50_0000_0100_0000, 0x3a00_0400];

fn renders_a_product_then_a_sum_in_the_mode_of_the_build<S: Bits>() {
    // The positive control of the arithmetic mode: a box's `mul_then_add`, rendered through
    // a plan, gives what the mode of the build says, and only that function changes it.
    const PRODUCT: ObjectSpec = ObjectSpec::new::<ProductThenSum, 0>(
        "product~",
        "a product then a sum",
        &[],
        &[SIGNAL],
        &[],
        AlgorithmVersion::FIRST,
    );
    let patch = Patch::new(
        vec![node(1, "product~"), node(2, "mono~")],
        vec![wire(1, 0, 2, 0)],
    )
    .expect("valid patch");
    let plan = Plan::<S, Virtual<S>>::build(
        &patch,
        &[Spec::new(PRODUCT), Spec::new(MONO_OUT)],
        rate(),
        crate::ExecutionMode::Offline,
    )
    .expect("valid plan");
    let rendered: Vec<u64> = Renderer::new(plan)
        .render(3)
        .expect("small render")
        .iter()
        .map(|sample| S::from_raw(*sample).bits())
        .collect();
    let index = match S::PRECISION {
        Precision::Binary64 => 0,
        Precision::Binary32 => 1,
    };
    assert_eq!(
        rendered,
        vec![PRODUCT_THEN_SUM[index]; 3],
        "{:?}",
        S::PRECISION
    );
}

#[expect(
    clippy::arithmetic_side_effects,
    reason = "S is f32 or f64: IEEE 754 addition, which neither overflows nor panics"
)]
fn sums_three_cables_and_three_outputs_in_the_reduction_order<S: Bits>() {
    // 1, -1 and 2^-60: the reduction order (decision 28) adds the third term to the first,
    // (1 + 2^-60) + -1 = +0, where the sequential sum (1 + -1) + 2^-60 keeps 2^-60.
    let values = [1.0_f32, -1.0, 8.673_617e-19];
    let consts = || {
        (1_u32..=3)
            .zip(values)
            .map(|(id, value)| with_param(node(id, "const~"), "value", value))
            .collect::<Vec<Node>>()
    };
    let mut cables = build::<S>(
        [consts(), vec![node(4, "mono~")]].concat(),
        vec![wire(1, 0, 4, 0), wire(2, 0, 4, 0), wire(3, 0, 4, 0)],
    )
    .expect("valid patch");
    assert_eq!(
        block_bits(&run(&mut cables, 1)),
        vec![0; BLOCK_SIZE],
        "three cables into one inlet"
    );
    // Three output boxes on one channel, run in the order of their ids (4, 5, 6), each fed
    // by one constant: the same three terms.
    let mut outputs = build::<S>(
        [
            consts(),
            vec![node(4, "mono~"), node(5, "mono~"), node(6, "mono~")],
        ]
        .concat(),
        vec![wire(1, 0, 4, 0), wire(2, 0, 5, 0), wire(3, 0, 6, 0)],
    )
    .expect("valid patch");
    assert_eq!(
        block_bits(&run(&mut outputs, 1)),
        vec![0; BLOCK_SIZE],
        "three output boxes on one channel"
    );
    let tiny = of::<S>(f64::from(values[2]));
    let sequential = (of::<S>(1.0) + of::<S>(-1.0)) + tiny;
    assert_eq!(
        sequential.bits(),
        tiny.bits(),
        "the values reveal the order: the sequential sum differs"
    );
}

fn sums_seventeen_cables_and_seventeen_outputs_in_the_reduction_order<S: Bits>() {
    // Terms 0, 8 and 16 are 1, -1 and 2^-60, the others 0: term 16 joins lane 0 before the
    // tree, (1 + 2^-60) + -1 = +0, where a sequential sum (or 32 lanes) keeps 2^-60.
    let value = |index: u32| match index {
        0 => 1.0_f32,
        8 => -1.0,
        16 => 8.673_617e-19,
        _ => 0.0,
    };
    let consts = || {
        (0_u32..17)
            .map(|index| {
                with_param(
                    node(index.saturating_add(1), "const~"),
                    "value",
                    value(index),
                )
            })
            .collect::<Vec<Node>>()
    };
    let mut cables = build::<S>(
        [consts(), vec![node(18, "mono~")]].concat(),
        (1_u32..=17).map(|id| wire(id, 0, 18, 0)).collect(),
    )
    .expect("valid patch");
    assert_eq!(
        block_bits(&run(&mut cables, 1)),
        vec![0; BLOCK_SIZE],
        "seventeen cables into one inlet"
    );
    let mut outputs = build::<S>(
        [
            consts(),
            (18_u32..=34).map(|id| node(id, "mono~")).collect(),
        ]
        .concat(),
        (1_u32..=17)
            .map(|id| wire(id, 0, id.saturating_add(17), 0))
            .collect(),
    )
    .expect("valid patch");
    assert_eq!(
        block_bits(&run(&mut outputs, 1)),
        vec![0; BLOCK_SIZE],
        "seventeen output boxes on one channel"
    );
}

/// The plan decides when it is built how each inlet and each output channel is fed: no
/// source leaves it silent (no feed), one source is a copy (the reduction order of one term,
/// bit for bit), two are a pair added frame by frame (the order of two terms, without
/// lanes), three or more go through the sum of decision 28. The choice is the plan's
/// structure, read here, not a branch taken while processing.
fn decides_how_each_block_is_fed_when_built<S: Bits>() {
    // Seventeen const~ (ids 1 to 17, bus slots 0 to 16), then out~ 20, out~ 21 and mono~ 22
    // (instances 17, 18 and 19).
    let consts: Vec<Node> = (1..=17).map(|id| node(id, "const~")).collect();
    let plan = build::<S>(
        [
            consts.clone(),
            vec![node(20, "out~"), node(21, "out~"), node(22, "mono~")],
        ]
        .concat(),
        [
            vec![
                wire(1, 0, 20, 0),
                wire(1, 0, 20, 1),
                wire(2, 0, 20, 1),
                wire(1, 0, 21, 0),
                wire(2, 0, 21, 0),
                wire(3, 0, 21, 0),
            ],
            (1..=17).map(|id| wire(id, 0, 21, 1)).collect(),
        ]
        .concat(),
    )
    .expect("valid patch");
    let feeds: Vec<Vec<(usize, String)>> = plan
        .instances
        .iter()
        .map(|instance| {
            instance
                .feeds
                .iter()
                .map(|(inlet, feed)| (*inlet, shape(feed)))
                .collect()
        })
        .collect();
    let fed = |inlet: usize, text: &str| (inlet, String::from(text));
    assert_eq!(
        feeds,
        [
            vec![vec![]; 17],
            vec![
                vec![fed(0, "copy 0"), fed(1, "pair 0 1")],
                vec![
                    fed(0, "sum [0, 1, 2]"),
                    fed(
                        1,
                        "sum [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]"
                    ),
                ],
                vec![],
            ],
        ]
        .concat(),
        "out~ 20 copies one cable and adds two; out~ 21 sums three and seventeen; mono~ is \
         unconnected"
    );
    assert_eq!(
        plan.channel_feeds.iter().map(shape).collect::<Vec<_>>(),
        ["sum [(17, 0), (18, 0), (19, 0)]", "pair (17, 1) (18, 1)"],
        "channel 0 sums out~ 20, out~ 21 and mono~; channel 1 adds the two out~"
    );
    let single = build::<S>(
        vec![node(1, "const~"), node(2, "out~")],
        vec![wire(1, 0, 2, 0)],
    )
    .expect("valid patch");
    assert_eq!(
        single.channel_feeds.iter().map(shape).collect::<Vec<_>>(),
        ["copy (1, 0)", "copy (1, 1)"],
        "one output box: each channel copies its inlet"
    );
    assert_eq!(
        build::<S>(consts, vec![])
            .expect("valid patch")
            .channel_feeds
            .len(),
        0,
        "no output box, no channel"
    );
}

/// A sum of three or more reads a source it cannot find as silence in its place, so the
/// later terms keep their lanes: a plan built wrong would give the sum with a +0 term, the
/// result of the same patch with that cable silent, never a sum renumbered onto other lanes.
/// The read below finds no second source, a case a plan's build never makes.
fn a_sum_reads_a_missing_source_as_silence_in_its_place<S: Bits>() {
    // 2^60, the missing source, fourteen ones, -2^60: the seventeenth term joins the first
    // in lane 0, where they cancel, only if every term keeps its place.
    let big = 1_073_741_824.0_f64 * 1_073_741_824.0_f64;
    let values: Vec<f64> = [vec![big, 5.0_f64], vec![1.0_f64; 14], vec![-big]].concat();
    let blocks: Vec<Block<S>> = values.iter().map(|&value| block::<S>(value)).collect();
    let mut out = block::<S>(99.0);
    let mut lanes = crate::math::Lanes::new();
    Feed::Several((0..values.len()).collect()).write(&mut out, &mut lanes, |source| {
        if source == 1 {
            None
        } else {
            blocks.get(source)
        }
    });
    let in_place: S = crate::ordered_sum(
        values
            .iter()
            .enumerate()
            .map(|(index, &value)| of::<S>(if index == 1 { 0.0_f64 } else { value })),
    );
    let renumbered: S = crate::ordered_sum(
        values
            .iter()
            .enumerate()
            .filter(|&(index, _)| index != 1)
            .map(|(_, &value)| of::<S>(value)),
    );
    assert_ne!(
        in_place.bits(),
        renumbered.bits(),
        "the values tell a kept place from a renumbering"
    );
    assert_eq!(
        block_bits(&[out]),
        vec![in_place.bits(); BLOCK_SIZE],
        "the missing source is silence in its place"
    );
}

/// How `feed` is fed, in words: `copy <source>`, `pair <source> <source>` or
/// `sum [<sources>]`.
fn shape<K: core::fmt::Debug>(feed: &Feed<K>) -> String {
    match feed {
        Feed::Single(source) => alloc::format!("copy {source:?}"),
        Feed::Two(first, second) => alloc::format!("pair {first:?} {second:?}"),
        Feed::Several(sources) => alloc::format!("sum {sources:?}"),
    }
}

in_both_precisions!(
    routes_a_box_to_the_output,
    uses_parameter_defaults,
    sums_cables_into_an_inlet_and_fans_out,
    chains_boxes_and_reads_every_outlet,
    orders_independent_nodes_by_id,
    keeps_box_state_across_blocks,
    passes_the_sample_rate_to_boxes,
    sums_several_outputs_and_uses_the_widest_channel_count,
    adapts_to_the_output_slice_length,
    has_no_channel_without_an_output_box,
    rejects_duplicate_nodes,
    rejects_unknown_boxes_and_parameters,
    rejects_out_of_range_parameters,
    treats_subnormal_parameters_as_zero,
    keeps_binary64_parameters_exactly,
    rejects_invalid_connections,
    rejects_cycles,
    renders_interleaved_frames_offline,
    renders_through_a_limited_stage_delayed_by_its_latency,
    refuses_a_stage_of_another_channel_count_or_already_used,
    replaces_and_reports_non_finite_samples_before_delivery,
    renders_nothing_for_zero_frames_or_channels,
    runs_every_box_of_a_patch_without_output,
    runs_offline_only_boxes_in_every_mode_but_live,
    renders_in_the_largest_engine_block,
    refuses_box_types_of_their_virtual_table_outside_the_engine_blocks,
    refuses_renders_too_long_for_memory,
    sums_cables_in_source_order_whatever_the_document_order,
    accepts_patches_up_to_the_limits_only,
    rejects_repeated_cables,
    renders_into_a_buffer_continuing_like_render,
    a_single_cable_passes_its_samples_bit_for_bit,
    several_cables_are_summed_starting_from_the_first,
    several_output_boxes_are_summed_starting_from_the_first,
    sums_output_boxes_in_box_id_order_whatever_the_execution_order,
    delivers_a_binary64_render_rounded_to_binary32,
    flushes_the_subnormals_of_sums_at_delivery,
    decides_which_channels_are_sums_when_built,
    flushes_in_place_only_the_channels_that_are_sums,
    renders_a_product_then_a_sum_in_the_mode_of_the_build,
    sums_three_cables_and_three_outputs_in_the_reduction_order,
    sums_seventeen_cables_and_seventeen_outputs_in_the_reduction_order,
    decides_how_each_block_is_fed_when_built,
    a_sum_reads_a_missing_source_as_silence_in_its_place,
);

/// An instance type that creates every box type but `const~`: as one is in a build that does
/// not hold the plan's engine block for a box type it creates through its virtual table.
#[derive(Debug)]
struct Unbuilt;
impl<S: Sample> Object<S> for Unbuilt {
    fn process(&mut self, _inputs: &[Block<S>], _outputs: &mut [Block<S>]) {}
}
impl<S: Sample> BoxInstance<S> for Unbuilt {
    fn receive(&mut self, values: &crate::ParamValues) -> bool {
        values.params().is_empty()
    }

    fn run_driven(
        &mut self,
        _inputs: &[Block<S>],
        _outputs: &mut [Block<S>],
        values: &crate::DrivenValues,
    ) -> bool {
        values.spec().params().is_empty()
    }
}
impl<S: Sample> crate::Dispatch<S> for Unbuilt {
    fn create(_rate: SampleRate, values: &crate::ParamValues) -> Option<Self> {
        (values.spec().name() != "const~").then_some(Self)
    }
}

#[test]
fn refuses_a_box_its_instance_type_cannot_create() {
    // The first box in execution order is named, with its box type and the engine block.
    let patch = Patch::new(vec![node(3, "const~"), node(1, "const~")], vec![]).expect("valid");
    assert_eq!(
        Plan::<Binary64, Unbuilt>::build(
            &patch,
            &registry(),
            rate(),
            crate::ExecutionMode::Offline
        )
        .map(|_| ()),
        Err(CoreError::Unbuilt {
            node: NodeId(1),
            kind: String::from("const~"),
            frames: BLOCK_SIZE,
        }),
        "no plan"
    );
    // The box types it creates make a plan, which runs.
    let mut created = Plan::<Binary64, Unbuilt>::build(
        &Patch::new(vec![node(1, "mono~")], vec![]).expect("valid"),
        &registry(),
        rate(),
        crate::ExecutionMode::Offline,
    )
    .expect("a plan of a box type it creates");
    let mut out = [[Binary64::ZERO; BLOCK_SIZE]];
    created.process(&mut out);
    assert_eq!(
        out,
        [[Binary64::ZERO; BLOCK_SIZE]],
        "silence from no source"
    );
}

fn runs_offline_only_boxes_in_every_mode_but_live<S: Bits>() {
    // An offline-only box into the output: offline and in the build, the same bits; a live
    // plan is refused, naming the box (decision 20).
    let patch = Patch::new(
        vec![node(1, "heavy~"), node(2, "mono~")],
        vec![wire(1, 0, 2, 0)],
    )
    .expect("valid patch");
    let render = |mode: crate::ExecutionMode| {
        Plan::<S, Virtual<S>>::build(&patch, &registry(), rate(), mode).map(|plan| {
            Renderer::new(plan)
                .render(3)
                .expect("small render")
                .into_iter()
                .map(|sample| S::from_raw(sample).bits())
                .collect::<Vec<_>>()
        })
    };
    let half = of::<S>(0.5).bits();
    assert_eq!(
        render(crate::ExecutionMode::Offline),
        Ok(vec![half; 3]),
        "offline"
    );
    assert_eq!(
        render(crate::ExecutionMode::Build),
        Ok(vec![half; 3]),
        "build"
    );
    assert_eq!(
        render(crate::ExecutionMode::Live),
        Err(CoreError::OfflineOnly {
            node: NodeId(1),
            kind: String::from("heavy~"),
        }),
        "live"
    );
    // A live-capable patch renders the same bits in every mode.
    let live_capable = Patch::new(
        vec![node(1, "ramp~"), node(2, "mono~")],
        vec![wire(1, 0, 2, 0)],
    )
    .expect("valid patch");
    let modes = [
        crate::ExecutionMode::Live,
        crate::ExecutionMode::Offline,
        crate::ExecutionMode::Build,
    ]
    .map(|mode| {
        Renderer::new(
            Plan::<S, Virtual<S>>::build(&live_capable, &registry(), rate(), mode)
                .expect("a live-capable plan"),
        )
        .render(100)
        .expect("small render")
        .into_iter()
        .map(|sample| S::from_raw(sample).bits())
        .collect::<Vec<_>>()
    });
    let [live, offline, build] = &modes;
    assert_eq!(live, offline, "live and offline");
    assert_eq!(build, offline, "build and offline");
}

/// Creates the box types `ramp~` and `mono~` of these tests directly, in blocks of any size,
/// as `audio_boxes::BuiltIn` creates the engine's own: through their virtual table, a box type
/// exists only at the engine blocks a build holds.
#[derive(Debug)]
struct Direct<S: Sample, const N: usize>(Box<dyn BoxInstance<S, N>>);
impl<S: Sample, const N: usize> Object<S, N> for Direct<S, N> {
    fn process(&mut self, inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        self.0.process(inputs, outputs);
    }
}
impl<S: Sample, const N: usize> BoxInstance<S, N> for Direct<S, N> {
    fn receive(&mut self, values: &crate::ParamValues) -> bool {
        self.0.receive(values)
    }

    fn run_driven(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &crate::DrivenValues<N>,
    ) -> bool {
        self.0.run_driven(inputs, outputs, values)
    }
}
impl<S: Sample, const N: usize> crate::Dispatch<S, N> for Direct<S, N> {
    fn create(rate: SampleRate, values: &crate::ParamValues) -> Option<Self> {
        let spec = values.spec();
        Some(Self(match spec.name() {
            "ramp~" => Box::new(Typed::<_, 0>::new(
                spec,
                Ramp::create::<S, N>(rate, Values([])),
            )),
            "huge-at~" => Box::new(Typed::<_, 0>::new(
                spec,
                HugeAt::create::<S, N>(rate, Values([])),
            )),
            _ => Box::new(Typed::<_, 0>::new(
                spec,
                Out::create::<S, N>(rate, Values([])),
            )),
        }))
    }
}

fn renders_in_the_largest_engine_block<S: Bits>() {
    // Blocks of `MAX_ENGINE_BLOCK` frames (8 MiB in binary64), a box's copied to the output by
    // its single cable: never through the stack, so that a debug build renders them on a test
    // thread's 2 MiB. One frame past the first block, so that the second block is computed.
    const LARGEST: usize = crate::MAX_ENGINE_BLOCK;
    let patch = Patch::new(
        vec![node(1, "ramp~"), node(2, "mono~")],
        vec![wire(1, 0, 2, 0)],
    )
    .expect("valid patch");
    let samples = Renderer::new(
        Plan::<S, Direct<S, LARGEST>, LARGEST>::build(
            &patch,
            &registry(),
            rate(),
            crate::ExecutionMode::Offline,
        )
        .expect("a plan"),
    )
    .render(LARGEST.saturating_add(1))
    .expect("a render of two blocks");
    assert_eq!(samples.len(), LARGEST.saturating_add(1), "one channel");
    let mut expected = 0.0_f64;
    for (frame, sample) in samples.into_iter().enumerate() {
        assert_eq!(
            S::from_raw(sample).bits(),
            of::<S>(expected).bits(),
            "the ramp at frame {frame}"
        );
        expected += 1.0_f64;
    }
}

/// A plan of `const~` into `mono~` in blocks of `N` frames, every box through its virtual
/// table: the error [`Plan::build`] gives, if any.
fn virtual_plan_at<S: Sample, const N: usize>() -> Option<CoreError> {
    let patch = Patch::new(
        vec![node(1, "const~"), node(2, "mono~")],
        vec![wire(1, 0, 2, 0)],
    )
    .expect("valid patch");
    Plan::<S, Box<dyn BoxInstance<S, N>>, N>::build(
        &patch,
        &registry(),
        rate(),
        crate::ExecutionMode::Offline,
    )
    .err()
}

fn refuses_box_types_of_their_virtual_table_outside_the_engine_blocks<S: Bits>() {
    // A box type created through its virtual table exists only at the engine blocks of
    // `ENGINE_BLOCKS` (those a build holds): at 1 and 441 frames, the first box is refused.
    let unbuilt = |frames: usize| {
        Some(CoreError::Unbuilt {
            node: NodeId(1),
            kind: String::from("const~"),
            frames,
        })
    };
    assert_eq!(virtual_plan_at::<S, 1>(), unbuilt(1), "at 1 frame");
    assert_eq!(virtual_plan_at::<S, 441>(), unbuilt(441), "at 441 frames");
    // At each size of the list, a test build (naming none) holds it.
    assert_eq!(virtual_plan_at::<S, 16>(), None, "at 16 frames");
    assert_eq!(virtual_plan_at::<S, 32>(), None, "at 32 frames");
    assert_eq!(virtual_plan_at::<S, 64>(), None, "at 64 frames");
    assert_eq!(virtual_plan_at::<S, 128>(), None, "at 128 frames");
    assert_eq!(virtual_plan_at::<S, 256>(), None, "at 256 frames");
    assert_eq!(virtual_plan_at::<S, 512>(), None, "at 512 frames");
    assert_eq!(virtual_plan_at::<S, 1024>(), None, "at 1024 frames");
    assert_eq!(
        crate::ENGINE_BLOCKS,
        [16, 32, 64, 128, 256, 512, 1024],
        "every size of the list, built above"
    );
}

#[test]
fn holds_the_ceiling_from_the_first_block_given_as_binary32() {
    // A binary64 render given as binary32 at -0.1 dBTP: the format given is the stream's,
    // so the limiter's ceiling is rounded in binary32 from the first block. (A renderer
    // that gave 640 frames as binary64 first, its ceiling rounded in binary32 from the
    // switch only, then gave 31 samples above the ceiling, within a latency.)
    // 10^(-0.1/20), the nearest binary64: its nearest binary32 lies above it.
    let ceiling = 0.988_553_094_656_938_9_f64;
    let plan = build::<Binary64>(
        vec![
            with_param(node(1, "const~"), "value", 4.0),
            node(2, "mono~"),
        ],
        vec![wire(1, 0, 2, 0)],
    )
    .expect("valid patch");
    let settings = crate::LimiterSettings::new(
        Binary64::new(-0.1_f64),
        Binary64::new(1.5_f64),
        Binary64::new(100.0_f64),
        Binary64::new(0.5_f64),
    )
    .expect("settings");
    let limiter = crate::TruePeakLimiter::new(
        rate(),
        1,
        Binary64::new(1.5_f64),
        crate::Detector::Precise,
        settings,
        crate::LimiterMode::Protected,
    )
    .expect("a limiter");
    let mut renderer =
        Renderer::with_stage(plan, crate::OutputStage::limited(limiter)).expect("one channel");
    let given: Vec<f32> = renderer.render(6_400).expect("small render");
    let above = given
        .iter()
        .filter(|sample| f64::from(**sample) > ceiling)
        .count();
    assert_eq!(above, 0, "samples above the ceiling");
}

fn refuses_to_render_past_its_length<S: Bits>() {
    // NaNs at frames 1, 2 and 3 of every block: a render of 10 frames reports those of its
    // first block, and refuses frames past its tenth, which would go unreported. (A stage
    // reporting until 10, rendered 128 frames, gave the NaNs of the second block silently.)
    let plan = || {
        build::<S>(
            vec![node(1, "nonfinite~"), node(2, "mono~")],
            vec![wire(1, 0, 2, 0)],
        )
        .expect("valid patch")
    };
    let lasting = |frames| {
        Renderer::lasting(plan(), crate::OutputStage::<S, S::Float>::new(1), frames)
            .expect("one channel")
    };
    let mut whole = lasting(10);
    assert_eq!(
        whole.render(11).map(|samples| samples.len()),
        Err(CoreError::PastTheEnd { length: 10 }),
        "11 frames of 10"
    );
    assert_eq!(
        whole.render(10).map(|samples| samples.len()),
        Ok(10),
        "the refusal rendered nothing"
    );
    assert_eq!(whole.replaced().count(), 3, "the first block's three");
    assert_eq!(
        whole.render(1).map(|samples| samples.len()),
        Err(CoreError::PastTheEnd { length: 10 }),
        "one frame past the end"
    );
    assert_eq!(
        whole.render(0).map(|samples| samples.len()),
        Ok(0),
        "no frame, at the end"
    );
    // In parts, through `render_into` too.
    let zero = <S::Float as Delivered<S>>::deliver(S::ZERO);
    let bits = |samples: &[S::Float]| {
        samples
            .iter()
            .map(|sample| S::from_raw(*sample).bits())
            .collect::<Vec<_>>()
    };
    let mut parts = lasting(10);
    let mut seven = [zero; 7];
    assert_eq!(parts.render_into(&mut seven), Ok(()), "7 of 10");
    let mut four = [zero; 4];
    assert_eq!(
        parts.render_into(&mut four),
        Err(CoreError::PastTheEnd { length: 10 }),
        "7 and 4 of 10"
    );
    let mut three = [zero; 3];
    assert_eq!(parts.render_into(&mut three), Ok(()), "7 and 3 of 10");
    assert_eq!(
        bits(&[seven.as_slice(), three.as_slice()].concat()),
        bits(&lasting(10).render(10).expect("a render of its length")),
        "the refused part rendered nothing"
    );
    // Its rest, whatever it rendered first: the same samples, then nothing more.
    let mut rest = lasting(10);
    let first = rest.render(3).expect("3 of 10");
    let last = rest.render_rest();
    assert_eq!(last.len(), 7, "the 7 left");
    assert_eq!(
        bits(&[first.as_slice(), last.as_slice()].concat()),
        bits(&lasting(10).render(10).expect("a render of its length")),
        "continues where it stopped"
    );
    assert_eq!(rest.replaced().count(), 3, "the first block's three");
    assert!(rest.render_rest().is_empty(), "nothing left");
    assert_eq!(
        rest.render(1).map(|samples| samples.len()),
        Err(CoreError::PastTheEnd { length: 10 }),
        "at its end"
    );
    assert_eq!(
        bits(&lasting(10).render_rest()),
        bits(&lasting(10).render(10).expect("a render of its length")),
        "whole"
    );
    assert!(lasting(0).render_rest().is_empty(), "a render of no frame");
    // A stream without an end renders on (it has no rest: `Renderer`'s doc test).
    let mut endless = Renderer::<_, _, S::Float>::new(plan());
    assert_eq!(
        endless.render(128).map(|samples| samples.len()),
        Ok(128),
        "no end"
    );
    assert_eq!(
        endless.replaced().count(),
        6,
        "every NaN of two blocks reported"
    );
}

/// Whether a render of a known length of `frames` frames of a two-channel plan, given as
/// `S::Float`, is built.
fn lasts<S: Bits>(frames: u64) -> Result<(), CoreError> {
    let plan = build::<S>(
        vec![node(1, "ramp~"), node(2, "out~")],
        vec![wire(1, 0, 2, 0)],
    )?;
    Renderer::lasting(plan, crate::OutputStage::<S, S::Float>::new(2), frames).map(|_| ())
}

#[test]
fn refuses_a_length_whose_samples_cannot_be_addressed() {
    // Two channels: past the largest size a value may have on the host running the tests
    // (`isize::MAX` bytes), one frame of binary64 is 16 bytes, of binary32 8, so the first
    // length refused is `(isize::MAX + 1) / 16` and `/ 8` frames. Refused when built, so
    // that its rest (`render_rest`) is always a size of memory. Both widths are tested
    // apart, `render_tests.rs`.
    let size = u64::try_from(isize::MAX).expect("a size of memory") + 1;
    let (binary64, binary32) = (size / 16, size / 8);
    assert_eq!(
        lasts::<Binary64>(binary64 - 1),
        Ok(()),
        "binary64, the largest"
    );
    assert_eq!(
        lasts::<Binary64>(binary64),
        Err(CoreError::RenderTooLong(binary64)),
        "binary64, one frame more"
    );
    assert_eq!(
        lasts::<Binary32>(binary32 - 1),
        Ok(()),
        "binary32, the largest"
    );
    assert_eq!(
        lasts::<Binary32>(binary32),
        Err(CoreError::RenderTooLong(binary32)),
        "binary32, one frame more"
    );
    assert_eq!(
        lasts::<Binary64>(u64::MAX),
        Err(CoreError::RenderTooLong(u64::MAX)),
        "frames times channels overflows: the count asked"
    );
}

#[test]
fn lasts_without_output_at_every_length() {
    // No sample to hold: no length is too long, on any target.
    for frames in [u64::MAX, 1_u64 << 32_u32] {
        assert!(
            Renderer::lasting(
                build::<Binary64>(vec![node(1, "count~")], vec![]).expect("valid patch"),
                crate::OutputStage::<Binary64, f64>::new(0),
                frames,
            )
            .is_ok(),
            "{frames} frames of no channel"
        );
    }
}

#[test]
fn refuses_to_render_past_its_length_in_each_precision() {
    refuses_to_render_past_its_length::<Binary64>();
    refuses_to_render_past_its_length::<Binary32>();
}

/// What a binary64 plan of `huge-at~` into `mono~` in blocks of `N` frames reports given as
/// binary32: through a renderer of 72 frames, one lasting 70, and the stage applied block
/// by block over 72 frames or more.
fn replaced_as_given_at<const N: usize>() -> [crate::Replaced; 3] {
    let patch = Patch::new(
        vec![node(1, "huge-at~"), node(2, "mono~")],
        vec![wire(1, 0, 2, 0)],
    )
    .expect("valid patch");
    let plan = || {
        Plan::<Binary64, Direct<Binary64, N>, N>::build(
            &patch,
            &registry(),
            rate(),
            crate::ExecutionMode::Offline,
        )
        .expect("a plan")
    };
    let mut endless = Renderer::<_, _, f32, N>::new(plan());
    let given = endless.render(72).expect("small render");
    assert_eq!(
        given.iter().filter(|sample| sample.to_bits() == 0).count(),
        3,
        "each given as +0"
    );
    let mut lasting =
        Renderer::<_, _, f32, N, crate::Lasting>::lasting(plan(), crate::OutputStage::new(1), 70)
            .expect("one channel");
    assert_eq!(
        lasting.render(70).map(|samples| samples.len()),
        Ok(70),
        "its whole length"
    );
    let mut stage = crate::OutputStage::<Binary64, f32, N>::new(1);
    let mut by_block = plan();
    let mut frames = 0_usize;
    while frames < 72 {
        let _ = stage.apply_narrowing(|out| by_block.process(out));
        frames = frames.saturating_add(N);
    }
    [endless.replaced(), lasting.replaced(), stage.replaced()]
}

#[test]
fn reports_what_it_replaces_as_given_at_every_engine_block() {
    let at = |count| {
        crate::Replaced::new(
            count,
            Some(crate::FirstReplaced {
                frame: 2,
                channel: 0,
            }),
        )
        .expect("a count and a first sample that agree")
    };
    // The 72 frames rendered hold all three; a render of 70 delivers frames 2 and 69 only.
    let expected = [at(3), at(2), at(3)];
    assert_eq!(replaced_as_given_at::<1>(), expected, "blocks of 1 frame");
    assert_eq!(
        replaced_as_given_at::<64>(),
        expected,
        "blocks of 64 frames"
    );
    assert_eq!(
        replaced_as_given_at::<441>(),
        expected,
        "blocks of 441 frames"
    );
}

/// A box's event ports have no block (decision 25): `mixed~`'s signal inlet, after its event
/// inlet, is its first input block, and its signal outlet, after its event outlet, its first
/// output block and its one bus slot; a plan giving every port a block copies the event
/// inlet's silence into the event outlet's slot, and reads the signal outlet's unwritten.
fn gives_a_block_to_signal_ports_alone<S: Bits>() {
    let mut plan = build::<S>(
        vec![
            with_param(node(1, "const~"), "value", 0.5),
            node(2, "mixed~"),
            node(3, "mono~"),
        ],
        vec![wire(1, 0, 2, 1), wire(2, 1, 3, 0)],
    )
    .expect("a valid patch");
    assert_eq!(
        plan.bus.len(),
        2 * BLOCK_SIZE,
        "a slot per signal outlet alone"
    );
    let first = plan
        .instances
        .iter()
        .find(|instance| instance.node == NodeId(2));
    assert_eq!(
        first.map(|instance| (instance.inputs.len(), instance.outlets)),
        Some((BLOCK_SIZE, 1)),
        "mixed~: one input block, one output block"
    );
    let out = run(&mut plan, 1);
    assert_eq!(
        out.iter()
            .flatten()
            .map(|sample| sample.bits())
            .collect::<Vec<_>>(),
        vec![of::<S>(0.5).bits(); BLOCK_SIZE],
        "the signal through mixed~"
    );
}

#[test]
fn gives_a_block_to_signal_ports_alone_in_either_precision() {
    gives_a_block_to_signal_ports_alone::<Binary64>();
    gives_a_block_to_signal_ports_alone::<Binary32>();
}
