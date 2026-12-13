//! Tests of the event laws: a box that keeps them, and one box per way of breaking them, each
//! refused with its own words.

use alloc::borrow::Cow;

use audio_core::host::Raw as _;
use audio_core::{
    AlgorithmVersion, Arrival, Binary64, Block, BoxInstance, BoxMode, Cause, Create, Driven,
    Driving, Object, ObjectSpec, Outbox, ParamSpec, PortKind, PortSpec, Sample, SampleRate, Spec,
    Values,
};

use super::check_event_laws;

/// A port of kind `kind`.
const fn port(kind: PortKind) -> PortSpec {
    PortSpec {
        name: Cow::Borrowed("p"),
        description: Cow::Borrowed("a test port"),
        kind,
    }
}

/// A signal inlet, then an event inlet.
static INLETS: [PortSpec; 2] = [port(PortKind::Signal), port(PortKind::Event)];

/// A signal outlet, then an event outlet.
static OUTLETS: [PortSpec; 2] = [port(PortKind::Signal), port(PortKind::Event)];

/// The law kept.
const KEPT: u8 = 0;
/// The driven event body ignores the events, the default.
const DEAF: u8 = 1;
/// The driven event body answers a frame late.
const LATE: u8 = 2;
/// Both bodies answer twice an event, past the one they declare.
const OVER: u8 = 3;
/// Both bodies leave the last sample of the block unwritten.
const UNWRITTEN: u8 = 4;

/// A box of one parameter writing, at each frame, the parameter plus the values of the events
/// received up to that frame and its signal input, and echoing each event at its frame; the
/// way `CHEAT` names breaks it.
#[derive(Debug)]
struct Heard<const CHEAT: u8>(f64);

impl<const CHEAT: u8> Heard<CHEAT> {
    /// Writes into `outputs` the block of `values`, one per frame, `inputs` and `received`
    /// added, and echoes them into `outbox`, late by `late` frames.
    fn heard<S: Sample, const N: usize>(
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &Block<Binary64, N>,
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
        late: usize,
    ) {
        let mut heard = 0.0_f64;
        let mut arrivals = received.iter().peekable();
        let signal = inputs.first();
        for (frame, value) in values.iter().enumerate() {
            while let Some(arrival) = arrivals.next_if(|arrival| arrival.offset() <= frame) {
                heard += arrival.value().raw();
            }
            let input = signal
                .and_then(|block| block.get(frame))
                .map_or(0.0_f64, |sample| sample.to_binary64().raw());
            let sample = S::from_binary64(Binary64::from_raw(value.raw() + heard + input));
            for output in outputs.iter_mut() {
                let ends = CHEAT == UNWRITTEN && frame.saturating_add(1) == N;
                if let (false, Some(place)) = (ends, output.get_mut(frame)) {
                    *place = sample;
                }
            }
        }
        for (index, arrival) in received.iter().enumerate() {
            let at = arrival
                .offset()
                .saturating_add(late)
                .min(N.saturating_sub(1));
            let times = if CHEAT == OVER { 2_u8 } else { 1_u8 };
            for _ in 0_u8..times {
                let _: Result<(), _> = outbox.send(at, 1, arrival.value(), Cause::Received(index));
            }
        }
    }
}

impl<S: Sample, const N: usize, const CHEAT: u8> Object<S, N> for Heard<CHEAT> {
    fn process(&mut self, inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        let mut room = [];
        let mut counts = [];
        let declared = audio_core::Emitter::of(&HEARD_KEPT);
        let mut outbox = Outbox::given(&OUTLETS, declared, &[], &mut room, &mut counts);
        Self::heard(
            inputs,
            outputs,
            &[Binary64::from_raw(self.0); N],
            &[],
            &mut outbox,
            0,
        );
    }

    fn process_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        Self::heard(
            inputs,
            outputs,
            &[Binary64::from_raw(self.0); N],
            received,
            outbox,
            0,
        );
    }
}

impl<S: Sample, const N: usize, const CHEAT: u8> Driven<S, N, 1> for Heard<CHEAT> {
    fn set(&mut self, values: Values<1>) {
        let [value] = values.get();
        self.0 = value.raw();
    }

    fn process_driven(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        params: Driving<'_, N, 1>,
    ) {
        let [values] = params.blocks();
        let mut room = [];
        let mut counts = [];
        let declared = audio_core::Emitter::of(&HEARD_KEPT);
        let mut outbox = Outbox::given(&OUTLETS, declared, &[], &mut room, &mut counts);
        Self::heard(inputs, outputs, values, &[], &mut outbox, 0);
    }

    fn process_driven_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        params: Driving<'_, N, 1>,
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        let [values] = params.blocks();
        match CHEAT {
            DEAF => Self::heard(inputs, outputs, values, &[], outbox, 0),
            LATE => Self::heard(inputs, outputs, values, received, outbox, 1),
            _ => Self::heard(inputs, outputs, values, received, outbox, 0),
        }
    }
}

impl<const CHEAT: u8> Create<1> for Heard<CHEAT> {
    const BOX_MODE: BoxMode = BoxMode::LiveCapable;
    const EVENTS_PER_EVENT: u16 = 1;
    const PARAMS: &'static [ParamSpec; 1] = &[audio_core::param!("v", "v", 0.25, -1.0, 1.0)];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        values: Values<1>,
    ) -> impl Driven<S, N, 1> + 'static {
        let [value] = values.get();
        Self(value.raw())
    }
}

/// The box type of [`Heard`] breaking the law as `CHEAT` names.
fn heard<const CHEAT: u8>() -> Spec {
    Spec::new(ObjectSpec::new::<Heard<CHEAT>, 1>(
        "heard~",
        "events",
        &INLETS,
        &OUTLETS,
        &[],
        AlgorithmVersion::FIRST,
    ))
}

/// The box type keeping the law, whose declarations the steady bodies read.
static HEARD_KEPT: std::sync::LazyLock<Spec> = std::sync::LazyLock::new(heard::<KEPT>);

/// The event laws of `spec`, its instances created through the virtual table.
fn laws_of(spec: &Spec) -> Result<(), String> {
    check_event_laws::<Box<dyn BoxInstance<Binary64>>, Box<dyn BoxInstance<audio_core::Binary32>>>(
        spec,
    )
}

#[test]
fn holds_a_box_whose_event_bodies_agree() {
    assert_eq!(laws_of(&HEARD_KEPT), Ok(()));
}

#[test]
fn refuses_each_way_of_breaking_them() {
    let refused = |spec: &Spec| laws_of(spec).err().unwrap_or_default();
    let deaf = refused(&heard::<DEAF>());
    assert!(deaf.contains("the event bodies write other bits"), "{deaf}");
    let late = refused(&heard::<LATE>());
    assert!(late.contains("the event bodies send otherwise"), "{late}");
    let over = refused(&heard::<OVER>());
    assert!(
        over.contains("event body's send was refused: past the events the box declares"),
        "{over}"
    );
    let unwritten = refused(&heard::<UNWRITTEN>());
    assert!(unwritten.contains("event body writes 0x7ff"), "{unwritten}");
}
