//! Tests of a plan's delivery of events into a parameter (#12 step 54): each event a change
//! of the parameter at its exact frame, through the parameter's boundary, after the host's
//! changes of its frame, whatever the patch's event quantum.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use super::tests::{EVENTS, Out, SIGNAL, node};
use crate::host::Raw as _;
use crate::{
    AlgorithmVersion, Arrival, BLOCK_SIZE, Binary32, Binary64, Block, BoxInstance, Capability,
    Cause, Change, Connection, CoreError, Create, Delivery, Driven, Driving, EventCapacity,
    EventQuantum, EventReport, HostEvent, Inlet, NodeId, Object, ObjectSpec, Outbox, ParamKind,
    ParamSpec, Patch, Plan, PortSpec, Sample, SampleRate, Spec, Values,
};

/// The frame of each block at which [`Clock`] sends.
const TICK: usize = 5;

/// The value [`Clock`] sends.
const TICKED: f64 = 3.0_f64;

/// A box that sends each event it receives on at its frame.
#[derive(Debug)]
struct Echo;

impl<S: Sample, const N: usize> Object<S, N> for Echo {
    fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}

    fn process_events(
        &mut self,
        _inputs: &[Block<S, N>],
        _outputs: &mut [Block<S, N>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        for (index, arrival) in received.iter().enumerate() {
            let _sent = outbox.send(
                arrival.offset(),
                0,
                arrival.value(),
                Cause::Received(crate::tests::narrow(index)),
            );
        }
    }
}

impl Create<0> for Echo {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const EVENTS_PER_EVENT: u16 = 1;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
    }
}

/// A box that sends [`TICKED`] of its own at frame [`TICK`] of every block.
#[derive(Debug)]
struct Clock;

impl<S: Sample, const N: usize> Object<S, N> for Clock {
    fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}

    fn process_events(
        &mut self,
        _inputs: &[Block<S, N>],
        _outputs: &mut [Block<S, N>],
        _received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        let _sent = outbox.send(
            crate::tests::narrow(TICK),
            0,
            Binary64::new(TICKED),
            Cause::Own,
        );
    }
}

impl Create<0> for Clock {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const EVENTS_PER_FRAME: u16 = 1;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
    }
}

/// A box of no event port that writes its one parameter, stepped, frame by frame.
#[derive(Debug)]
struct Level(f64);

impl<S: Sample, const N: usize> Object<S, N> for Level {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for output in outputs {
            output.fill(S::from_binary64(Binary64::new(self.0)));
        }
    }
}

impl<S: Sample, const N: usize> Driven<S, N, 1> for Level {
    fn set(&mut self, values: Values<1>) {
        let [level] = values.get();
        self.0 = level.raw();
    }

    fn process_driven(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        driving: Driving<'_, N, 1>,
    ) {
        let [levels] = driving.blocks();
        for output in outputs {
            for (sample, level) in output.iter_mut().zip(levels) {
                *sample = S::from_binary64(*level);
            }
        }
        self.0 = levels.last().map_or(self.0, |level| level.raw());
    }
}

impl Create<1> for Level {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 1] = &[crate::param!(
        "level",
        "the level written",
        0.0_f64,
        -8.0_f64,
        8.0_f64,
        ParamKind::Stepped
    )];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        values: Values<1>,
    ) -> impl Driven<S, N, 1> + 'static {
        let [level] = values.get();
        Self(level.raw())
    }
}

/// A box of one event inlet and one parameter writing how many events its bodies received
/// so far, plus its parameter.
#[derive(Debug)]
struct Heard {
    /// The events its bodies received.
    count: f64,
    /// Its parameter.
    level: f64,
}

impl Heard {
    /// Counts `received` and writes its count plus `levels`, or its level where none is given.
    fn step<S: Sample, const N: usize>(
        &mut self,
        outputs: &mut [Block<S, N>],
        received: &[Arrival],
        levels: Option<&Block<Binary64, N>>,
    ) {
        for (index, arrival) in received.iter().enumerate() {
            assert_eq!(arrival.inlet(), 0, "event {index} on its port");
        }
        self.count += f64::from(u32::try_from(received.len()).expect("a count"));
        for offset in 0..N {
            let level = levels
                .and_then(|levels| levels.get(offset))
                .map_or(self.level, |level| level.raw());
            for sample in outputs
                .iter_mut()
                .filter_map(|output| output.get_mut(offset))
            {
                *sample = S::from_binary64(Binary64::new(self.count + level));
            }
            self.level = level;
        }
    }
}

impl<S: Sample, const N: usize> Object<S, N> for Heard {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        self.step(outputs, &[], None);
    }

    fn process_events(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[Arrival],
        _outbox: &mut Outbox<'_, N>,
    ) {
        self.step(outputs, received, None);
    }
}

impl<S: Sample, const N: usize> Driven<S, N, 1> for Heard {
    fn set(&mut self, values: Values<1>) {
        let [level] = values.get();
        self.level = level.raw();
    }

    fn process_driven(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        driving: Driving<'_, N, 1>,
    ) {
        let [levels] = driving.blocks();
        self.step(outputs, &[], Some(levels));
    }

    fn process_driven_events(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        driving: Driving<'_, N, 1>,
        received: &[Arrival],
        _outbox: &mut Outbox<'_, N>,
    ) {
        let [levels] = driving.blocks();
        self.step(outputs, received, Some(levels));
    }
}

impl Create<1> for Heard {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 1] = Level::PARAMS;

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        values: Values<1>,
    ) -> impl Driven<S, N, 1> + 'static {
        let [level] = values.get();
        Self {
            count: 0.0_f64,
            level: level.raw(),
        }
    }
}

/// Signal inlets enough for a box type whose parameters are numbered past a `u16`.
static MANY: [PortSpec; 65_536] = [SIGNAL; 65_536];

/// One event outlet more than a `u16` numbers.
static WIDE: [PortSpec; 65_537] = [EVENTS; 65_537];

/// A box of signal inlets it ignores and two parameters, writing the first plus a hundred times
/// the second, frame by frame.
#[derive(Debug)]
struct Pair(f64, f64);

