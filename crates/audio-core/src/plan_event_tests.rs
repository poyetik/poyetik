//! Tests of a plan's delivery of events: host events to event inlets, their cascade down
//! cables of events, refusals, lateness, a frame's capacity, a box's own emissions, a stopped
//! box, and the event bodies of a driven block.

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::delivery::Arena;
use crate::host::Raw as _;
use crate::{
    AlgorithmVersion, Arrival, BLOCK_SIZE, Binary64, Block, BoxInstance, Capability, Cause, Change,
    Connection, Create, Delivery, Driven, Driving, EventCapacity, EventOverflow, EventQuantum,
    EventReport, HostEvent, Inlet, Node, NodeId, Object, ObjectSpec, Outbox, ParamSpec, Patch,
    Plan, PortKind, PortSpec, Sample, SampleRate, Spec, Values,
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

/// The value of an event to which [`Tally`] also sends two of its own.
const OWN: f64 = 7.0_f64;

/// A box of one parameter whose event outlet echoes each event it receives; for an event of
/// [`OWN`], it also sends two events of its own; for a negative one, a second echo, past what
/// it declares, which stops it. Its signal outlet writes its parameter times the sum it
/// received.
#[derive(Debug)]
struct Tally {
    /// Its parameter.
    gain: f64,
    /// The sum of the values it received.
    sum: f64,
}

impl Tally {
    /// Runs a block, receiving `received` and sending through `outbox`.
    fn step<S: Sample, const N: usize>(
        &mut self,
        outputs: &mut [Block<S, N>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        let mut arrivals = received.iter().enumerate().peekable();
        for offset in 0..N {
            while let Some((index, arrival)) =
                arrivals.next_if(|(_, arrival)| arrival.offset() == offset)
            {
                let value = arrival.value();
                self.sum += value.raw();
                let _echoed = outbox.send(offset, 1, value, Cause::Received(index));
                if value.raw() < 0.0_f64 {
                    let _cheat = outbox.send(offset, 1, value, Cause::Received(index));
                }
                if value.raw().to_bits() == OWN.to_bits() {
                    for _ in 0..2_u8 {
                        let _own = outbox.send(offset, 1, value, Cause::Own);
                    }
                }
            }
            self.write(outputs, offset);
        }
    }

    /// Writes its signal at `offset`.
    fn write<S: Sample, const N: usize>(&self, outputs: &mut [Block<S, N>], offset: usize) {
        for sample in outputs
            .iter_mut()
            .filter_map(|output| output.get_mut(offset))
        {
            *sample = S::from_binary64(Binary64::new(self.gain * self.sum));
        }
    }
}

impl<S: Sample, const N: usize> Object<S, N> for Tally {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for offset in 0..N {
            self.write(outputs, offset);
        }
    }

    fn process_events(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        self.step(outputs, received, outbox);
    }
}

impl<S: Sample, const N: usize> Driven<S, N, 1> for Tally {
    fn set(&mut self, values: Values<1>) {
        let [gain] = values.get();
        self.gain = gain.raw();
    }

    fn process_driven(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        _: Driving<'_, N, 1>,
    ) {
        Object::<S, N>::process(self, inputs, outputs);
    }

    fn process_driven_events(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        _: Driving<'_, N, 1>,
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        self.step(outputs, received, outbox);
    }
}

impl Create<1> for Tally {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const EVENTS_PER_EVENT: u16 = 1;
    const EVENTS_PER_FRAME: u16 = 2;
    const PARAMS: &'static [ParamSpec; 1] = &[crate::param!("gain", "gain", 1.0, 0.0, 8.0)];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        values: Values<1>,
    ) -> impl Driven<S, N, 1> + 'static {
        let [gain] = values.get();
        Self {
            gain: gain.raw(),
            sum: 0.0,
        }
    }
}

/// A box of no parameter writing how many events it received so far.
#[derive(Debug)]
struct Sink(f64);

impl<S: Sample, const N: usize> Object<S, N> for Sink {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for output in outputs {
            output.fill(S::from_binary64(Binary64::new(self.0)));
        }
    }

    fn process_events(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[Arrival],
        _outbox: &mut Outbox<'_, N>,
    ) {
        let mut arrivals = received.iter().peekable();
        for offset in 0..N {
            while arrivals
                .next_if(|arrival| arrival.offset() == offset)
                .is_some()
            {
                self.0 += 1.0_f64;
            }
            for sample in outputs
                .iter_mut()
                .filter_map(|output| output.get_mut(offset))
            {
                *sample = S::from_binary64(Binary64::new(self.0));
            }
        }
    }
}

