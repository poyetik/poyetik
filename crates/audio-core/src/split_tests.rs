//! Unit tests of [`Parts`]: a box written as its configuration and its state renders, sends
//! and keeps what the same box written on itself does, bit for bit, through every body.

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
    Object, ObjectSpec, Outbox, ParamSpec, ParamValues, PortSpec, Sample, SampleRate, Spec, Typed,
    Values,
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

/// [`Stepped`]'s state.
#[derive(Debug)]
struct Level {
    /// The next sample.
    level: f64,
    /// What the level gains a frame.
    step: f64,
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
                *sample = S::from_binary64(Binary64::new(state.level));
                state.level += state.step;
            }
        }
    }
}

impl<S: Sample, const M: usize> SplitDriven<S, M, 1> for Stepped {
    fn set(config: &Rate, state: &mut Level, params: Values<1>) {
        let [frequency] = params.get();
        state.step = frequency.raw() / config.0;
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
                state.step = frequency.raw() / config.0;
                *sample = S::from_binary64(Binary64::new(state.level));
                state.level += state.step;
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
                level: 0.25,
                step: frequency.raw() / rate,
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
fn renders_as_the_box_written_on_itself_through_every_body_in_turn() {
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
            level: 0.5,
            step: 0.125,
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
    let typed = Typed::<_, 1>::new(&SPECS[0], parts);
    let _: &Typed<Parts<Stepped, Binary64, FRAMES>, 1> = &typed;
}