impl<S: Sample, const N: usize> Object<S, N> for Pair {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for output in outputs {
            output.fill(S::from_binary64(Binary64::new(self.0 + 100.0_f64 * self.1)));
        }
    }
}

impl<S: Sample, const N: usize> Driven<S, N, 2> for Pair {
    fn set(&mut self, values: Values<2>) {
        let [first, second] = values.get();
        (self.0, self.1) = (first.raw(), second.raw());
    }

    fn process_driven(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        driving: Driving<'_, N, 2>,
    ) {
        let [firsts, seconds] = driving.blocks();
        for output in outputs {
            for ((sample, first), second) in output.iter_mut().zip(firsts).zip(seconds) {
                *sample = S::from_binary64(Binary64::new(first.raw() + 100.0_f64 * second.raw()));
            }
        }
        self.0 = firsts.last().map_or(self.0, |first| first.raw());
        self.1 = seconds.last().map_or(self.1, |second| second.raw());
    }
}

impl Create<2> for Pair {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 2] = &[
        crate::param!(
            "a",
            "the first",
            0.0_f64,
            -8.0_f64,
            8.0_f64,
            ParamKind::Stepped
        ),
        crate::param!(
            "b",
            "the second",
            0.0_f64,
            -8.0_f64,
            8.0_f64,
            ParamKind::Stepped
        ),
    ];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        values: Values<2>,
    ) -> impl Driven<S, N, 2> + 'static {
        let [first, second] = values.get();
        Self(first.raw(), second.raw())
    }
}

/// A box of no event port that writes its one parameter, continuous, frame by frame: linear
/// over [`GLIDE_MICROSECONDS`] for `CURVE` 0, exponential over [`SWELL_MICROSECONDS`] for 1.
#[derive(Debug)]
struct Glide<const CURVE: u8>(f64);

/// The own ramp of `glide~`'s level, in microseconds: 48 frames at 48 kHz, different from
/// every ramp a test asks for, so that a test sees which ramp a change took.
const GLIDE_MICROSECONDS: u64 = 1_000;

/// The own ramp of `swell~`'s level, in microseconds: 96 frames at 48 kHz.
const SWELL_MICROSECONDS: u64 = 2_000;

impl<S: Sample, const N: usize, const CURVE: u8> Object<S, N> for Glide<CURVE> {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for output in outputs {
            output.fill(S::from_binary64(Binary64::new(self.0)));
        }
    }
}

impl<S: Sample, const N: usize, const CURVE: u8> Driven<S, N, 1> for Glide<CURVE> {
    fn set(&mut self, values: Values<1>) {
        let [level] = values.get();
        self.0 = level.raw();
    }

    fn process_driven(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        driving: Driving<'_, N, 1>,
    ) {
        let [levels] = driving.blocks();
        for output in outputs {
            for (sample, level) in output.iter_mut().zip(levels) {
                *sample = S::from_binary64(*level);
            }
        }
        self.0 = levels.last().map_or(self.0, |level| level.raw());
    }
}

impl Create<1> for Glide<0> {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 1] = &[crate::param!(
        "level",
        "the level written, ramped linearly",
        0.0_f64,
        -8.0_f64,
        8.0_f64,
        ParamKind::linear(GLIDE_MICROSECONDS)
    )];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        values: Values<1>,
    ) -> impl Driven<S, N, 1> + 'static {
        let [level] = values.get();
        Self(level.raw())
    }
}

impl Create<1> for Glide<1> {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 1] = &[crate::param!(
        "level",
        "the level written, ramped exponentially",
        1.0_f64,
        0.25_f64,
        16.0_f64,
        ParamKind::exponential(SWELL_MICROSECONDS, None)
    )];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        values: Values<1>,
    ) -> impl Driven<S, N, 1> + 'static {
        let [level] = values.get();
        Self(level.raw())
    }
}

/// The box types of these tests.
fn registry() -> [Spec; 5] {
    [
        Spec::new(ObjectSpec::new::<Heard, 1>(
            "heard~",
            "counts the events of its port",
            &[EVENTS],
            &[SIGNAL],
            &[],
            AlgorithmVersion::FIRST,
        )),
        Spec::new(ObjectSpec::new::<Echo, 0>(
            "echo~",
            "sends the events of its three inlets on",
            &[EVENTS, EVENTS, EVENTS],
            &[EVENTS],
            &[],
            AlgorithmVersion::FIRST,
        )),
        Spec::new(ObjectSpec::new::<Clock, 0>(
            "clock~",
            "sends one event a block",
            &[],
            &[EVENTS],
            &[],
            AlgorithmVersion::FIRST,
        )),
        Spec::new(ObjectSpec::new::<Level, 1>(
            "level~",
            "writes its level",
            &[],
            &[SIGNAL],
            &[],
            AlgorithmVersion::FIRST,
        )),
        Spec::new(ObjectSpec::new::<Out, 0>(
            "out~",
            "output",
            &[SIGNAL],
            &[],
            &[Capability::AudioOutput],
            AlgorithmVersion::FIRST,
        )),
    ]
}

/// The plan of box 1, of type `source`, sending into the level of box 2, of type `level~` or,
/// with `receiver`, its type, read by
/// box 3, the output, its events acting on `quantum`, each frame holding three box events, so
/// that none of these tests' is deferred.
fn plan(source: &str, quantum: EventQuantum) -> Plan<Binary64, Box<dyn BoxInstance<Binary64>>> {
    plan_into(source, "level~", quantum)
}

/// [`plan`], box 2 of type `receiver`.
fn plan_into(
    source: &str,
    receiver: &str,
    quantum: EventQuantum,
) -> Plan<Binary64, Box<dyn BoxInstance<Binary64>>> {
    plan_capped(source, receiver, quantum, 3)
}

