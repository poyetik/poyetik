//! Unit tests of [`Parts`]: a box written as its configuration and its state renders, sends
//! and keeps what the same box written on itself does, bit for bit, through each of its
//! bodies: plain, driven and set, its event bodies steady and driven given events, and its
//! event bodies' defaults, which run its plain and driven ones.

extern crate std;

use alloc::boxed::Box;
use alloc::format;
use alloc::vec;
use alloc::vec::Vec;
use std::sync::LazyLock;

use super::{Parts, Split, SplitDriven};
use crate::host::Raw as _;
use crate::{
    AlgorithmVersion, Arrival, Binary64, Block, BoxInstance, Create, Driven, DrivenValues, Driving,
    Object, ObjectSpec, Outbox, ParamSpec, ParamValues, PortSpec, Sample, SampleRate, Spec, Values,
};

/// The frames of the blocks these tests render.
const FRAMES: usize = 16;

/// A phasor without wrap, written as its parts: its rate is its configuration, its level and
/// its step its state.
#[derive(Debug)]
struct Stepped;

/// [`Stepped`]'s configuration.
#[derive(Debug)]
struct Rate(f64);

crate::box_state! {
    /// [`Stepped`]'s state.
    #[derive(Debug)]
    struct Level: version 1, domain (every value) {
        /// The next sample.
        level: Binary64 as crate::state::Held,
        /// What the level gains a frame.
        step: Binary64 as crate::state::Held,
    }
}

impl<S: Sample, const M: usize> Split<S, M> for Stepped {
    type Config = Rate;
    type State = Level;

    fn process(
        config: &Rate,
        state: &mut Level,
        _inputs: &[Block<S, M>],
        outputs: &mut [Block<S, M>],
    ) {
        let _: &Rate = config;
        for output in outputs.iter_mut().take(1) {
            for sample in output.iter_mut() {
                *sample = S::from_binary64(state.level);
                state.level = Binary64::new(state.level.raw() + state.step.raw());
            }
        }
    }
}

impl<S: Sample, const M: usize> SplitDriven<S, M, 1> for Stepped {
    fn set(config: &Rate, state: &mut Level, params: Values<1>) {
        let [frequency] = params.get();
        state.step = Binary64::new(frequency.raw() / config.0);
    }

    fn process_driven(
        config: &Rate,
        state: &mut Level,
        _inputs: &[Block<S, M>],
        outputs: &mut [Block<S, M>],
        params: Driving<'_, M, 1>,
    ) {
        let [frequencies] = params.blocks();
        for output in outputs.iter_mut().take(1) {
            for (sample, &frequency) in output.iter_mut().zip(frequencies) {
                state.step = Binary64::new(frequency.raw() / config.0);
                *sample = S::from_binary64(state.level);
                state.level = Binary64::new(state.level.raw() + state.step.raw());
            }
        }
    }
}

/// The same phasor written on itself, the reference [`Parts`] is compared with.
#[derive(Debug)]
struct Plain {
    /// Its rate.
    rate: f64,
    /// The next sample.
    level: f64,
    /// What the level gains a frame.
    step: f64,
}

impl<S: Sample, const M: usize> Object<S, M> for Plain {
    fn process(&mut self, _inputs: &[Block<S, M>], outputs: &mut [Block<S, M>]) {
        for output in outputs.iter_mut().take(1) {
            for sample in output.iter_mut() {
                *sample = S::from_binary64(Binary64::new(self.level));
                self.level += self.step;
            }
        }
    }
}

impl<S: Sample, const M: usize> Driven<S, M, 1> for Plain {
    fn set(&mut self, params: Values<1>) {
        let [frequency] = params.get();
        self.step = frequency.raw() / self.rate;
    }

