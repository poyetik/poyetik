//! Tests of the event laws: a box that keeps them, and one box per way of breaking them, each
//! refused with its own words.

use alloc::borrow::Cow;

use audio_core::host::Raw as _;
use audio_core::{
    AlgorithmVersion, Arrival, Binary64, Block, BoxInstance, BoxMode, Cause, Create, Driven,
    Driving, Object, ObjectSpec, Outbox, ParamSpec, PortKind, PortSpec, Sample, SampleRate, Spec,
    Values,
};

use super::{check_event_laws, check_event_laws_at, narrow, not_deaf, reached};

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

/// An event inlet, then a signal inlet.
static FRONT: [PortSpec; 2] = [port(PortKind::Event), port(PortKind::Signal)];

/// A signal outlet, then an event outlet.
static OUTLETS: [PortSpec; 2] = [port(PortKind::Signal), port(PortKind::Event)];

/// The law kept.
const KEPT: u8 = 0;
/// The driven event body ignores the events, the default.
const DEAF: u8 = 1;
/// The driven event body answers a frame late, which the outbox refuses.
const LATE: u8 = 2;
/// Both bodies answer twice an event, past the one they declare.
const OVER: u8 = 3;
/// Both bodies leave the last sample of the block unwritten.
const UNWRITTEN: u8 = 4;
/// The driven event body answers at its cause's frame with the value negated.
const OTHER: u8 = 5;
/// The driven event body reads the block's first value for every frame (finding C03 of the
/// deep review of the event delivery): what held values cannot show.
const FROZEN: u8 = 6;
/// Both event bodies ignore the events, agreeing with each other: a deaf box.
const IGNORING: u8 = 7;
/// The driven event body echoes its events with a zero's sign made positive: what only a
/// comparison of the values' bits sees.
const CANON: u8 = 8;

/// A box of one parameter writing, at each frame, the parameter plus the values of the events
/// it received so far and its signal input, and echoing each event at its frame; the way
/// `CHEAT` names breaks it. Its sum of the events heard runs across blocks, so that it renders
/// the same whatever blocks it is run in, as the moving case's reference needs.
#[derive(Debug)]
struct Heard<const CHEAT: u8, const AT: u16 = 1>(f64, f64);

impl<const CHEAT: u8, const AT: u16> Heard<CHEAT, AT> {
    /// Writes into `outputs` the block of `values`, one per frame, `inputs` and `received`
    /// added, and echoes them into `outbox`, late by `late` frames, their values negated when
    /// `negated`, a zero's sign made positive when `canon`.
    fn heard<S: Sample, const N: usize>(
        heard: &mut f64,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &Block<Binary64, N>,
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
        (late, negated, canon): (usize, bool, bool),
    ) {
        let mut arrivals = received.iter().peekable();
        let signal = inputs.first();
        for (frame, value) in values.iter().enumerate() {
            while let Some(arrival) = arrivals.next_if(|arrival| arrival.offset() <= narrow(frame))
            {
                if arrival.inlet() == AT {
                    *heard += arrival.value().raw();
                    // No subnormal state kept, as a lawful box flushes it (decision 11).
                    if *heard != 0.0_f64 && !heard.is_normal() {
                        *heard = 0.0_f64.copysign(*heard);
                    }
                }
            }
            let input = signal
                .and_then(|block| block.get(frame))
                .map_or(0.0_f64, |sample| sample.to_binary64().raw());
            let sample = S::from_binary64(Binary64::from_raw(value.raw() + *heard + input));
            for output in outputs.iter_mut() {
                let ends = CHEAT == UNWRITTEN && frame.saturating_add(1) == N;
                if let (false, Some(place)) = (ends, output.get_mut(frame)) {
                    *place = sample;
                }
            }
        }
        for (index, arrival) in received
            .iter()
            .enumerate()
            .filter(|(_, arrival)| arrival.inlet() == AT)
        {
            let at = arrival
                .offset()
                .saturating_add(narrow(late))
                .min(narrow(N.saturating_sub(1)));
            let times = if CHEAT == OVER { 2_u8 } else { 1_u8 };
            let answer = if negated {
                Binary64::new(-arrival.value().raw())
            } else if canon {
                Binary64::from_raw(arrival.value().raw() + 0.0_f64)
            } else {
                arrival.value()
            };
            for _ in 0_u8..times {
                let _: Result<(), _> = outbox.send(at, 1, answer, Cause::Received(narrow(index)));
            }
        }
    }
}