/// [`plan_into`], each frame holding `capacity` box events.
fn plan_capped(
    source: &str,
    receiver: &str,
    quantum: EventQuantum,
    capacity: u32,
) -> Plan<Binary64, Box<dyn BoxInstance<Binary64>>> {
    let patch = Patch::new(
        vec![node(1, source), node(2, receiver), node(3, "out~")],
        vec![
            Connection {
                from: NodeId(1),
                outlet: 0,
                to: NodeId(2),
                inlet: Inlet::Param("level".into()),
            },
            Connection {
                from: NodeId(2),
                outlet: 0,
                to: NodeId(3),
                inlet: Inlet::Port(0),
            },
        ],
    )
    .expect("a valid patch")
    .quantized(quantum);
    Plan::build_with(
        &patch,
        &registry(),
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        Delivery::of(
            EventCapacity::Fixed(u16::try_from(capacity).expect("a capacity in u16")),
            crate::EventOverflow::Defer,
            crate::DEFAULT_MAXIMUM_DEFERRAL_MICROSECONDS,
        )
        .expect("within its ranges"),
        crate::EventBudget::COMMON,
    )
    .expect("a valid plan")
}

/// The plan of an echo (box 1) sending into parameter `param` of a `pair~` of `inlets` signal
/// inlets (box 2), read by the output (box 3).
fn pair_plan(
    inlets: usize,
    param: &str,
) -> Result<Plan<Binary64, Box<dyn BoxInstance<Binary64>>>, CoreError> {
    pair_plan_from("echo~", inlets, param)
}

/// [`pair_plan`], box 1 of type `source`.
fn pair_plan_from(
    source: &str,
    inlets: usize,
    param: &str,
) -> Result<Plan<Binary64, Box<dyn BoxInstance<Binary64>>>, CoreError> {
    let mut types = registry().to_vec();
    types.push(Spec::new(ObjectSpec::new::<Pair, 2>(
        "pair~",
        "writes its first parameter plus a hundred times its second",
        MANY.get(..inlets).unwrap_or_default(),
        &[SIGNAL],
        &[],
        AlgorithmVersion::FIRST,
    )));
    let patch = Patch::new(
        vec![node(1, source), node(2, "pair~"), node(3, "out~")],
        vec![
            Connection {
                from: NodeId(1),
                outlet: 0,
                to: NodeId(2),
                inlet: Inlet::Param(param.into()),
            },
            Connection {
                from: NodeId(2),
                outlet: 0,
                to: NodeId(3),
                inlet: Inlet::Port(0),
            },
        ],
    )?;
    Plan::build_with(
        &patch,
        &types,
        SampleRate::new(48_000)?,
        crate::ExecutionMode::Offline,
        Delivery::default(),
        crate::EventBudget::COMMON,
    )
}

/// A host event of `value` to the first event inlet of box 1, the echo, at `frame`.
fn echoed(frame: u64, value: f64) -> HostEvent {
    echoed_into(frame, 0, value)
}

/// A host event of `value` to inlet `inlet` of box 1 at `frame`: an inlet takes one host event
/// a frame.
fn echoed_into(frame: u64, inlet: u16, value: f64) -> HostEvent {
    HostEvent::at(frame, NodeId(1), inlet, Binary64::new(value))
}

/// The next block of `plan` given `changes` and `events`, as the level it writes.
fn render(
    plan: &mut Plan<Binary64, Box<dyn BoxInstance<Binary64>>>,
    changes: &[Change],
    events: &[HostEvent],
) -> Vec<f64> {
    let mut out = vec![[Binary64::ZERO; BLOCK_SIZE]];
    let _taken = plan.process_with(&mut out, changes, events);
    out.iter().flatten().map(|sample| sample.raw()).collect()
}

/// The levels of a block from `steps`, each a frame and the level from it on, from 0.
fn levels(steps: &[(usize, f64)]) -> Vec<f64> {
    (0..BLOCK_SIZE)
        .map(|frame| {
            steps
                .iter()
                .rev()
                .find(|&&(from, _)| from <= frame)
                .map_or(0.0_f64, |&(_, level)| level)
        })
        .collect()
}

#[test]
fn changes_a_parameter_at_the_frame_of_each_event_it_receives() {
    let mut plan = plan("echo~", EventQuantum::FRAME);
    let events = [echoed(10, 3.0_f64), echoed(40, -5.0_f64)];
    assert_eq!(
        render(&mut plan, &[], &events),
        levels(&[(10, 3.0_f64), (40, -5.0_f64)])
    );
    // Held into the next block; nothing deferred, dropped, overloaded, refused, late or
    // stopped, under a capacity of 3 against a worst case of 3: the echo's three event inlets
    // each take one host event a frame and send one event on for each.
    assert_eq!(render(&mut plan, &[], &[]), levels(&[(0, -5.0_f64)]));
    assert_eq!(
        plan.event_report(),
        EventReport {
            capacity: 3,
            worst_case: 3,
            ..EventReport::default()
        }
    );
}

#[test]
fn counts_the_events_into_a_parameter_against_the_frame_s_capacity() {
    // Three host events at frame 10, one into each inlet of the echo, which sends each on
    // into the level, under a capacity of 2 box events a frame: the first two act at frame
    // 10, the second winning, and the third, past the capacity, is deferred to frame 11, as
    // any box event (decision 4, "Overflow").
    let mut plan = plan_capped("echo~", "level~", EventQuantum::FRAME, 2);
    let events = [
        echoed_into(10, 0, 1.0_f64),
        echoed_into(10, 1, 2.0_f64),
        echoed_into(10, 2, 4.0_f64),
    ];
    assert_eq!(
        render(&mut plan, &[], &events),
        levels(&[(10, 2.0_f64), (11, 4.0_f64)])
    );
    assert_eq!(
        plan.event_report(),
        EventReport {
            capacity: 2,
            worst_case: 3,
            deferred: 1,
            ..EventReport::default()
        }
    );
}