    fn process_driven(
        &mut self,
        _inputs: &[Block<S, M>],
        outputs: &mut [Block<S, M>],
        params: Driving<'_, M, 1>,
    ) {
        let [frequencies] = params.blocks();
        for output in outputs.iter_mut().take(1) {
            for (sample, &frequency) in output.iter_mut().zip(frequencies) {
                self.step = frequency.raw() / self.rate;
                *sample = S::from_binary64(Binary64::new(self.level));
                self.level += self.step;
            }
        }
    }
}

/// The parameter both phasors take.
const FREQUENCY: [ParamSpec; 1] = [crate::param!("f", "frequency", 3.0, 0.0, 1000.0)];

impl Create<1> for Stepped {
    const PARAMS: &'static [ParamSpec; 1] = &FREQUENCY;
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;

    fn create<S: Sample, const M: usize>(
        rate: SampleRate,
        params: Values<1>,
    ) -> impl Driven<S, M, 1> + 'static {
        let rate = Binary64::from(rate).raw();
        let [frequency] = params.get();
        Parts::<Self, S, M>::new(
            Rate(rate),
            Level {
                level: Binary64::new(0.25),
                step: Binary64::new(frequency.raw() / rate),
            },
        )
    }
}

impl Create<1> for Plain {
    const PARAMS: &'static [ParamSpec; 1] = &FREQUENCY;
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;

    fn create<S: Sample, const M: usize>(
        rate: SampleRate,
        params: Values<1>,
    ) -> impl Driven<S, M, 1> + 'static {
        let rate = Binary64::from(rate).raw();
        let [frequency] = params.get();
        Self {
            rate,
            level: 0.25,
            step: frequency.raw() / rate,
        }
    }
}

/// The spec of a phasor box type `T` named `name`, one signal outlet.
fn spec_of<T: Create<1>>(name: &'static str) -> Spec {
    Spec::new(ObjectSpec::new::<T, 1>(
        name,
        "a phasor",
        &[],
        &[PortSpec {
            name: alloc::borrow::Cow::Borrowed("out"),
            description: alloc::borrow::Cow::Borrowed("the level"),
            kind: crate::PortKind::Signal,
        }],
        &[],
        AlgorithmVersion::FIRST,
    ))
}

/// The two specs, the parts' first.
static SPECS: LazyLock<[Spec; 2]> =
    LazyLock::new(|| [spec_of::<Stepped>("parts~"), spec_of::<Plain>("plain~")]);

/// An instance of `spec` at 8 kHz, created at its defaults.
fn instance(spec: &Spec) -> Box<dyn BoxInstance<Binary64, FRAMES>> {
    let rate = SampleRate::new(8_000).expect("a rate of the matrix");
    <Box<dyn BoxInstance<Binary64, FRAMES>> as crate::Dispatch<Binary64, FRAMES>>::create(
        rate,
        &ParamValues::defaults(spec),
    )
    .expect("a test build holds every engine block")
}

/// The bits of the first block of `outputs`.
fn bits(outputs: &[Block<Binary64, FRAMES>]) -> Vec<u64> {
    outputs
        .first()
        .map(|block| block.iter().map(|sample| sample.raw().to_bits()).collect())
        .unwrap_or_default()
}

/// What `body` writes on a fresh block, as bits.
fn rendered(body: impl FnOnce(&mut [Block<Binary64, FRAMES>])) -> Vec<u64> {
    let mut outputs = vec![[Binary64::new(-7.0); FRAMES]];
    body(&mut outputs);
    bits(&outputs)
}