impl<S: Sample, const N: usize, const CHEAT: u8, const AT: u16> Object<S, N> for Heard<CHEAT, AT> {
    fn process(&mut self, inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        let mut room = [];
        let mut counts = [];
        let declared = audio_core::Declared::of(&HEARD_KEPT);
        let mut ledger = audio_core::Ledger::default();
        let mut outbox =
            Outbox::given(&OUTLETS, declared, &[], &mut room, &mut counts, &mut ledger)
                .expect("one count per arrival");
        Self::heard(
            &mut self.1,
            inputs,
            outputs,
            &[Binary64::from_raw(self.0); N],
            &[],
            &mut outbox,
            (0, false, false),
        );
    }

    fn process_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        let received = if CHEAT == IGNORING { &[] } else { received };
        Self::heard(
            &mut self.1,
            inputs,
            outputs,
            &[Binary64::from_raw(self.0); N],
            received,
            outbox,
            (0, false, false),
        );
    }
}

impl<S: Sample, const N: usize, const CHEAT: u8, const AT: u16> Driven<S, N, 1>
    for Heard<CHEAT, AT>
{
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
        let declared = audio_core::Declared::of(&HEARD_KEPT);
        let mut ledger = audio_core::Ledger::default();
        let mut outbox =
            Outbox::given(&OUTLETS, declared, &[], &mut room, &mut counts, &mut ledger)
                .expect("one count per arrival");
        Self::heard(
            &mut self.1,
            inputs,
            outputs,
            values,
            &[],
            &mut outbox,
            (0, false, false),
        );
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
            DEAF | IGNORING => Self::heard(
                &mut self.1,
                inputs,
                outputs,
                values,
                &[],
                outbox,
                (0, false, false),
            ),
            LATE => Self::heard(
                &mut self.1,
                inputs,
                outputs,
                values,
                received,
                outbox,
                (1, false, false),
            ),
            OTHER => Self::heard(
                &mut self.1,
                inputs,
                outputs,
                values,
                received,
                outbox,
                (0, true, false),
            ),
            CANON => Self::heard(
                &mut self.1,
                inputs,
                outputs,
                values,
                received,
                outbox,
                (0, false, true),
            ),
            FROZEN => {
                let first = values.first().copied().unwrap_or(Binary64::ZERO);
                Self::heard(
                    &mut self.1,
                    inputs,
                    outputs,
                    &[first; N],
                    received,
                    outbox,
                    (0, false, false),
                );
            }
            _ => Self::heard(
                &mut self.1,
                inputs,
                outputs,
                values,
                received,
                outbox,
                (0, false, false),
            ),
        }
    }
}

impl<const CHEAT: u8, const AT: u16> Create<1> for Heard<CHEAT, AT> {
    const BOX_MODE: BoxMode = BoxMode::LiveCapable;
    const EVENTS_PER_EVENT: u16 = 1;
    const PARAMS: &'static [ParamSpec; 1] = &[audio_core::param!("v", "v", 0.25, -1.0, 1.0)];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        values: Values<1>,
    ) -> impl Driven<S, N, 1> + 'static {
        let [value] = values.get();
        Self(value.raw(), 0.0)
    }
}

/// The box type of [`Heard`] breaking the law as `CHEAT` names, its event inlet at `AT`: the
/// second inlet, or the first.
fn heard_at<const CHEAT: u8, const AT: u16>() -> Spec {
    let inlets: &'static [PortSpec] = if AT == 0 { &FRONT } else { &INLETS };
    Spec::new(ObjectSpec::new::<Heard<CHEAT, AT>, 1>(
        "heard~",
        "events",
        inlets,
        &OUTLETS,
        &[],
        AlgorithmVersion::FIRST,
    ))
}

/// The box type of [`Heard`] breaking the law as `CHEAT` names, its event inlet second.
fn heard<const CHEAT: u8>() -> Spec {
    heard_at::<CHEAT, 1>()
}