#[test]
fn takes_an_event_into_a_parameter_through_the_parameter_s_boundary() {
    let mut plan = plan("echo~", EventQuantum::FRAME);
    // Clamped to the range, each value not finite ignored, one below 2^-126 a zero of its
    // sign, and each zero kept with its sign.
    let events = [
        echoed(10, 50.0_f64),
        echoed(15, f64::INFINITY),
        echoed(20, f64::NAN),
        echoed(25, f64::NEG_INFINITY),
        echoed(30, -1.0e-320_f64),
        echoed(40, -50.0_f64),
        echoed(50, -0.0_f64),
        echoed(60, 0.0_f64),
    ];
    let block = render(&mut plan, &[], &events);
    assert_eq!(
        block,
        levels(&[
            (10, 8.0_f64),
            (30, -0.0_f64),
            (40, -8.0_f64),
            (50, -0.0_f64),
            (60, 0.0_f64)
        ])
    );
    let signs = |from: usize, to: usize| {
        block.get(from..to).map(|zeros| {
            zeros
                .iter()
                .map(|zero| zero.is_sign_negative())
                .collect::<Vec<bool>>()
        })
    };
    assert_eq!(signs(30, 40), Some(vec![true; 10]), "the subnormal's zero");
    assert_eq!(signs(50, 60), Some(vec![true; 10]), "an exact -0");
    assert_eq!(
        signs(60, BLOCK_SIZE),
        Some(vec![false; BLOCK_SIZE.saturating_sub(60)]),
        "an exact +0"
    );
}

#[test]
fn takes_the_host_s_changes_of_a_frame_first_then_its_box_events() {
    let mut plan = plan("echo~", EventQuantum::FRAME);
    let level = plan.param(NodeId(2), "level").expect("its parameter");
    // At frame 20 the host's change and a box event: the box event, after it, wins; at frame
    // 40 the host's change alone; at frame 50 a box event alone.
    let changes = [
        Change::at(20, level, 2.0_f64, None),
        Change::at(40, level, -1.0_f64, None),
    ];
    let events = [echoed(20, 6.0_f64), echoed(50, 4.0_f64)];
    assert_eq!(
        render(&mut plan, &changes, &events),
        levels(&[(20, 6.0_f64), (40, -1.0_f64), (50, 4.0_f64)])
    );
    // Two box events of one frame of the next block: the last finite one wins.
    let frame = u64::try_from(BLOCK_SIZE + 10).expect("a frame");
    let tied = [
        echoed_into(frame, 0, 7.0_f64),
        echoed_into(frame, 1, 1.0_f64),
        echoed_into(frame, 2, f64::NAN),
    ];
    assert_eq!(
        render(&mut plan, &[], &tied),
        levels(&[(0, 4.0_f64), (10, 1.0_f64)])
    );
}

#[test]
fn takes_the_events_deferred_into_a_frame_before_the_host_s_changes_of_it() {
    // Decision 4's order within a frame, events into a parameter included: the events
    // deferred into it first, then the host's, then the frame's box events. Under a capacity
    // of 2 box events a frame, the echo's third event of frame 10 is deferred to frame 11,
    // where the host also changes the level: the deferred event acts first and the host's
    // change, after it, wins; at frame 30, a box event of its own frame acts after the
    // host's change and wins.
    let mut plan = plan_capped("echo~", "level~", EventQuantum::FRAME, 2);
    let level = plan.param(NodeId(2), "level").expect("its parameter");
    let changes = [
        Change::at(11, level, 3.0_f64, None),
        Change::at(30, level, -2.0_f64, None),
    ];
    let events = [
        echoed_into(10, 0, 1.0_f64),
        echoed_into(10, 1, 2.0_f64),
        echoed_into(10, 2, 4.0_f64),
        echoed_into(30, 0, 5.0_f64),
    ];
    assert_eq!(
        render(&mut plan, &changes, &events),
        levels(&[(10, 2.0_f64), (11, 3.0_f64), (30, 5.0_f64)])
    );
    assert_eq!(
        plan.event_report(),
        EventReport {
            capacity: 2,
            worst_case: 3,
            deferred: 1,
            ..EventReport::default()
        },
        "one event deferred, into the host's frame"
    );
}

#[test]
fn takes_each_parameter_s_changes_apart_when_both_sources_set_one_box() {
    // The echo's events into the pair's `a`, the host's changes of `a` and `b`, the pair
    // writing a + 100 b (finding C14 of the deep review of block 4 part 3): at frame 20 the
    // host sets a to 2 and b to 3 and a box event sets a to 6, after the host's: 6 + 300; at
    // frame 30 the host sets b to -1 and a box event sets a to 1: 1 - 100; at frame 40 the
    // host sets a to 4 alone: 4 - 100. A merge taking the box event into every parameter
    // would set b to 6 at frame 20, one dropping its filter by parameter would apply b's
    // changes to a, and one taking the box events first would keep the host's a = 2.
    let mut plan = pair_plan(1, "a").expect("a plan");
    let first = plan.param(NodeId(2), "a").expect("its first parameter");
    let second = plan.param(NodeId(2), "b").expect("its second parameter");
    let changes = [
        Change::at(20, first, 2.0_f64, None),
        Change::at(20, second, 3.0_f64, None),
        Change::at(30, second, -1.0_f64, None),
        Change::at(40, first, 4.0_f64, None),
    ];
    let events = [echoed(20, 6.0_f64), echoed(30, 1.0_f64)];
    assert_eq!(
        render(&mut plan, &changes, &events),
        levels(&[(20, 306.0_f64), (30, -99.0_f64), (40, -96.0_f64)])
    );
}

#[test]
fn acts_a_box_event_at_its_exact_frame_whatever_the_quantum() {
    let quantum = EventQuantum::of(16).expect("a grid");
    let mut plan = plan("clock~", quantum);
    let level = plan.param(NodeId(2), "level").expect("its parameter");
    // The clock's event at frame 5, off the grid, acts there; the host's change at frame 20
    // acts at the grid's next frame, 32, and the clock's next event at the next block.
    let changes = [Change::at(20, level, -2.0_f64, None)];
    assert_eq!(
        render(&mut plan, &changes, &[]),
        levels(&[(TICK, TICKED), (32, -2.0_f64)])
    );
    assert_eq!(
        render(&mut plan, &[], &[]),
        levels(&[(0, -2.0_f64), (TICK, TICKED)])
    );
}