#[test]
fn renders_as_the_box_written_on_itself_through_its_plain_driven_and_set_bodies_in_turn() {
    let [parts, plain] = &*SPECS;
    let (mut by_parts, mut by_plain) = (instance(parts), instance(plain));
    let ramp = |spec: &Spec| {
        DrivenValues::within(spec, |_, _, frame| {
            100.0_f64 + f64::from(u32::try_from(frame).unwrap_or(u32::MAX))
        })
    };
    let retuned = |spec: &Spec| ParamValues::within(spec, |_| 37.5_f64);
    let mut both = Vec::new();
    for (instance, spec) in [(&mut by_parts, parts), (&mut by_plain, plain)] {
        let mut seen = Vec::new();
        seen.push(rendered(|out| instance.process(&[], out)));
        seen.push(rendered(|out| {
            assert!(instance.run_driven(&[], out, &ramp(spec)), "driven");
        }));
        assert!(instance.receive(&retuned(spec)), "retuned");
        seen.push(rendered(|out| instance.process(&[], out)));
        both.push(seen);
    }
    let [given, expected] = <[Vec<Vec<u64>>; 2]>::try_from(both).expect("two instances");
    assert_eq!(given, expected);
    // The render moves: each block differs from the one before, so equal lists prove bits.
    assert_ne!(expected[0], expected[1]);
    assert_ne!(expected[1], expected[2]);
}

/// The arrivals the event bodies are given.
const ARRIVALS: [Arrival; 0] = [];

#[test]
fn runs_its_event_bodies_as_its_bodies_when_it_declares_none() {
    let [parts, _] = &*SPECS;
    let (mut by_events, mut by_body) = (instance(parts), instance(parts));
    let mut room = [crate::Sent::UNWRITTEN; 1];
    let mut counts: [u16; 0] = [];
    let mut ledger = crate::Ledger::default();
    let mut outbox = Outbox::given(
        parts.outlets(),
        crate::Declared::of(parts),
        &ARRIVALS,
        &mut room,
        &mut counts,
        &mut ledger,
    )
    .expect("no arrival to count");
    let steady = rendered(|out| by_events.process_events(&[], out, &ARRIVALS, &mut outbox));
    let driven_values = DrivenValues::within(parts, |_, _, _| 250.0_f64);
    let driven = rendered(|out| {
        assert!(
            by_events.run_driven_events(&[], out, &driven_values, &ARRIVALS, &mut outbox),
            "driven with events"
        );
    });
    assert!(outbox.sent().is_empty(), "nothing sent");
    let steady_body = rendered(|out| by_body.process(&[], out));
    let driven_body = rendered(|out| {
        assert!(by_body.run_driven(&[], out, &driven_values), "driven");
    });
    assert_eq!((steady, driven), (steady_body, driven_body));
}

#[test]
fn lends_its_parts_as_it_was_given_them_and_shows_both() {
    let parts = Parts::<Stepped, Binary64, FRAMES>::new(
        Rate(48_000.0),
        Level {
            level: Binary64::new(0.5),
            step: Binary64::new(0.125),
        },
    );
    assert_eq!(parts.config().0.to_bits(), 48_000.0_f64.to_bits());
    assert_eq!(
        (parts.state().level.to_bits(), parts.state().step.to_bits()),
        (0.5_f64.to_bits(), 0.125_f64.to_bits())
    );
    assert_eq!(
        format!("{parts:?}"),
        format!(
            "Parts {{ config: {:?}, state: {:?} }}",
            parts.config(),
            parts.state()
        )
    );
}

/// A box of the most parameters a box written as its parts may have, each weighted by its
/// place, so that a parameter dropped or two swapped changes what it writes.
#[derive(Debug)]
struct Wide;

crate::box_state! {
    /// What a [`Wide`] box holds: the weighted sum it was last set to.
    #[derive(Debug)]
    struct Sum: version 1, domain (every value) {
        /// The sum.
        sum: Binary64 as crate::state::Held,
    }
}

/// The weighted sum of `values`, the parameter at index `k` weighed `k + 1`.
fn weighted(values: impl Iterator<Item = f64>) -> f64 {
    values
        .zip(1_u32..)
        .map(|(value, weight)| value * f64::from(weight))
        .sum()
}

impl<S: Sample, const M: usize> Split<S, M> for Wide {
    type Config = ();
    type State = Sum;