/// The box type keeping the law, whose declarations the steady bodies read.
static HEARD_KEPT: std::sync::LazyLock<Spec> = std::sync::LazyLock::new(heard::<KEPT>);

/// The event laws of `spec`, its instances created through the virtual table.
fn laws_of(spec: &Spec) -> Result<(), String> {
    check_event_laws::<
        Box<dyn BoxInstance<Binary64>>,
        Box<dyn BoxInstance<Binary64, 16>>,
        Box<dyn BoxInstance<audio_core::Binary32>>,
        Box<dyn BoxInstance<audio_core::Binary32, 16>>,
        16,
    >(spec)
}

#[test]
fn holds_a_box_whose_event_bodies_agree() {
    assert_eq!(laws_of(&HEARD_KEPT), Ok(()));
}

#[test]
fn refuses_each_way_of_breaking_them() {
    let refused = |spec: &Spec| laws_of(spec).err().unwrap_or_default();
    // Deaf to the events of its event inlet, first or second: refused only when the events
    // reach the event inlets, never the signal ones.
    // Each message whole, as the user reads it (finding C50 of the deep review of the event
    // delivery): the laws' runner is seeded, so each case and its words are fixed.
    let deaf = "in binary64, at 8000 Hz, from [-1.0], the event bodies write other bits at \
                sample 39: 0xbfde61df21800000 steady, 0x3fd94112d6000000 driven, block 3, with \
                [1.0]";
    assert_eq!(
        refused(&heard::<DEAF>()),
        deaf,
        "deaf to its first event inlet"
    );
    assert_eq!(
        refused(&heard_at::<DEAF, 0>()),
        deaf,
        "deaf to its second event inlet"
    );
    assert_eq!(
        refused(&heard::<LATE>()),
        "in binary64, at 8000 Hz, from [-1.0], the driven event body's send was refused: frame \
         40 is not its cause's, frame 39, block 3, with [1.0]"
    );
    assert_eq!(
        refused(&heard::<OTHER>()),
        "in binary64, at 8000 Hz, from [-1.0], the event bodies send otherwise: [(39, 1, \
         13829377398321184768, Received(0)), (44, 1, 13824854534763053056, Received(1)), (46, 1, \
         13826093893101289472, Received(2)), (48, 1, 13822077115022966784, Received(3))] steady, \
         [(39, 1, 4606005361466408960, Received(0)), (44, 1, 4601482497908277248, Received(1)), \
         (46, 1, 4602721856246513664, Received(2)), (48, 1, 4598705078168190976, Received(3))] \
         driven, block 3, with [1.0]"
    );
    assert_eq!(
        refused(&heard::<OVER>()),
        "in binary64, at 8000 Hz, from [-1.0], the steady event body's send was refused: past \
         the events the box declares it sends, block 3, with [1.0]"
    );
    // A driven event body reading one value for its block, which held values cannot show
    // (finding C03 of the deep review of the event delivery): refused by the moving case.
    assert_eq!(
        refused(&heard::<FROZEN>()),
        "in binary64, at 8000 Hz, moving, the event bodies write other bits at sample 32: \
         0x3fe4951d07c00000 steady, 0xbff5b5717c200000 driven, block 0, moving parameter 0 at \
         frame 32, from [-1.0] to [1.0]"
    );
    assert_eq!(
        refused(&heard::<UNWRITTEN>()),
        "in binary64, at 8000 Hz, from [-1.0], the steady event body writes 0x7ff80000deadbeef \
         at sample 63: unwritten, not finite or subnormal, block 0, with [-1.0]"
    );
}

/// [`Heard`] through the virtual table, refusing every value it is given, as an instance of
/// another box type's values would.
#[derive(Debug)]
struct Refusing<S: Sample>(Box<dyn BoxInstance<S>>);

impl<S: Sample> Object<S> for Refusing<S> {
    fn process(&mut self, inputs: &[Block<S>], outputs: &mut [Block<S>]) {
        self.0.process(inputs, outputs);
    }