#[test]
fn gives_a_box_s_event_bodies_the_events_of_its_ports_alone() {
    let mut plan = plan_into("echo~", "heard~", EventQuantum::FRAME);
    // Two events into its parameter through the echo, one into its port from the host: its
    // body counts one, for the whole block, and its level follows the two.
    let events = [
        echoed(10, 3.0_f64),
        HostEvent::at(20, NodeId(2), 0, Binary64::new(5.0_f64)),
        echoed(30, -2.0_f64),
    ];
    let block = render(&mut plan, &[], &events);
    let expected: Vec<f64> = (0..BLOCK_SIZE)
        .map(|frame| match frame {
            0..10 => 1.0_f64,
            10..30 => 4.0_f64,
            _ => -1.0_f64,
        })
        .collect();
    assert_eq!(block, expected);
}

#[test]
fn keeps_a_cause_for_each_event_of_a_box_s_ports_alone() {
    let mut plan = plan_into("echo~", "heard~", EventQuantum::FRAME);
    // An event into its parameter, then one into its port: the event bodies see the second,
    // and the delivery keeps its cause alone, at its place.
    let events = [
        echoed(10, 3.0_f64),
        HostEvent::at(20, NodeId(2), 0, Binary64::new(5.0_f64)),
    ];
    let _block = render(&mut plan, &[], &events);
    let admitted = &plan
        .events
        .as_ref()
        .expect("a plan of event cables")
        .flow
        .admitted;
    let values: Vec<f64> = admitted
        .arrivals
        .iter()
        .map(|arrival| arrival.value().raw())
        .collect();
    assert_eq!(values, [5.0_f64], "the port's event alone");
    assert_eq!(admitted.causes.len(), 1, "one cause, the port's event's");
}

#[test]
fn refuses_an_event_cable_into_a_parameter_numbered_past_a_u16() {
    // A parameter's number follows the box's inlets: past 65535 it would collide with another
    // number, so the plan is refused, at the limit's first number past it and beyond.
    for (inlets, param) in [(65_535, "b"), (65_536, "a"), (65_536, "b")] {
        assert_eq!(
            pair_plan(inlets, param).err(),
            Some(CoreError::InletPastLimit {
                connection: Connection {
                    from: NodeId(1),
                    outlet: 0,
                    to: NodeId(2),
                    inlet: Inlet::Param(param.into()),
                },
            }),
            "{inlets} inlets, into {param}"
        );
    }
}

#[test]
fn refuses_a_signal_cable_into_a_parameter_by_its_kinds_whatever_its_number() {
    // A parameter takes events: a signal cabled to one joins two kinds, which the plan names
    // before reading the parameter's number, within the limit or past it.
    for (inlets, param) in [(1, "a"), (65_536, "b")] {
        assert_eq!(
            pair_plan_from("level~", inlets, param).err(),
            Some(CoreError::KindMismatch {
                connection: Connection {
                    from: NodeId(1),
                    outlet: 0,
                    to: NodeId(2),
                    inlet: Inlet::Param(param.into()),
                },
                outlet: crate::PortKind::Signal,
                inlet: crate::PortKind::Event,
            }),
            "{inlets} inlets, into {param}"
        );
    }
}

#[test]
fn delivers_into_a_parameter_numbered_at_the_limit_and_no_other() {
    // 65534 inlets: the second parameter numbered 65535, the last a u16 holds.
    for (param, written) in [("a", 2.0_f64), ("b", 200.0_f64)] {
        let mut plan = pair_plan(65_534, param).expect("numbered within a u16");
        assert_eq!(
            render(&mut plan, &[], &[echoed(10, 2.0)]),
            levels(&[(10, written)]),
            "into {param}"
        );
        assert_eq!(plan.event_report().refused, 0, "into {param}");
    }
}

/// The plan of box 1, of type `source` (`echo~` or `clock~`), box 2 of type `receiver`
/// (`glide~` or `swell~`), read by box 3, the output, at 48 kHz in the precision `S`, the
/// host's events and changes acting on `quantum`; box 1 sends into box 2's level when
/// `cabled`, else into nothing, so that both plans hold the same boxes.
fn glide_plan<S: Sample>(
    (source, receiver): (&str, &str),
    cabled: bool,
    quantum: EventQuantum,
) -> Plan<S, Box<dyn BoxInstance<S>>> {
    let mut types = registry().to_vec();
    types.push(Spec::new(ObjectSpec::new::<Glide<0>, 1>(
        "glide~",
        "writes its level, ramped linearly",
        &[],
        &[SIGNAL],
        &[],
        AlgorithmVersion::FIRST,
    )));
    types.push(Spec::new(ObjectSpec::new::<Glide<1>, 1>(
        "swell~",
        "writes its level, ramped exponentially",
        &[],
        &[SIGNAL],
        &[],
        AlgorithmVersion::FIRST,
    )));
    let mut connections = vec![Connection {
        from: NodeId(2),
        outlet: 0,
        to: NodeId(3),
        inlet: Inlet::Port(0),
    }];
    if cabled {
        connections.push(Connection {
            from: NodeId(1),
            outlet: 0,
            to: NodeId(2),
            inlet: Inlet::Param("level".into()),
        });
    }
    let patch = Patch::new(
        vec![node(1, source), node(2, receiver), node(3, "out~")],
        connections,
    )
    .expect("a valid patch")
    .quantized(quantum);
    Plan::build_with(
        &patch,
        &types,
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        Delivery::default(),
        crate::EventBudget::COMMON,
    )
    .expect("a valid plan")
}

/// Changes of a level, each a frame and a value, in frame order.
type Steps<'steps> = &'steps [(u64, f64)];

/// The frames [`glided`] renders: four blocks.
const GLIDED_FRAMES: usize = 4 * BLOCK_SIZE;