    fn process((): &(), state: &mut Sum, _inputs: &[Block<S, M>], outputs: &mut [Block<S, M>]) {
        for output in outputs.iter_mut().take(1) {
            output.fill(S::from_binary64(state.sum));
        }
    }
}

impl<S: Sample, const M: usize> SplitDriven<S, M, { crate::MAX_SPLIT_PARAMETERS }> for Wide {
    fn set((): &(), state: &mut Sum, params: Values<{ crate::MAX_SPLIT_PARAMETERS }>) {
        state.sum = Binary64::new(weighted(params.get().into_iter().map(Binary64::raw)));
    }

    fn process_driven(
        (): &(),
        state: &mut Sum,
        _inputs: &[Block<S, M>],
        outputs: &mut [Block<S, M>],
        params: Driving<'_, M, { crate::MAX_SPLIT_PARAMETERS }>,
    ) {
        let blocks = params.blocks();
        for output in outputs.iter_mut().take(1) {
            for (frame, sample) in output.iter_mut().enumerate() {
                state.sum = Binary64::new(weighted(
                    blocks
                        .iter()
                        .map(|block| block.get(frame).map_or(f64::NAN, |value| value.raw())),
                ));
                *sample = S::from_binary64(state.sum);
            }
        }
    }
}

/// The [`Wide`] box's parameters, one per count up to the largest.
const WEIGHTS: [ParamSpec; crate::MAX_SPLIT_PARAMETERS] = [
    crate::param!("a", "a weight", 0.0, 0.0, 1000.0),
    crate::param!("b", "a weight", 0.0, 0.0, 1000.0),
    crate::param!("c", "a weight", 0.0, 0.0, 1000.0),
    crate::param!("d", "a weight", 0.0, 0.0, 1000.0),
    crate::param!("e", "a weight", 0.0, 0.0, 1000.0),
    crate::param!("f", "a weight", 0.0, 0.0, 1000.0),
    crate::param!("g", "a weight", 0.0, 0.0, 1000.0),
    crate::param!("h", "a weight", 0.0, 0.0, 1000.0),
    crate::param!("i", "a weight", 0.0, 0.0, 1000.0),
    crate::param!("j", "a weight", 0.0, 0.0, 1000.0),
    crate::param!("k", "a weight", 0.0, 0.0, 1000.0),
    crate::param!("l", "a weight", 0.0, 0.0, 1000.0),
    crate::param!("m", "a weight", 0.0, 0.0, 1000.0),
    crate::param!("n", "a weight", 0.0, 0.0, 1000.0),
    crate::param!("o", "a weight", 0.0, 0.0, 1000.0),
    crate::param!("p", "a weight", 0.0, 0.0, 1000.0),
];

impl Create<{ crate::MAX_SPLIT_PARAMETERS }> for Wide {
    const PARAMS: &'static [ParamSpec; crate::MAX_SPLIT_PARAMETERS] = &WEIGHTS;
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;

    fn create<S: Sample, const M: usize>(
        _: SampleRate,
        params: Values<{ crate::MAX_SPLIT_PARAMETERS }>,
    ) -> impl Driven<S, M, { crate::MAX_SPLIT_PARAMETERS }> + 'static {
        Parts::<Self, S, M>::new(
            (),
            Sum {
                sum: Binary64::new(weighted(params.get().into_iter().map(Binary64::raw))),
            },
        )
    }
}

