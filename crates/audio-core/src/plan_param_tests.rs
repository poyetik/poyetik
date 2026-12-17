//! Tests of a plan's delivery of events into a parameter (#12 step 54): each event a change
//! of the parameter at its exact frame, through the parameter's boundary, after the host's
//! changes of its frame, whatever the patch's event quantum.

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::host::Raw as _;
use crate::{
    AlgorithmVersion, Arrival, BLOCK_SIZE, Binary64, Block, BoxInstance, Capability, Cause, Change,
    Connection, CoreError, Create, Delivery, Driven, Driving, EventCapacity, EventQuantum,
    EventReport, HostEvent, Inlet, Node, NodeId, Object, ObjectSpec, Outbox, ParamKind, ParamSpec,
    Patch, Plan, PortKind, PortSpec, Sample, SampleRate, Spec, Values,
};

/// A signal port.
const SIGNAL: PortSpec = PortSpec {
    name: Cow::Borrowed("x"),
    description: Cow::Borrowed("test signal"),
    kind: PortKind::Signal,
};

/// An event port.
const EVENTS: PortSpec = PortSpec {
    name: Cow::Borrowed("e"),
    description: Cow::Borrowed("test events"),
    kind: PortKind::Event,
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
            let _sent = outbox.send(arrival.offset(), 0, arrival.value(), Cause::Received(index));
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
        let _sent = outbox.send(TICK, 0, Binary64::new(TICKED), Cause::Own);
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

/// An output box of one inlet.
#[derive(Debug)]
struct Out;

impl<S: Sample, const N: usize> Object<S, N> for Out {
    fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
}

impl Create<0> for Out {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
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
    let node = |id: u32, kind: &str| Node {
        id: NodeId(id),
        kind: String::from(kind),
        params: BTreeMap::new(),
    };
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
        Delivery {
            capacity: EventCapacity::Fixed(3),
            ..Delivery::default()
        },
    )
    .expect("a valid plan")
}

/// The plan of an echo (box 1) sending into parameter `param` of a `pair~` of `inlets` signal
/// inlets (box 2), read by the output (box 3).
fn pair_plan(
    inlets: usize,
    param: &str,
) -> Result<Plan<Binary64, Box<dyn BoxInstance<Binary64>>>, CoreError> {
    let node = |id: u32, kind: &str| Node {
        id: NodeId(id),
        kind: String::from(kind),
        params: BTreeMap::new(),
    };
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
        vec![node(1, "echo~"), node(2, "pair~"), node(3, "out~")],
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
    // Held into the next block, and counted as box events, nothing deferred or refused.
    assert_eq!(render(&mut plan, &[], &[]), levels(&[(0, -5.0_f64)]));
    assert_eq!(
        plan.event_report(),
        EventReport {
            capacity: plan.event_report().capacity,
            worst_case: plan.event_report().worst_case,
            ..EventReport::default()
        }
    );
}

#[test]
fn takes_an_event_into_a_parameter_through_the_parameter_s_boundary() {
    let mut plan = plan("echo~", EventQuantum::FRAME);
    // Clamped to the range, one not finite ignored, one below 2^-126 a zero of its sign.
    let events = [
        echoed(10, 50.0_f64),
        echoed(20, f64::NAN),
        echoed(30, -1.0e-320_f64),
        echoed(40, -50.0_f64),
    ];
    let block = render(&mut plan, &[], &events);
    assert_eq!(
        block,
        levels(&[(10, 8.0_f64), (30, -0.0_f64), (40, -8.0_f64)])
    );
    assert_eq!(
        block
            .get(30..40)
            .map(|zeros| zeros.iter().all(|zero| zero.is_sign_negative())),
        Some(true)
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
                node: NodeId(2),
                inlet: Inlet::Param(param.into()),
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