/// What a plan of [`glide_plan`] writes over [`GLIDED_FRAMES`] frames, each sample widened to
/// binary64: given the host's changes of the level `host` and the box events `boxes` (a
/// frame and a value each, in frame order) when `cabled`, through the echo, or of the
/// clock's own; or, when not, `boxes` given as host changes too, each after the host's of
/// its frame, with the ramp `ramp` (none for the level's own).
fn glided<S: Sample>(
    (source, receiver, quantum): (&str, &str, EventQuantum),
    (host, boxes): (Steps<'_>, Steps<'_>),
    cabled: bool,
    ramp: Option<u64>,
) -> Vec<f64> {
    let mut plan = glide_plan::<S>((source, receiver), cabled, quantum);
    let level = plan.param(NodeId(2), "level").expect("its level");
    let mut changes: Vec<(u64, u8, Change)> = host
        .iter()
        .map(|&(frame, value)| (frame, 0, Change::at(frame, level, value, None)))
        .collect();
    let mut events = Vec::new();
    for &(frame, value) in boxes {
        if cabled {
            if source == "echo~" {
                events.push(echoed(frame, value));
            }
        } else {
            changes.push((frame, 1, Change::at(frame, level, value, ramp)));
        }
    }
    changes.sort_by_key(|&(frame, origin, _)| (frame, origin));
    let changes: Vec<Change> = changes.into_iter().map(|(_, _, change)| change).collect();
    let (mut later, mut rest): (&[Change], &[HostEvent]) = (&changes, &events);
    let mut out = vec![[S::ZERO; BLOCK_SIZE]];
    let mut written = Vec::new();
    for _ in 0..GLIDED_FRAMES / BLOCK_SIZE {
        let taken = plan.process_with(&mut out, later, rest);
        later = later.get(taken.changes..).unwrap_or_default();
        rest = rest.get(taken.events..).unwrap_or_default();
        written.extend(
            out.iter()
                .flatten()
                .map(|sample| sample.to_binary64().raw()),
        );
    }
    written
}

/// The frames of a ramp of `microseconds` at 48 kHz, counted here apart from the engine:
/// the nearest whole count, a tie away from zero.
fn frames_of(microseconds: u64) -> usize {
    let frames = microseconds
        .saturating_mul(48_000)
        .saturating_add(500_000)
        .div_euclid(1_000_000);
    usize::try_from(frames).expect("a count of frames")
}

/// The value written at `frame`.
fn at(written: &[f64], frame: usize) -> f64 {
    written.get(frame).copied().unwrap_or(f64::NAN)
}

/// A box event into a continuous parameter takes the parameter's own ramp (finding C13 of the
/// deep review of block 4 part 3), in the precision `S`: for a linear and an exponential
/// level, box events alone, one inside a host change's ramp, one whose ramp crosses a
/// block's end, and one off the grid of a quantum of 16 frames, render the bits the same
/// values give as host changes without a ramp of their own (decision 4: "a host change's in
/// all but its source"); each ramp reaches its target at its last frame, counted here, and
/// is strictly between its ends at its second; and the same values as host changes that
/// step (a ramp of 0), the cheat of a box event taking no ramp, render other bits.
fn takes_the_own_ramp_in<S: Sample>() {
    let off_grid = EventQuantum::of(16).expect("a grid");
    for (receiver, microseconds, start) in [
        ("glide~", GLIDE_MICROSECONDS, 0.0_f64),
        ("swell~", SWELL_MICROSECONDS, 1.0_f64),
    ] {
        let ramp = frames_of(microseconds);
        assert!(
            ramp > 2 && ramp.saturating_add(60) < GLIDED_FRAMES,
            "{receiver}: {ramp} frames"
        );
        let ticks: Vec<(u64, f64)> = (0..GLIDED_FRAMES / BLOCK_SIZE)
            .map(|block| {
                let frame = block.saturating_mul(BLOCK_SIZE).saturating_add(TICK);
                (u64::try_from(frame).expect("a frame"), TICKED)
            })
            .collect();
        for (case, source, quantum, host, boxes) in [
            (
                "alone",
                "echo~",
                EventQuantum::FRAME,
                &[][..],
                &[(10_u64, 4.0_f64), (150_u64, 2.0_f64)][..],
            ),
            (
                "in a host ramp",
                "echo~",
                EventQuantum::FRAME,
                &[(10_u64, 4.0_f64)][..],
                &[(30_u64, 0.5_f64)][..],
            ),
            (
                "across a block",
                "echo~",
                EventQuantum::FRAME,
                &[][..],
                &[(60_u64, 3.0_f64)][..],
            ),
            (
                "off the grid",
                "clock~",
                off_grid,
                &[][..],
                ticks.get(..).unwrap_or_default(),
            ),
        ] {
            let what = alloc::format!("{receiver}, {case}");
            let given = glided::<S>((source, receiver, quantum), (host, boxes), true, None);
            let replayed = glided::<S>(
                (source, receiver, EventQuantum::FRAME),
                (host, boxes),
                false,
                None,
            );
            let bits = |values: &[f64]| {
                values
                    .iter()
                    .map(|value| value.to_bits())
                    .collect::<Vec<_>>()
            };
            assert_eq!(bits(&given), bits(&replayed), "{what}: as host changes");
            let stepped = glided::<S>(
                (source, receiver, EventQuantum::FRAME),
                (host, boxes),
                false,
                Some(0),
            );
            assert_ne!(bits(&given), bits(&stepped), "{what}: a step is refused");
            anchors(&what, &given, boxes, (start, ramp));
        }
    }
}

/// The anchors of [`takes_the_own_ramp_in`]'s case `what`: in `given`, each ramp of `boxes`
/// from another value than its target is strictly between its ends at its second frame,
/// and, when no later event restarts it within the render, at its target at its last, a
/// ramp lasting `ramp` frames from `start`, the level's value before any.
fn anchors(what: &str, given: &[f64], boxes: Steps<'_>, (start, ramp): (f64, usize)) {
    // Each ramp from another value: the clock's later ticks set the level it holds.
    for &(frame, target) in boxes {
        let first = usize::try_from(frame).expect("a frame");
        let before = if first == 0 {
            start
        } else {
            at(given, first.saturating_sub(1))
        };
        if before.to_bits() == target.to_bits() {
            continue;
        }
        let second = at(given, first.saturating_add(1));
        let (low, high) = if before < target {
            (before, target)
        } else {
            (target, before)
        };
        assert!(
            low < second && second < high,
            "{what}: strictly between {before} and {target} at {}: {second}",
            first.saturating_add(1)
        );
        // A ramp no later event restarts, ending within the render: the clock's next
        // tick, 64 frames on, restarts the exponential one, 96 frames long, toward the
        // same target.
        let last = first.saturating_add(ramp).saturating_sub(1);
        let restarted = boxes.iter().any(|&(later, _)| {
            usize::try_from(later).is_ok_and(|later| first < later && later <= last)
        });
        if !restarted && last < GLIDED_FRAMES {
            assert_eq!(
                at(given, last).to_bits(),
                target.to_bits(),
                "{what}: the target at the ramp's last frame, {last}"
            );
        }
    }
}