#[test]
fn forwards_every_body_at_the_largest_count_of_parameters() {
    // The largest count `driven_parts!` implements, written once (finding C52 of the deep
    // review of block 8 part 1): 16, and one more does not compile (its doc test). The cap
    // pins the maintainer's decision of 2026-12-23 (decision 14's line on `Split`).
    assert_eq!(crate::MAX_SPLIT_PARAMETERS, 16);
    let spec = Spec::new(ObjectSpec::new::<Wide, { crate::MAX_SPLIT_PARAMETERS }>(
        "wide~",
        "a weighted sum",
        &[],
        &[PortSpec {
            name: alloc::borrow::Cow::Borrowed("out"),
            description: alloc::borrow::Cow::Borrowed("the sum"),
            kind: crate::PortKind::Signal,
        }],
        &[],
        AlgorithmVersion::FIRST,
    ));
    let mut wide = instance(&spec);
    // The sum of k + 1 for k below 16 is 136: every parameter at 2 sets 272.
    assert!(
        wide.receive(&ParamValues::within(&spec, |_| 2.0_f64)),
        "set"
    );
    assert_eq!(
        rendered(|out| wide.process(&[], out)),
        vec![272.0_f64.to_bits(); FRAMES]
    );
    // Parameter k at frame n is k + n, so a frame's sum is 1360 + 136·n (the sum of
    // k·(k + 1) for k below 16 is 1360, and of k + 1 is 136).
    let driven = DrivenValues::within(&spec, |index, _, frame| {
        f64::from(u32::try_from(index + frame).unwrap_or(u32::MAX))
    });
    let expected: Vec<u64> = (0_u32..)
        .take(FRAMES)
        .map(|frame| (1360.0_f64 + 136.0 * f64::from(frame)).to_bits())
        .collect();
    assert_eq!(
        rendered(|out| {
            assert!(wide.run_driven(&[], out, &driven), "driven");
        }),
        expected
    );
}

/// A phasor that sends, written as its parts: its event bodies step its level twice as fast as
/// its plain ones, and send its level, plus the count of events it received, once a block.
#[derive(Debug)]
struct Sending;

/// What [`Sending`] and [`PlainSending`] send at the start of a block, from their level and
/// the events they received, so that both send from the same values.
fn send_level<const M: usize>(level: f64, received: &[Arrival], outbox: &mut Outbox<'_, M>) {
    let count = f64::from(u32::try_from(received.len()).unwrap_or(u32::MAX));
    assert_eq!(
        outbox.send(0, 1, Binary64::new(level + count), crate::Cause::Own),
        Ok(()),
        "a declared send"
    );
}

impl<S: Sample, const M: usize> Split<S, M> for Sending {
    type Config = Rate;
    type State = Level;

    fn process(
        config: &Rate,
        state: &mut Level,
        inputs: &[Block<S, M>],
        outputs: &mut [Block<S, M>],
    ) {
        <Stepped as Split<S, M>>::process(config, state, inputs, outputs);
    }

    fn process_events(
        _config: &Rate,
        state: &mut Level,
        _inputs: &[Block<S, M>],
        outputs: &mut [Block<S, M>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, M>,
    ) {
        send_level(state.level.raw(), received, outbox);
        for output in outputs.iter_mut().take(1) {
            for sample in output.iter_mut() {
                *sample = S::from_binary64(state.level);
                state.level =
                    Binary64::new(state.level.raw() + (state.step.raw() + state.step.raw()));
            }
        }
    }
}

impl<S: Sample, const M: usize> SplitDriven<S, M, 1> for Sending {
    fn set(config: &Rate, state: &mut Level, params: Values<1>) {
        <Stepped as SplitDriven<S, M, 1>>::set(config, state, params);
    }

    fn process_driven(
        config: &Rate,
        state: &mut Level,
        inputs: &[Block<S, M>],
        outputs: &mut [Block<S, M>],
        params: Driving<'_, M, 1>,
    ) {
        <Stepped as SplitDriven<S, M, 1>>::process_driven(config, state, inputs, outputs, params);
    }