    fn process_events(
        &mut self,
        inputs: &[Block<S>],
        outputs: &mut [Block<S>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, { audio_core::BLOCK_SIZE }>,
    ) {
        self.0.process_events(inputs, outputs, received, outbox);
    }
}

impl<S: Sample> BoxInstance<S> for Refusing<S> {
    fn receive(&mut self, _: &audio_core::ParamValues) -> bool {
        false
    }

    fn run_driven(
        &mut self,
        inputs: &[Block<S>],
        outputs: &mut [Block<S>],
        values: &audio_core::DrivenValues,
    ) -> bool {
        self.0.run_driven(inputs, outputs, values)
    }

    fn run_driven_events(
        &mut self,
        inputs: &[Block<S>],
        outputs: &mut [Block<S>],
        values: &audio_core::DrivenValues,
        received: &[Arrival],
        outbox: &mut Outbox<'_, { audio_core::BLOCK_SIZE }>,
    ) -> bool {
        self.0
            .run_driven_events(inputs, outputs, values, received, outbox)
    }
}

impl<S: Sample> audio_core::Dispatch<S> for Refusing<S> {
    fn create(rate: SampleRate, values: &audio_core::ParamValues) -> Option<Self> {
        <Box<dyn BoxInstance<S>> as audio_core::Dispatch<S>>::create(rate, values).map(Self)
    }
}

#[test]
fn refuses_an_instance_refusing_its_own_values() {
    assert_eq!(
        check_event_laws::<
            Refusing<Binary64>,
            Box<dyn BoxInstance<Binary64, 16>>,
            Refusing<audio_core::Binary32>,
            Box<dyn BoxInstance<audio_core::Binary32, 16>>,
            16,
        >(&HEARD_KEPT)
        .err(),
        Some(String::from(
            "in binary64, at 8000 Hz, from [-1.0], the instance refused its own values, block 0, \
             with [-1.0]"
        ))
    );
}

#[test]
fn draws_values_from_minus_one_to_one_and_a_block_per_inlet() {
    let mut state = 0_u64;
    let drawn: Vec<f64> = (0_u16..1_000)
        .map(|_| super::drawn(&mut state).raw())
        .collect();
    let outside: Vec<&f64> = drawn
        .iter()
        .filter(|value| !(-1.0_f64..1.0_f64).contains(*value))
        .collect();
    assert_eq!(outside, Vec::<&f64>::new(), "within -1 to 1");
    assert!(
        drawn.iter().any(|value| value.abs() > 0.5_f64),
        "spread over the range"
    );
    let blocks = super::input::<Binary64, 8>(3, &mut state);
    assert_eq!(blocks.len(), 3, "a block per inlet");
    let bits: Vec<u64> = blocks
        .iter()
        .flatten()
        .map(|sample| sample.raw().to_bits())
        .collect();
    let mut distinct = bits.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert!(distinct.len() > 1, "drawn, not constant: {bits:?}");
}

#[test]
fn reads_what_a_box_sent_through_the_outbox_it_lent_and_for_its_arrivals_alone() {
    // The law reads a box's sends from the ledger it lent, never from the outbox a body may
    // replace (finding C34 of the deep review of block 4 part 3), and refuses to run a side
    // given more arrivals than it was made for (finding C35).
    let arrivals = [Arrival::at(3, 1, Binary64::new(0.5))];
    let mut side =
        super::Side::<Binary64, { audio_core::BLOCK_SIZE }>::for_block(&HEARD_KEPT, &arrivals);
    let ran = side.run(&HEARD_KEPT, &arrivals, |_outputs, outbox| {
        let lawful = outbox.send(3, 1, Binary64::new(0.25), Cause::Received(0));
        let mut other = Outbox::given(
            &OUTLETS,
            audio_core::Declared::of(&HEARD_KEPT),
            Box::leak(Box::new(arrivals)),
            Box::leak(vec![audio_core::Sent::UNWRITTEN; 4].into_boxed_slice()),
            Box::leak(Box::new([0_u16; 1])),
            Box::leak(Box::default()),
        )
        .expect("a count for its arrival");
        core::mem::swap(outbox, &mut other);
        let replaced = outbox.send(3, 1, Binary64::new(0.75), Cause::Received(0));
        (lawful, replaced)
    });
    assert_eq!(
        ran,
        Ok((Ok(()), Ok(()))),
        "both sends kept, each by its outbox"
    );
    assert_eq!(
        side.sent,
        [(3, 1, 0.25_f64.to_bits(), Cause::Received(0))],
        "the lent outbox's send alone"
    );
    let mut made_for_none =
        super::Side::<Binary64, { audio_core::BLOCK_SIZE }>::for_block(&HEARD_KEPT, &[]);
    assert_eq!(
        made_for_none.run(&HEARD_KEPT, &arrivals, |_outputs, _outbox| ()),
        Err(String::from(
            "the law's outbox: 0 answer counts for 1 events received, one per event needed"
        )),
    );
}

#[test]
fn counts_the_moving_case_s_regime_only_where_the_values_move() {
    assert_eq!(
        reached(true, 0),
        Err(String::from(
            "the moving values met no block with an event on each side of their motion"
        ))
    );
    assert_eq!(reached(true, 1), Ok(()), "one block reached");
    assert_eq!(
        reached(false, 0),
        Ok(()),
        "no motion within a block to reach"
    );
}

/// The event laws of `spec` at the engine block `N`, the moving case's reference in blocks of
/// 16 frames.
fn laws_at<const N: usize>(spec: &Spec) -> Result<(), String> {
    check_event_laws_at::<
        Box<dyn BoxInstance<Binary64, N>>,
        Box<dyn BoxInstance<Binary64, 16>>,
        Box<dyn BoxInstance<audio_core::Binary32, N>>,
        Box<dyn BoxInstance<audio_core::Binary32, 16>>,
        N,
        16,
    >(spec)
}

#[test]
fn holds_and_refuses_the_frozen_body_at_every_engine_block_above_the_fine_one() {
    // The moving case at every engine block of the matrix the virtual table builds, but the
    // fine one, 16 frames, where the values move only at a block's start (finding C03 of the
    // deep review of the event delivery): the kept box held, the frozen driven event body
    // refused by the moving case at each.
    let frozen = heard::<FROZEN>();
    // Each refusal whole: the runner is seeded, so each block's message is fixed.
    for (block, kept, refused, law) in [
        (
            32_usize,
            laws_at::<32>(&HEARD_KEPT),
            laws_at::<32>(&frozen),
            "in binary64, at 8000 Hz, moving, the event bodies write other bits at sample \
             16: 0x3ff68cdd34000000 steady, 0xbfe2e64598000000 driven, block 0, \
             moving parameter 0 at frame 16, from [-1.0] to [1.0]",
        ),
        (
            64_usize,
            laws_at::<64>(&HEARD_KEPT),
            laws_at::<64>(&frozen),
            "in binary64, at 8000 Hz, moving, the event bodies write other bits at sample \
             32: 0x3fe4951d07c00000 steady, 0xbff5b5717c200000 driven, block 0, \
             moving parameter 0 at frame 32, from [-1.0] to [1.0]",
        ),
        (
            128_usize,
            laws_at::<128>(&HEARD_KEPT),
            laws_at::<128>(&frozen),
            "in binary64, at 8000 Hz, moving, the event bodies write other bits at sample \
             48: 0x3fe8f7761ac00000 steady, 0xbff38444f2a00000 driven, block 0, \
             moving parameter 0 at frame 48, from [-1.0] to [1.0]",
        ),
        (
            256_usize,
            laws_at::<256>(&HEARD_KEPT),
            laws_at::<256>(&frozen),
            "in binary64, at 8000 Hz, moving, the event bodies write other bits at sample \
             176: 0x3f547c7080000000 steady, 0xbffffae0e3e00000 driven, block 0, \
             moving parameter 0 at frame 176, from [-1.0] to [1.0]",
        ),
        (
            512_usize,
            laws_at::<512>(&HEARD_KEPT),
            laws_at::<512>(&frozen),
            "in binary64, at 8000 Hz, moving, the event bodies write other bits at sample \
             272: 0x3ffc703f8ca00000 steady, 0xbfcc7e039b000000 driven, block 0, \
             moving parameter 0 at frame 272, from [-1.0] to [1.0]",
        ),
        (
            1_024_usize,
            laws_at::<1_024>(&HEARD_KEPT),
            laws_at::<1_024>(&frozen),
            "in binary64, at 8000 Hz, moving, the event bodies write other bits at sample \
             272: 0x3ffc703f8ca00000 steady, 0xbfcc7e039b000000 driven, block 0, \
             moving parameter 0 at frame 272, from [-1.0] to [1.0]",
        ),
    ] {
        assert_eq!(kept, Ok(()), "kept at {block} frames");
        assert_eq!(refused, Err(String::from(law)), "frozen at {block} frames");
    }
    // At the fine block itself, the values move only at a block's start, which held values
    // already show: the frozen body passes there, as it would without the moving case.
    assert_eq!(laws_at::<16>(&frozen), Ok(()), "no motion within 16 frames");
}

#[test]
fn refuses_a_fine_block_that_does_not_divide_the_engine_block() {
    assert_eq!(
        check_event_laws_at::<
            Box<dyn BoxInstance<Binary64, 64>>,
            Box<dyn BoxInstance<Binary64, 48>>,
            Box<dyn BoxInstance<audio_core::Binary32, 64>>,
            Box<dyn BoxInstance<audio_core::Binary32, 48>>,
            64,
            48,
        >(&HEARD_KEPT),
        Err(String::from("a fine block of 48 frames does not divide 64"))
    );
}

#[test]
fn refuses_a_box_deaf_to_its_events_by_both_bodies() {
    // Both bodies ignoring the events agree with each other, which the other laws hold; the
    // box hears nothing it is given, which this one refuses.
    assert_eq!(
        laws_of(&heard::<IGNORING>()),
        Err(String::from(
            "in binary64, the event bodies ignore their events: given them, they write and send \
             as given none"
        ))
    );
    assert_eq!(
        not_deaf(true, 0),
        Err(String::from(
            "the event bodies ignore their events: given them, they write and send as given none"
        )),
        "a box with an event inlet hearing nothing"
    );
    assert_eq!(not_deaf(true, 1), Ok(()), "one block heard");
    assert_eq!(not_deaf(false, 0), Ok(()), "no event inlet to hear by");
}

#[test]
fn refuses_a_body_changing_a_zero_s_sign_it_echoes() {
    // A zero's sign made positive in the driven body's echo, which only the special values'
    // pass, giving -0 as an event, and a comparison by bits can see.
    assert_eq!(
        laws_of(&heard::<CANON>()),
        Err(String::from(
            "in binary64, at 8000 Hz, special values, the event bodies send otherwise: [(0, 1, 0, \
             Received(0)), (8, 1, 9223372036854775808, Received(1)), (16, 1, 1, Received(2)), (24, 1, \
             9223372036854775809, Received(3)), (32, 1, 4503599627370496, Received(4)), (40, 1, \
             9227875636482146304, Received(5)), (48, 1, 4607182418800017408, Received(6)), (56, 1, \
             13830554455654793216, Received(7))] steady, [(0, 1, 0, Received(0)), (8, 1, 0, \
             Received(1)), (16, 1, 1, Received(2)), (24, 1, 9223372036854775809, Received(3)), (32, \
             1, 4503599627370496, Received(4)), (40, 1, 9227875636482146304, Received(5)), (48, 1, \
             4607182418800017408, Received(6)), (56, 1, 13830554455654793216, Received(7))] driven"
        ))
    );
}

#[test]
fn reduces_a_draw_in_64_bits_before_it_is_a_pointer_wide_index() {
    // Draws past 2^32 keep their remainder, which a conversion to a 32-bit `usize` before
    // the reduction would lose (finding C76 of the deep review of the event delivery); a bound
    // of 0 gives 0, as one of 1 does.
    assert_eq!(super::below((1_u64 << 32) + 5, 64), 5);
    assert_eq!(super::below((1_u64 << 63) + 7, 64), 7);
    assert_eq!(super::below(u64::MAX, 10), 5);
    assert_eq!(super::below(41, 0), 0);
    assert_eq!(super::below(41, 1), 0);
    assert_eq!(super::below(41, 7), 6);
}