#[test]
fn takes_a_continuous_parameter_s_own_ramp_for_a_box_event_in_either_precision() {
    takes_the_own_ramp_in::<Binary64>();
    takes_the_own_ramp_in::<Binary32>();
}

#[test]
fn refuses_a_cable_from_an_outlet_numbered_past_a_u16_and_builds_with_the_last() {
    // An outlet is numbered within a `u16`, the patch format's range: a box type built in
    // code may have more, whose cables a plan refuses, the box's own outlet notwithstanding,
    // while it builds with a cable from the last a `u16` numbers.
    let mut types = registry().to_vec();
    types.push(Spec::new(ObjectSpec::new::<Clock, 0>(
        "wide~",
        "sends one event a block, by one outlet of many",
        &[],
        &WIDE,
        &[],
        AlgorithmVersion::FIRST,
    )));
    let plan = |outlet: usize| {
        let patch = Patch::new(
            vec![node(1, "wide~"), node(2, "heard~"), node(3, "out~")],
            vec![
                Connection {
                    from: NodeId(1),
                    outlet,
                    to: NodeId(2),
                    inlet: Inlet::Port(0),
                },
                Connection {
                    from: NodeId(2),
                    outlet: 0,
                    to: NodeId(3),
                    inlet: Inlet::Port(0),
                },
            ],
        )
        .expect("a valid patch");
        Plan::<Binary64, Box<dyn BoxInstance<Binary64>>>::build_with(
            &patch,
            &types,
            SampleRate::new(48_000).expect("a rate"),
            crate::ExecutionMode::Offline,
            Delivery::default(),
            crate::EventBudget::COMMON,
        )
        .map(|_| ())
    };
    assert_eq!(plan(65_535), Ok(()), "the last outlet a u16 numbers");
    assert_eq!(
        plan(65_536),
        Err(CoreError::InvalidOutlet {
            node: NodeId(1),
            outlet: 65_536,
        }),
        "one past it, the box's own"
    );
}

/// An instance type that turns a refusal of the plan's values into NaN on every output from
/// then on: wrapping the instances a plan builds, a law comparing bits or asserting finite
/// output sees any value the plan hands a box that the box refuses, which the plan itself
/// discards uncounted ([`BoxInstance::receive`], [`BoxInstance::run_driven`],
/// [`BoxInstance::run_driven_events`]).
#[derive(Debug)]
struct Poisoning<I> {
    /// The instance the plan would hold.
    inner: I,
    /// Whether it refused values once.
    refused: bool,
}

impl<I> Poisoning<I> {
    /// Notes `taken`, then fills `outputs` with NaN once anything was refused.
    fn after<S: Sample, const N: usize>(&mut self, taken: bool, outputs: &mut [Block<S, N>]) {
        self.refused = self.refused || !taken;
        if self.refused {
            for output in outputs {
                output.fill(S::from_binary64(Binary64::new(f64::NAN)));
            }
        }
    }
}

impl<S: Sample, I: BoxInstance<S, N>, const N: usize> Object<S, N> for Poisoning<I> {
    fn process(&mut self, inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        self.inner.process(inputs, outputs);
        self.after(true, outputs);
    }

    fn process_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        self.inner.process_events(inputs, outputs, received, outbox);
        self.after(true, outputs);
    }
}

impl<S: Sample, I: BoxInstance<S, N>, const N: usize> BoxInstance<S, N> for Poisoning<I> {
    fn receive(&mut self, values: &crate::ParamValues) -> bool {
        let taken = self.inner.receive(values);
        self.refused = self.refused || !taken;
        taken
    }

    fn run_driven(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &crate::DrivenValues<N>,
    ) -> bool {
        let taken = self.inner.run_driven(inputs, outputs, values);
        self.after(taken, outputs);
        taken
    }

    fn run_driven_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &crate::DrivenValues<N>,
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) -> bool {
        let taken = self
            .inner
            .run_driven_events(inputs, outputs, values, received, outbox);
        self.after(taken, outputs);
        taken
    }
}

impl<S: Sample, I: crate::Dispatch<S, N>, const N: usize> crate::Dispatch<S, N> for Poisoning<I> {
    fn create(rate: SampleRate, values: &crate::ParamValues) -> Option<Self> {
        I::create(rate, values).map(|inner| Self {
            inner,
            refused: false,
        })
    }
}

/// The cheats [`Poisoning`] must show: an instance that refuses, writing nothing, the values
/// the plan hands it one way, as an instance of another box type would, and takes them the
/// two others: by [`BoxInstance::receive`] when `WAY` is [`RECEIVE`], by
/// [`BoxInstance::run_driven`] when it is [`RUN_DRIVEN`], by [`BoxInstance::run_driven_events`]
/// when it is [`RUN_DRIVEN_EVENTS`].
#[derive(Debug)]
struct Refusing<I, const WAY: u8>(I);

/// [`Refusing`] by [`BoxInstance::receive`].
const RECEIVE: u8 = 0;

/// [`Refusing`] by [`BoxInstance::run_driven`].
const RUN_DRIVEN: u8 = 1;

/// [`Refusing`] by [`BoxInstance::run_driven_events`].
const RUN_DRIVEN_EVENTS: u8 = 2;

impl<S: Sample, I: BoxInstance<S, N>, const N: usize, const WAY: u8> Object<S, N>
    for Refusing<I, WAY>
{
    fn process(&mut self, inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        self.0.process(inputs, outputs);
    }

    fn process_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        self.0.process_events(inputs, outputs, received, outbox);
    }
}