    fn process_driven_events(
        config: &Rate,
        state: &mut Level,
        _inputs: &[Block<S, M>],
        outputs: &mut [Block<S, M>],
        params: Driving<'_, M, 1>,
        received: &[Arrival],
        outbox: &mut Outbox<'_, M>,
    ) {
        send_level(state.level.raw(), received, outbox);
        let [frequencies] = params.blocks();
        for output in outputs.iter_mut().take(1) {
            for (sample, &frequency) in output.iter_mut().zip(frequencies) {
                state.step = Binary64::new(frequency.raw() / config.0);
                *sample = S::from_binary64(state.level);
                state.level =
                    Binary64::new(state.level.raw() + (state.step.raw() + state.step.raw()));
            }
        }
    }
}

/// The same sending phasor written on itself.
#[derive(Debug)]
struct PlainSending(Plain);

impl<S: Sample, const M: usize> Object<S, M> for PlainSending {
    fn process(&mut self, inputs: &[Block<S, M>], outputs: &mut [Block<S, M>]) {
        <Plain as Object<S, M>>::process(&mut self.0, inputs, outputs);
    }

    fn process_events(
        &mut self,
        _inputs: &[Block<S, M>],
        outputs: &mut [Block<S, M>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, M>,
    ) {
        send_level(self.0.level, received, outbox);
        for output in outputs.iter_mut().take(1) {
            for sample in output.iter_mut() {
                *sample = S::from_binary64(Binary64::new(self.0.level));
                self.0.level += self.0.step + self.0.step;
            }
        }
    }
}

impl<S: Sample, const M: usize> Driven<S, M, 1> for PlainSending {
    fn set(&mut self, params: Values<1>) {
        <Plain as Driven<S, M, 1>>::set(&mut self.0, params);
    }

    fn process_driven(
        &mut self,
        inputs: &[Block<S, M>],
        outputs: &mut [Block<S, M>],
        params: Driving<'_, M, 1>,
    ) {
        <Plain as Driven<S, M, 1>>::process_driven(&mut self.0, inputs, outputs, params);
    }

    fn process_driven_events(
        &mut self,
        _inputs: &[Block<S, M>],
        outputs: &mut [Block<S, M>],
        params: Driving<'_, M, 1>,
        received: &[Arrival],
        outbox: &mut Outbox<'_, M>,
    ) {
        send_level(self.0.level, received, outbox);
        let [frequencies] = params.blocks();
        for output in outputs.iter_mut().take(1) {
            for (sample, &frequency) in output.iter_mut().zip(frequencies) {
                self.0.step = frequency.raw() / self.0.rate;
                *sample = S::from_binary64(Binary64::new(self.0.level));
                self.0.level += self.0.step + self.0.step;
            }
        }
    }
}

impl Create<1> for Sending {
    const PARAMS: &'static [ParamSpec; 1] = &FREQUENCY;
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const EVENTS_PER_FRAME: u16 = 1;

    fn create<S: Sample, const M: usize>(
        rate: SampleRate,
        params: Values<1>,
    ) -> impl Driven<S, M, 1> + 'static {
        let rate = Binary64::from(rate).raw();
        let [frequency] = params.get();
        Parts::<Self, S, M>::new(
            Rate(rate),
            Level {
                level: Binary64::new(0.25),
                step: Binary64::new(frequency.raw() / rate),
            },
        )
    }
}

impl Create<1> for PlainSending {
    const PARAMS: &'static [ParamSpec; 1] = &FREQUENCY;
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const EVENTS_PER_FRAME: u16 = 1;

    fn create<S: Sample, const M: usize>(
        rate: SampleRate,
        params: Values<1>,
    ) -> impl Driven<S, M, 1> + 'static {
        let rate = Binary64::from(rate).raw();
        let [frequency] = params.get();
        Self(Plain {
            rate,
            level: 0.25,
            step: frequency.raw() / rate,
        })
    }
}

/// A sending phasor's ports: an event inlet, then a signal outlet and an event outlet.
static SENDING_PORTS: [PortSpec; 3] = [
    PortSpec {
        name: alloc::borrow::Cow::Borrowed("in"),
        description: alloc::borrow::Cow::Borrowed("events it counts"),
        kind: crate::PortKind::Event,
    },
    PortSpec {
        name: alloc::borrow::Cow::Borrowed("out"),
        description: alloc::borrow::Cow::Borrowed("the level"),
        kind: crate::PortKind::Signal,
    },
    PortSpec {
        name: alloc::borrow::Cow::Borrowed("sent"),
        description: alloc::borrow::Cow::Borrowed("the level, once a block"),
        kind: crate::PortKind::Event,
    },
];