impl Create<0> for Sink {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self(0.0)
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
fn registry() -> [Spec; 4] {
    [
        Spec::new(ObjectSpec::new::<Tally, 1>(
            "still~",
            "a tally of no event port",
            &[],
            &[SIGNAL],
            &[],
            AlgorithmVersion::FIRST,
        )),
        Spec::new(ObjectSpec::new::<Tally, 1>(
            "tally~",
            "echoes events",
            &[EVENTS],
            &[SIGNAL, EVENTS],
            &[],
            AlgorithmVersion::FIRST,
        )),
        Spec::new(ObjectSpec::new::<Sink, 0>(
            "sink~",
            "counts events",
            &[EVENTS],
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

/// The plan of box 1, a `tally~`, echoing into box 2, a `sink~`, read by box 3, the output,
/// beside box 4, a `still~`, delivering as `delivery` sets.
fn plan(delivery: Delivery) -> Plan<Binary64, Box<dyn BoxInstance<Binary64>>> {
    plan_on(delivery, EventQuantum::FRAME)
}

/// [`plan`], its host's events acting on `quantum`.
fn plan_on(
    delivery: Delivery,
    quantum: EventQuantum,
) -> Plan<Binary64, Box<dyn BoxInstance<Binary64>>> {
    let node = |id: u32, kind: &str| Node {
        id: NodeId(id),
        kind: String::from(kind),
        params: BTreeMap::new(),
    };
    let wire = |from: u32, outlet: usize, to: u32| Connection {
        from: NodeId(from),
        outlet,
        to: NodeId(to),
        inlet: Inlet::Port(0),
    };
    let patch = Patch::new(
        vec![
            node(1, "tally~"),
            node(2, "sink~"),
            node(3, "out~"),
            node(4, "still~"),
        ],
        vec![wire(1, 1, 2), wire(2, 0, 3)],
    )
    .expect("a valid patch")
    .quantized(quantum);
    Plan::build_with(
        &patch,
        &registry(),
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        delivery,
    )
    .expect("a valid plan")
}

/// A host event of `value` to inlet `inlet` of box `node` at `frame`.
fn host(frame: u64, node: u32, inlet: usize, value: f64) -> HostEvent {
    HostEvent::at(frame, NodeId(node), inlet, Binary64::new(value))
}

/// The next block of `plan` given `events`, as the sink's counts, with how many events it
/// took.
fn render(
    plan: &mut Plan<Binary64, Box<dyn BoxInstance<Binary64>>>,
    changes: &[Change],
    events: &[HostEvent],
) -> (Vec<f64>, usize) {
    let mut out = vec![[Binary64::ZERO; BLOCK_SIZE]];
    let (_, given) = plan.process_with(&mut out, changes, events);
    (
        out.iter().flatten().map(|sample| sample.raw()).collect(),
        given,
    )
}

/// `count` from frame `from` on, and `before` until it.
fn step_at(before: f64, from: usize, count: f64) -> Vec<f64> {
    (0..BLOCK_SIZE)
        .map(|frame| if frame < from { before } else { count })
        .collect()
}

/// A report of capacity 3 and worst case 3, the plan's, counting `counted`.
fn report(counted: impl FnOnce(&mut EventReport)) -> EventReport {
    let mut report = EventReport {
        capacity: 3,
        worst_case: 3,
        ..EventReport::default()
    };
    counted(&mut report);
    report
}

#[test]
fn delivers_host_events_down_their_cables_at_their_frames() {
    let mut plan = plan(Delivery::default());
    let block = u64::try_from(BLOCK_SIZE).expect("a block fits");
    let events = [
        host(3, 1, 0, 2.0),
        host(5, 1, 0, 2.0),
        host(block + 1, 1, 0, 2.0),
    ];
    let (first, given) = render(&mut plan, &[], &events);
    let mut expected = step_at(0.0, 3, 1.0);
    expected
        .iter_mut()
        .skip(5)
        .for_each(|count| *count = 2.0_f64);
    assert_eq!((first, given), (expected, 2), "the two of the first block");
    let (second, taken) = render(&mut plan, &[], events.get(2..).unwrap_or_default());
    assert_eq!(
        (second, taken),
        (step_at(2.0, 1, 3.0), 1),
        "the third, at its frame"
    );
    // One host event per event inlet per frame, echoed once, and two own: three.
    assert_eq!(plan.event_report(), report(|_| ()));
}

#[test]
fn refuses_a_host_event_to_no_event_inlet_and_delivers_a_late_one_at_once() {
    let mut plan = plan(Delivery::default());
    let refused = [
        host(0, 3, 0, 1.0),
        host(0, 9, 0, 1.0),
        host(0, 1, 4, 1.0),
        host(0, 2, 0, 1.0),
    ];
    let (first, given) = render(&mut plan, &[], &refused);
    assert_eq!((first, given), (step_at(0.0, 0, 1.0), 4), "the sink's own");
    let (second, _) = render(&mut plan, &[], &[host(1, 2, 0, 1.0)]);
    assert_eq!(
        second,
        step_at(1.0, 0, 2.0),
        "late, at the block's first frame"
    );
    assert_eq!(
        plan.event_report(),
        report(|counted| (counted.refused, counted.late) = (3, 1))
    );
}

/// The counts of `plan`'s report: deferred, dropped, overloaded.
fn overflowed(plan: &Plan<Binary64, Box<dyn BoxInstance<Binary64>>>) -> (u64, u64, u64) {
    let report = plan.event_report();
    (report.deferred, report.dropped, report.overloaded)
}

/// Two host events to the tally at `frame`.
fn two(frame: u64) -> [HostEvent; 2] {
    [host(frame, 1, 0, 2.0), host(frame, 1, 0, 2.0)]
}

/// A capacity of 1, overflowing as `overflow`, deferring at most `longest` microseconds.
const fn limited(overflow: EventOverflow, longest: u32) -> Delivery {
    Delivery::of(EventCapacity::Fixed(1), overflow, longest)
}

#[test]
fn defers_past_a_frame_s_capacity_to_the_next_frame_and_block() {
    let last = u64::try_from(BLOCK_SIZE - 1).expect("a block fits");
    let mut plan = plan(limited(EventOverflow::Defer, 1_000));
    let mut expected = step_at(0.0, 3, 1.0);
    expected
        .iter_mut()
        .skip(4)
        .for_each(|count| *count = 2.0_f64);
    assert_eq!(
        render(&mut plan, &[], &two(3)).0,
        expected,
        "the second echo next"
    );
    assert_eq!(
        render(&mut plan, &[], &two(last + 1 + last)).0,
        step_at(2.0, BLOCK_SIZE - 1, 3.0),
        "one at the block's last frame"
    );
    assert_eq!(
        render(&mut plan, &[], &[]).0,
        step_at(4.0, 0, 4.0),
        "the other carried into the next block's first"
    );
    let report = plan.event_report();
    assert_eq!(
        (report.capacity, report.worst_case),
        (1, 3),
        "a fixed capacity, the worst case reported"
    );
    assert_eq!(overflowed(&plan), (2, 0, 0));
}

#[test]
fn drops_past_a_frame_s_capacity_or_overloads_past_the_deferral() {
    let mut dropping = plan(limited(EventOverflow::Drop, 1_000));
    assert_eq!(render(&mut dropping, &[], &two(3)).0, step_at(0.0, 3, 1.0));
    assert_eq!(overflowed(&dropping), (0, 1, 0), "the second echo dropped");
    let mut tired = plan(limited(EventOverflow::Defer, 0));
    assert_eq!(render(&mut tired, &[], &two(3)).0, step_at(0.0, 3, 1.0));
    assert_eq!(
        overflowed(&tired),
        (0, 0, 1),
        "no deferral allowed: an overload"
    );
}

#[test]
fn delivers_a_box_s_own_events_after_its_answers_and_stops_a_cheat() {
    let mut plan = plan(Delivery::default());
    let (block, _) = render(&mut plan, &[], &[host(2, 1, 0, OWN), host(4, 1, 0, -1.0)]);
    let mut expected = step_at(0.0, 2, 3.0);
    expected
        .iter_mut()
        .skip(4)
        .for_each(|count| *count = 4.0_f64);
    assert_eq!(block, expected, "the echo and two own, then one echo kept");
    assert_eq!(plan.event_report(), report(|counted| counted.stopped = 1));
}

#[test]
fn delivers_events_through_the_driven_bodies_of_a_driven_block() {
    let mut plan = plan(Delivery::default());
    let gain = plan.param(NodeId(1), "gain").expect("its parameter");
    let still = plan.param(NodeId(4), "gain").expect("its parameter");
    // Ramped, so that the block is driven, for a box of events and one of none.
    let changes = [
        Change::at(0, gain, 2.0, Some(1_000)),
        Change::at(0, still, 2.0, Some(1_000)),
    ];
    let (block, taken) = render(&mut plan, &changes, &[host(6, 1, 0, 1.0)]);
    assert_eq!((block, taken), (step_at(0.0, 6, 1.0), 1));
    assert_eq!(plan.event_report(), report(|_| ()));
}

/// `plan`'s delivery, which every plan of these tests has.
fn delivery(
    plan: &mut Plan<Binary64, Box<dyn BoxInstance<Binary64>>>,
) -> &mut crate::delivery::Events {
    plan.events.as_mut().expect("a plan of event cables")
}

#[test]
fn overloads_what_sends_past_the_arena_s_room() {
    // Room for the host's event alone: its echo's path past it, and its two own events' roots.
    let mut plan = plan(Delivery::default());
    delivery(&mut plan).arena = Arena::with_room(1);
    delivery(&mut plan).spare = Arena::with_room(1);
    assert_eq!(
        render(&mut plan, &[], &[host(2, 1, 0, OWN)]).0,
        step_at(0.0, 0, 0.0)
    );
    assert_eq!(overflowed(&plan), (0, 0, 3));
}

#[test]
fn overloads_what_sends_past_the_pending_room() {
    // Room for one pending event: the host's, then the echo; the two own past it.
    let mut plan = plan(Delivery::default());
    delivery(&mut plan).pending = Vec::with_capacity(1);
    assert_eq!(
        render(&mut plan, &[], &[host(2, 1, 0, OWN)]).0,
        step_at(0.0, 2, 1.0)
    );
    assert_eq!(overflowed(&plan), (0, 0, 2));
    // No room at all: the host's event refused.
    delivery(&mut plan).pending = Vec::new();
    let _rendered: (Vec<f64>, usize) = render(&mut plan, &[], &[host(0, 1, 0, 1.0)]);
    assert_eq!(plan.event_report().refused, 1);
}

#[test]
fn overloads_what_it_carries_past_the_next_block_s_room() {
    let last = u64::try_from(BLOCK_SIZE - 1).expect("a block fits");
    for (arena, pending) in [(0, 64), (64, 0)] {
        let mut plan = plan(limited(EventOverflow::Defer, 1_000));
        let _rendered: (Vec<f64>, usize) = render(&mut plan, &[], &two(last));
        assert_eq!(overflowed(&plan), (1, 0, 0), "one carried");
        // The next block's arena is this one's spare.
        delivery(&mut plan).spare = Arena::with_room(arena);
        delivery(&mut plan).pending = Vec::with_capacity(pending);
        assert_eq!(
            render(&mut plan, &[], &[]).0,
            step_at(1.0, 0, 1.0),
            "arena {arena}, pending {pending}: lost"
        );
        assert_eq!(
            overflowed(&plan),
            (1, 0, 1),
            "arena {arena}, pending {pending}"
        );
    }
}

#[test]
fn runs_no_box_that_takes_and_sends_no_event() {
    let mut plan = plan(Delivery::default());
    let mut ran = false;
    // The output box, by its place in execution order.
    let place = plan
        .execution_order()
        .position(|node| node == NodeId(3))
        .and_then(|place| u32::try_from(place).ok())
        .expect("the output box");
    delivery(&mut plan).run::<BLOCK_SIZE>(place, (0, 128), |_, _| ran = true);
    assert!(!ran, "not run");
}

#[test]
fn delivers_a_host_event_at_the_frame_it_acts_at_on_the_quantum() {
    let quantum = EventQuantum::of(16).expect("a grid");
    let mut plan = plan_on(Delivery::default(), quantum);
    let start = u64::try_from(BLOCK_SIZE).expect("a frame");
    // At frame 5, acting at 16; at 4 frames before the next block, acting at its first: kept
    // for it, then delivered there on time.
    let events = [host(5, 1, 0, 1.0_f64), host(start - 4, 1, 0, 1.0_f64)];
    assert_eq!(
        render(&mut plan, &[], &events),
        (step_at(0.0_f64, 16, 1.0_f64), 1)
    );
    assert_eq!(
        render(&mut plan, &[], events.get(1..).unwrap_or_default()),
        (step_at(1.0_f64, 0, 2.0_f64), 1)
    );
    assert_eq!(plan.event_report(), report(|_| {}));
}