impl<S: Sample, I: BoxInstance<S, N>, const N: usize, const WAY: u8> BoxInstance<S, N>
    for Refusing<I, WAY>
{
    fn receive(&mut self, values: &crate::ParamValues) -> bool {
        WAY != RECEIVE && self.0.receive(values)
    }

    fn run_driven(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &crate::DrivenValues<N>,
    ) -> bool {
        WAY != RUN_DRIVEN && self.0.run_driven(inputs, outputs, values)
    }

    fn run_driven_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &crate::DrivenValues<N>,
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) -> bool {
        WAY != RUN_DRIVEN_EVENTS
            && self
                .0
                .run_driven_events(inputs, outputs, values, received, outbox)
    }
}

impl<S: Sample, I: crate::Dispatch<S, N>, const N: usize, const WAY: u8> crate::Dispatch<S, N>
    for Refusing<I, WAY>
{
    fn create(rate: SampleRate, values: &crate::ParamValues) -> Option<Self> {
        I::create(rate, values).map(Self)
    }
}

/// Four blocks at `hz` of a plan holding its instances as `I`: an echo (box 1) sending a host
/// event into the level of box 2, which the host also changes, and box 4, a level the host
/// alone changes, both read by the outputs (boxes 3 and 5), which sum into one channel. Box 2
/// runs by its driven event body in the first and third blocks and takes its values held in
/// the second and fourth; box 4 runs by its driven body in the third block alone and takes
/// its values held in the fourth. The channel's samples, block after block.
fn rendered_as<I: crate::Dispatch<Binary64>>(hz: u32) -> Vec<f64> {
    let cable = |from: u32, to: u32, inlet: Inlet| Connection {
        from: NodeId(from),
        outlet: 0,
        to: NodeId(to),
        inlet,
    };
    let patch = Patch::new(
        vec![
            node(1, "echo~"),
            node(2, "level~"),
            node(3, "out~"),
            node(4, "level~"),
            node(5, "out~"),
        ],
        vec![
            cable(1, 2, Inlet::Param("level".into())),
            cable(2, 3, Inlet::Port(0)),
            cable(4, 5, Inlet::Port(0)),
        ],
    )
    .expect("a valid patch");
    let mut plan = Plan::<Binary64, I>::build_with(
        &patch,
        &registry(),
        SampleRate::new(hz).expect("a rate of the matrix"),
        crate::ExecutionMode::Offline,
        Delivery::default(),
        crate::EventBudget::COMMON,
    )
    .expect("a valid plan");
    let level = |id: u32| plan.param(NodeId(id), "level").expect("a level");
    let (second, fourth) = (level(2), level(4));
    let block = u64::try_from(BLOCK_SIZE).expect("a block in frames");
    let third = block.saturating_mul(2);
    let given: [(Vec<Change>, Vec<HostEvent>); 4] = [
        (
            vec![Change::at(5, second, 1.0_f64, None)],
            vec![echoed(10, 3.0_f64)],
        ),
        (Vec::new(), Vec::new()),
        (
            vec![Change::at(third.saturating_add(30), fourth, -4.0_f64, None)],
            vec![echoed(third.saturating_add(40), 5.0_f64)],
        ),
        (Vec::new(), Vec::new()),
    ];
    assert_eq!(plan.channels(), 1, "one channel the outputs sum into");
    let mut out = vec![[Binary64::ZERO; BLOCK_SIZE]];
    let mut rendered = Vec::new();
    for (changes, events) in &given {
        let taken = plan.process_with(&mut out, changes, events);
        assert_eq!(
            (taken.changes, taken.events),
            (changes.len(), events.len()),
            "every change and event of the block taken"
        );
        rendered.extend(out.iter().flatten().map(|sample| sample.raw()));
    }
    rendered
}

#[test]
fn hands_each_box_only_values_it_takes_at_every_rate() {
    type Bare = Box<dyn BoxInstance<Binary64>>;
    // The plan discards whether an instance took the values it hands it: a box's driven
    // event body, its driven body and its values given after a driven block. Each instance
    // wrapped so that a refusal writes NaN from then on, every output is the one a plan of
    // the bare instances writes, bit for bit, and the levels decision 4 gives: none refused.
    let block = BLOCK_SIZE;
    let third = block.saturating_mul(2);
    let levels = |steps: &[(usize, f64)]| -> Vec<f64> {
        (0..block.saturating_mul(4))
            .map(|frame| {
                steps
                    .iter()
                    .rev()
                    .find(|&&(from, _)| from <= frame)
                    .map_or(0.0_f64, |&(_, level)| level)
            })
            .collect()
    };
    // Box 2's 1 from frame 5, 3 from 10 and 5 from 40 frames into the third block, plus
    // box 4's -4 from 30 frames into it.
    let expected = levels(&[
        (5, 1.0_f64),
        (10, 3.0_f64),
        (third.saturating_add(30), -1.0_f64),
        (third.saturating_add(40), 1.0_f64),
    ]);
    for hz in crate::tests::matrix_rates() {
        let bare = rendered_as::<Box<dyn BoxInstance<Binary64>>>(hz);
        let watched = rendered_as::<Poisoning<Box<dyn BoxInstance<Binary64>>>>(hz);
        let bits =
            |output: &[f64]| -> Vec<u64> { output.iter().map(|sample| sample.to_bits()).collect() };
        assert_eq!(
            bits(&watched),
            bits(&bare),
            "{hz} Hz, as the bare instances"
        );
        assert_eq!(watched, expected, "{hz} Hz, the levels");
        // The cheats, an instance refusing the values one way: NaN from the first block a box
        // is handed them that way, the second block's values held for box 2, the third's
        // driven body for box 4, the first's driven event body for box 2.
        let first_nan = |output: Vec<f64>| output.iter().position(|sample| sample.is_nan());
        assert_eq!(
            first_nan(rendered_as::<Poisoning<Refusing<Bare, RECEIVE>>>(hz)),
            Some(block),
            "{hz} Hz, refused when given after a driven block"
        );
        assert_eq!(
            first_nan(rendered_as::<Poisoning<Refusing<Bare, RUN_DRIVEN>>>(hz)),
            Some(third),
            "{hz} Hz, refused by the driven body"
        );
        assert_eq!(
            first_nan(rendered_as::<Poisoning<Refusing<Bare, RUN_DRIVEN_EVENTS>>>(
                hz
            )),
            Some(0),
            "{hz} Hz, refused by the driven event body"
        );
    }
}