/// The spec of a sending phasor box type `T` named `name`.
fn sending_spec_of<T: Create<1>>(name: &'static str) -> Spec {
    let (inlets, outlets) = SENDING_PORTS.split_at(1);
    Spec::new(ObjectSpec::new::<T, 1>(
        name,
        "a sending phasor",
        inlets,
        outlets,
        &[],
        AlgorithmVersion::FIRST,
    ))
}

/// The two sending specs, the parts' first.
static SENDING_SPECS: LazyLock<[Spec; 2]> = LazyLock::new(|| {
    [
        sending_spec_of::<Sending>("sending parts~"),
        sending_spec_of::<PlainSending>("sending plain~"),
    ]
});

/// What one event body of the instance `instance` of `spec` writes and sends, given
/// `arrivals`: its block's bits and its sends.
fn through_events(
    spec: &Spec,
    arrivals: &[Arrival],
    body: impl FnOnce(&mut [Block<Binary64, FRAMES>], &mut Outbox<'_, FRAMES>),
) -> (Vec<u64>, Vec<crate::Sent>) {
    let mut room = [crate::Sent::UNWRITTEN; 4];
    let mut counts = [0_u16; 4];
    let mut ledger = crate::Ledger::default();
    let mut outbox = Outbox::given(
        spec.outlets(),
        crate::Declared::of(spec),
        arrivals,
        &mut room,
        &mut counts,
        &mut ledger,
    )
    .expect("one count per arrival");
    let out = rendered(|out| body(out, &mut outbox));
    (out, outbox.sent().to_vec())
}

#[test]
fn renders_sends_and_keeps_as_the_box_written_on_itself_through_its_event_bodies() {
    // Its event bodies, steady and driven, given events: the bits, the sends and the state
    // they leave, compared with the box written on itself, and the first send by its literal
    // value (finding C54 of the deep review of block 8 part 1).
    let [parts, plain] = &*SENDING_SPECS;
    let arrivals = [
        Arrival::at(1, 0, Binary64::new(5.0)),
        Arrival::at(3, 0, Binary64::new(6.0)),
    ];
    let mut both = Vec::new();
    for spec in [parts, plain] {
        let mut box_instance = instance(spec);
        let driving = DrivenValues::within(spec, |_, _, frame| {
            200.0_f64 + f64::from(u32::try_from(frame).unwrap_or(u32::MAX))
        });
        let steady = through_events(spec, &arrivals, |out, outbox| {
            box_instance.process_events(&[], out, &arrivals, outbox);
        });
        let driven = through_events(spec, &arrivals, |out, outbox| {
            assert!(
                box_instance.run_driven_events(&[], out, &driving, &arrivals, outbox),
                "driven with events"
            );
        });
        let kept = rendered(|out| box_instance.process(&[], out));
        both.push((steady, driven, kept));
    }
    let [given, expected] = <[_; 2]>::try_from(both).expect("two instances");
    assert_eq!(given, expected);
    let ((steady_bits, steady_sent), (driven_bits, driven_sent), kept) = expected;
    assert_eq!(
        steady_sent,
        [crate::Sent {
            offset: 0,
            outlet: 1,
            value: Binary64::new(2.25),
            cause: crate::Cause::Own,
        }]
    );
    assert_eq!(driven_sent.len(), 1, "one send a block");
    // Each block differs from the one before: the event bodies' own stepping, then the
    // state they left, which the plain body takes up.
    assert_ne!(steady_bits, driven_bits);
    assert_ne!(driven_bits, kept);
}
