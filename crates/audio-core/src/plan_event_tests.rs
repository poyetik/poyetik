//! Tests of a plan's delivery of events: host events to event inlets, their cascade down
//! cables of events, refusals, lateness, a frame's capacity, a box's own sends, a stopped
//! box, and the event bodies of a driven block.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use super::tests::{EVENTS, Out, SIGNAL, node, wire};
use crate::delivery::{Arena, Bounded};
use crate::host::Raw as _;
use crate::tests::splitmix::Draws;
use crate::{
    AlgorithmVersion, Arrival, BLOCK_SIZE, Binary64, Block, BoxInstance, Breach, Capability, Cause,
    Change, Connection, CoreError, Create, Delivery, Driven, Driving, EventBudget, EventCapacity,
    EventOverflow, EventQuantum, EventReport, HostEvent, Inlet, Node, NodeId, Object, ObjectSpec,
    Outbox, ParamSpec, PastBudget, Patch, Plan, PortSpec, Sample, SampleRate, Sent, Spec, Values,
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
                arrivals.next_if(|(_, arrival)| arrival.offset() == crate::tests::narrow(offset))
            {
                let value = arrival.value();
                self.sum += value.raw();
                let _echoed = outbox.send(
                    crate::tests::narrow(offset),
                    1,
                    value,
                    Cause::Received(crate::tests::narrow(index)),
                );
                if value.raw() < 0.0_f64 {
                    let _cheat = outbox.send(
                        crate::tests::narrow(offset),
                        1,
                        value,
                        Cause::Received(crate::tests::narrow(index)),
                    );
                }
                if value.raw().to_bits() == OWN.to_bits() {
                    for _ in 0..2_u8 {
                        let _own = outbox.send(crate::tests::narrow(offset), 1, value, Cause::Own);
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
                .next_if(|arrival| arrival.offset() == crate::tests::narrow(offset))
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

/// A box of no inlet sending one event of its own at every frame, down an outlet a test may
/// leave without a cable.
#[derive(Debug)]
struct Metro;

impl<S: Sample, const N: usize> Object<S, N> for Metro {
    fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}

    fn process_events(
        &mut self,
        _inputs: &[Block<S, N>],
        _outputs: &mut [Block<S, N>],
        _received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        for offset in 0..N {
            let _sent = outbox.send(
                crate::tests::narrow(offset),
                0,
                Binary64::new(1.0),
                Cause::Own,
            );
        }
    }
}

impl Create<0> for Metro {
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

/// A box answering each event it receives at its block's last frame, away from its cause's.
#[derive(Debug)]
struct Late;

impl<S: Sample, const N: usize> Object<S, N> for Late {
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
                crate::tests::narrow(N.saturating_sub(1)),
                0,
                arrival.value(),
                Cause::Received(crate::tests::narrow(index)),
            );
        }
    }
}

impl Create<0> for Late {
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

/// A box delaying each event it receives by one frame, across blocks too: lawfully, as one of
/// its own it declares per frame.
#[derive(Debug)]
struct Hold(Option<Binary64>);

impl<S: Sample, const N: usize> Object<S, N> for Hold {
    fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}

    fn process_events(
        &mut self,
        _inputs: &[Block<S, N>],
        _outputs: &mut [Block<S, N>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        let mut arrivals = received.iter().peekable();
        for offset in 0..N {
            if let Some(held) = self.0.take() {
                let _sent = outbox.send(crate::tests::narrow(offset), 0, held, Cause::Own);
            }
            if let Some(arrival) =
                arrivals.next_if(|arrival| arrival.offset() == crate::tests::narrow(offset))
            {
                self.0 = Some(arrival.value());
            }
        }
    }
}

impl Create<0> for Hold {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const EVENTS_PER_FRAME: u16 = 1;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self(None)
    }
}

/// A box of two event inlets writing the last value it received, so that a test sees the
/// order of a frame's events.
#[derive(Debug)]
struct Last(f64);

impl<S: Sample, const N: usize> Object<S, N> for Last {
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
            while let Some(arrival) =
                arrivals.next_if(|arrival| arrival.offset() == crate::tests::narrow(offset))
            {
                self.0 = arrival.value().raw();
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

impl Create<0> for Last {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self(0.0)
    }
}

/// The box types of these tests.
fn registry() -> [Spec; 8] {
    [
        Spec::new(ObjectSpec::new::<Late, 0>(
            "late~",
            "answers each event at its block's last frame",
            &[EVENTS],
            &[EVENTS],
            &[],
            AlgorithmVersion::FIRST,
        )),
        Spec::new(ObjectSpec::new::<Hold, 0>(
            "hold~",
            "sends each event one frame later, as its own",
            &[EVENTS],
            &[EVENTS],
            &[],
            AlgorithmVersion::FIRST,
        )),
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
            "echoes the events of either inlet",
            &[EVENTS, EVENTS],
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
        Spec::new(ObjectSpec::new::<Metro, 0>(
            "metro~",
            "sends an event every frame",
            &[],
            &[EVENTS],
            &[],
            AlgorithmVersion::FIRST,
        )),
        Spec::new(ObjectSpec::new::<Last, 0>(
            "last~",
            "writes the last value it received",
            &[EVENTS, EVENTS],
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
    let patch = Patch::new(
        vec![
            node(1, "tally~"),
            node(2, "sink~"),
            node(3, "out~"),
            node(4, "still~"),
        ],
        vec![wire(1, 1, 2, 0), wire(2, 0, 3, 0)],
    )
    .expect("a valid patch")
    .quantized(quantum);
    Plan::build_with(
        &patch,
        &registry(),
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        delivery,
        EventBudget::COMMON,
    )
    .expect("a valid plan")
}

/// A host event of `value` to inlet `inlet` of box `node` at `frame`.
fn host(frame: u64, node: u32, inlet: u16, value: f64) -> HostEvent {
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
    let given = plan.process_with(&mut out, changes, events).events;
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

/// A report of capacity 4 and worst case 4, the plan's, counting `counted`.
fn report(counted: impl FnOnce(&mut EventReport)) -> EventReport {
    let mut report = EventReport {
        capacity: 4,
        worst_case: 4,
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
    // One host event per event inlet per frame into the tally's two, each echoed once, and two
    // own: four.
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

/// Two host events to the tally at `frame`, one into each of its inlets.
fn two(frame: u64) -> [HostEvent; 2] {
    [host(frame, 1, 0, 2.0), host(frame, 1, 1, 2.0)]
}

/// A capacity of 1, overflowing as `overflow`, deferring at most `longest` microseconds.
fn limited(overflow: EventOverflow, longest: u32) -> Delivery {
    Delivery::of(EventCapacity::Fixed(1), overflow, longest).expect("within its ranges")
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
        (1, 4),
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
fn refuses_a_host_event_past_one_per_event_inlet_per_frame() {
    let mut plan = plan(Delivery::default());
    let block = u64::try_from(BLOCK_SIZE).expect("a block fits");
    // At frame 3, one into each inlet and a second into the first, refused; one at frame 4.
    let first = [
        host(3, 1, 0, 1.0),
        host(3, 1, 0, 1.0),
        host(3, 1, 1, 1.0),
        host(4, 1, 0, 1.0),
    ];
    let mut expected = step_at(0.0, 3, 2.0);
    expected
        .iter_mut()
        .skip(4)
        .for_each(|count| *count = 3.0_f64);
    assert_eq!(render(&mut plan, &[], &first), (expected, 4));
    assert_eq!(plan.event_report(), report(|counted| counted.refused = 1));
    // Two given after one at frame 5, both acting at it: the first inlet's refused, which took
    // one at that frame, the second's kept.
    let second = [
        host(block + 5, 1, 0, 1.0),
        host(block + 2, 1, 0, 1.0),
        host(block + 2, 1, 1, 1.0),
    ];
    let next = step_at(3.0, 5, 5.0);
    assert_eq!(render(&mut plan, &[], &second), (next, 3));
    assert_eq!(plan.event_report(), report(|counted| counted.refused = 2));
}

#[test]
fn refuses_late_host_events_past_one_per_event_inlet_at_the_block_s_first_frame() {
    let mut plan = plan(Delivery::default());
    let block = u64::try_from(BLOCK_SIZE).expect("a block fits");
    let _first: (Vec<f64>, usize) = render(&mut plan, &[], &[]);
    // Three late, all acting at the block's first frame: one taken, counted late, the two
    // refused counted refused alone (finding C56 of the deep review of block 4 part 3); one
    // on time next.
    let events = [
        host(1, 1, 0, 1.0),
        host(2, 1, 0, 1.0),
        host(3, 1, 0, 1.0),
        host(block + 1, 1, 0, 1.0),
    ];
    assert_eq!(render(&mut plan, &[], &events), (step_at(1.0, 1, 2.0), 4));
    assert_eq!(
        plan.event_report(),
        report(|counted| (counted.refused, counted.late) = (2, 1))
    );
}

/// The worst case `delivery_of` reports for a chain of `count` tallies, each one's events
/// cabled into both inlets of the next.
fn chain_worst_case(count: u32) -> u64 {
    let tally = registry().get(3).cloned().expect("the tally");
    let specs: Vec<Spec> = (0..count).map(|_| Spec::clone(&tally)).collect();
    let order: Vec<NodeId> = (1..=count).map(NodeId).collect();
    let cables: Vec<crate::delivery::EventCable> = (1..count)
        .flat_map(|id| [0, 1].map(|inlet| (NodeId(id), 1, NodeId(id.saturating_add(1)), inlet)))
        .collect();
    let delivery =
        Delivery::of(EventCapacity::Fixed(0), EventOverflow::Drop, 0).expect("within its ranges");
    crate::delivery::delivery_of(
        &specs,
        &order,
        &cables,
        (delivery, EventBudget::COMMON),
        (48_000, 1),
        &mut || Ok(()),
    )
    .expect("a delivery in its budget")
    .expect("a delivery")
    .flow
    .report
    .worst_case
}

#[test]
fn counts_a_parameter_s_events_once_never_as_heard() {
    // Three tallies: the first's events into the second's parameter (its inlet 2, after its
    // two event inlets), the second's into the third. The first, hearing the host's event into
    // each inlet, sends 1 * 2 + 2 = 4 into the parameter, counted once; the second never
    // answers them, hearing the host's two alone, and sends 4 to the third: 8, the host's
    // removed (finding C74 of the deep review of block 4 part 3).
    let tally = registry().get(3).cloned().expect("the tally");
    let specs: Vec<Spec> = (0_u8..3).map(|_| Spec::clone(&tally)).collect();
    let order: Vec<NodeId> = (1..=3).map(NodeId).collect();
    // Under a fixed capacity, which ignores the worst case, and under the default, whose
    // capacity is the worst case below the ceiling (finding C16 of the same review).
    for (delivery, capacity) in [
        (
            Delivery::of(EventCapacity::Fixed(0), EventOverflow::Drop, 0)
                .expect("within its ranges"),
            [0, 0],
        ),
        (Delivery::default(), [8, 12]),
    ] {
        let worst = |cables: &[crate::delivery::EventCable]| {
            let report = crate::delivery::delivery_of(
                &specs,
                &order,
                cables,
                (delivery, EventBudget::COMMON),
                (48_000, 1),
                &mut || Ok(()),
            )
            .expect("a delivery in its budget")
            .expect("a delivery")
            .flow
            .report;
            (report.worst_case, report.capacity)
        };
        assert_eq!(
            worst(&[(NodeId(1), 1, NodeId(2), 2), (NodeId(2), 1, NodeId(3), 0)]),
            (8, capacity[0]),
            "into a parameter under {delivery:?}"
        );
        // The control: the same cable into an event inlet, heard and answered, 4 + 8.
        assert_eq!(
            worst(&[(NodeId(1), 1, NodeId(2), 0), (NodeId(2), 1, NodeId(3), 0)]),
            (12, capacity[1]),
            "into an event inlet under {delivery:?}"
        );
    }
}

#[test]
fn reports_a_saturated_worst_case_as_saturated() {
    // Two: the first hears the host's event into each inlet and sends two own, 2 + 2 down
    // each of its two cables.
    assert_eq!(chain_worst_case(2), 8, "counted, the host's removed");
    // Each tally doubling what the last sent: past 2^64 well before the sixty-fourth.
    assert_eq!(chain_worst_case(64), u64::MAX, "saturated, never lowered");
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
    assert_eq!(
        plan.event_report(),
        report(|counted| {
            counted.stopped = 1;
            counted.first_stop = Some(crate::FirstStop {
                node: NodeId(1),
                frame: 0,
                refusal: Breach::OverDeclared,
            });
        }),
        "a second echo of the negative event, past the one it declares"
    );
}

/// A box of one event inlet and a continuous gain, writing at each frame how many events it
/// received so far in its block times its gain: its steady event body by the gain it holds,
/// its driven event body by the gain at each frame, so that a ramped block tells which body
/// rendered it (finding C51 of the deep review of the event delivery).
#[derive(Debug)]
struct Ramped(f64);

impl Ramped {
    /// Writes into `outputs` the count of `received` up to each frame times `gains` there.
    fn write<S: Sample, const N: usize>(
        outputs: &mut [Block<S, N>],
        received: &[Arrival],
        gains: impl Fn(usize) -> f64,
    ) {
        for (frame, gain) in (0..N).map(|frame| (frame, gains(frame))) {
            let count = received
                .iter()
                .filter(|arrival| arrival.offset() <= crate::tests::narrow(frame))
                .count();
            let value = f64::from(u32::try_from(count).unwrap_or(u32::MAX)) * gain;
            for output in outputs.iter_mut() {
                if let Some(sample) = output.get_mut(frame) {
                    *sample = S::from_binary64(Binary64::new(value));
                }
            }
        }
    }
}

impl<S: Sample, const N: usize> Object<S, N> for Ramped {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        Self::write(outputs, &[], |_| self.0);
    }

    fn process_events(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[Arrival],
        _outbox: &mut Outbox<'_, N>,
    ) {
        Self::write(outputs, received, |_| self.0);
    }
}

impl<S: Sample, const N: usize> Driven<S, N, 1> for Ramped {
    fn set(&mut self, values: Values<1>) {
        let [gain] = values.get();
        self.0 = gain.raw();
    }

    fn process_driven(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        driving: Driving<'_, N, 1>,
    ) {
        let [gains] = driving.blocks();
        Self::write(outputs, &[], |frame| {
            gains.get(frame).map_or(0.0_f64, |gain| gain.raw())
        });
    }

    fn process_driven_events(
        &mut self,
        _inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        driving: Driving<'_, N, 1>,
        received: &[Arrival],
        _outbox: &mut Outbox<'_, N>,
    ) {
        let [gains] = driving.blocks();
        Self::write(outputs, received, |frame| {
            gains.get(frame).map_or(0.0_f64, |gain| gain.raw())
        });
    }
}

impl Create<1> for Ramped {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 1] = &[crate::param!(
        "gain",
        "gain",
        1.0,
        0.0,
        8.0,
        crate::ParamKind::linear(1_000)
    )];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        values: Values<1>,
    ) -> impl Driven<S, N, 1> + 'static {
        let [gain] = values.get();
        Self(gain.raw())
    }
}

#[test]
fn renders_a_ramped_block_by_the_driven_event_body() {
    // A ramp of the gain from 1 to 2 over its own 1 ms, from frame 0, and one host event at
    // frame 6: the driven event body writes the event times the gain at each frame, the
    // steady one would write the gain it held, 1 (finding C51 of the deep review of the event
    // delivery). The gain at each frame is computed apart, at every rate of the matrix, where
    // the ramp's length in frames changes it: decision 5's ramp of round(hz / 1000) frames,
    // a tie away from zero, whose frame k is 1 + 1 · (k / length), each operation rounded
    // once (the product by 1 exact), and its target from its length on; a sample takes the
    // ramp's value at the frame after it.
    let mut types = registry().to_vec();
    types.push(Spec::new(ObjectSpec::new::<Ramped, 1>(
        "ramped~",
        "its events counted times its gain",
        &[EVENTS],
        &[SIGNAL],
        &[],
        AlgorithmVersion::FIRST,
    )));
    let patch = Patch::new(
        vec![node(1, "ramped~"), node(2, "out~")],
        vec![wire(1, 0, 2, 0)],
    )
    .expect("a valid patch");
    let rates = crate::tests::matrix_rates();
    assert!(rates.len() >= 2, "{rates:?}");
    for hz in rates {
        let mut plan: Plan<Binary64, Box<dyn BoxInstance<Binary64>>> = Plan::build_with(
            &patch,
            &types,
            SampleRate::new(hz).expect("a valid rate"),
            crate::ExecutionMode::Offline,
            Delivery::default(),
            EventBudget::COMMON,
        )
        .expect("a valid plan");
        let gain = plan.param(NodeId(1), "gain").expect("its gain");
        let mut out = vec![[Binary64::ZERO; BLOCK_SIZE]];
        let _taken = plan.process_with(
            &mut out,
            &[Change::at(0, gain, 2.0, None)],
            &[host(6, 1, 0, 1.0)],
        );
        let written: Vec<u64> = out
            .iter()
            .flatten()
            .map(|sample| sample.raw().to_bits())
            .collect();
        let length = hz.saturating_add(500) / 1_000;
        let expected: Vec<u64> = (0..u32::try_from(BLOCK_SIZE).expect("a block in u32"))
            .map(|frame| {
                let next = frame.saturating_add(1);
                let level = if next >= length {
                    2.0_f64
                } else {
                    1.0_f64 + f64::from(next) / f64::from(length)
                };
                if frame < 6 { 0.0_f64 } else { level }.to_bits()
            })
            .collect();
        assert_eq!(written, expected, "at {hz} Hz, a ramp of {length} frames");
    }
}

#[test]
fn delivers_events_in_a_driven_block() {
    let mut plan = plan(Delivery::default());
    let gain = plan.param(NodeId(1), "gain").expect("its parameter");
    let still = plan.param(NodeId(4), "gain").expect("its parameter");
    // Ramped, so that the block is driven, for a box of events and one of none. The tally's
    // two event bodies render alike, so this holds the delivery alone:
    // `renders_a_ramped_block_by_the_driven_event_body` tells which body ran.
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
    delivery(&mut plan).flow.arena = Arena::with_room(1).expect("a room");
    delivery(&mut plan).flow.spare = Arena::with_room(1).expect("a room");
    assert_eq!(
        render(&mut plan, &[], &[host(2, 1, 0, OWN)]).0,
        step_at(0.0, 0, 0.0)
    );
    assert_eq!(overflowed(&plan), (0, 0, 3));
}

#[test]
fn makes_no_path_for_a_refused_host_event() {
    // Room for one path: a refused host event takes none of it, so the next one is kept.
    let mut plan = plan(Delivery::default());
    // The block's arena is the last one's spare.
    delivery(&mut plan).flow.spare = Arena::with_room(1).expect("a room");
    let events = [host(2, 3, 0, 1.0), host(2, 1, 4, 1.0), host(2, 2, 0, 1.0)];
    assert_eq!(
        render(&mut plan, &[], &events).0,
        step_at(0.0, 2, 1.0),
        "the sink's own"
    );
    assert_eq!(plan.event_report(), report(|counted| counted.refused = 2));
}

#[test]
fn overloads_a_host_event_past_the_arena_s_room_and_takes_its_inlet_s_frame() {
    // No room for a path: the first event lost as an overload, the second into the same
    // inlet at the same frame still refused by the quota, as were the first kept.
    let mut plan = plan(Delivery::default());
    delivery(&mut plan).flow.spare = Arena::with_room(0).expect("a room");
    let events = [host(2, 1, 0, 1.0), host(2, 1, 0, 1.0)];
    assert_eq!(render(&mut plan, &[], &events).0, step_at(0.0, 2, 0.0));
    assert_eq!(
        plan.event_report(),
        report(|counted| {
            counted.overloaded = 1;
            counted.refused = 1;
        })
    );
}

#[test]
fn refuses_a_host_event_at_a_parameter_s_number() {
    // The tally's gain is numbered 2, after its two event inlets, for the cables into it: a
    // host event takes an event inlet, never that number.
    let mut plan = plan(Delivery::default());
    assert_eq!(
        render(&mut plan, &[], &[host(2, 1, 2, 4.0)]).0,
        step_at(0.0, 0, 0.0)
    );
    assert_eq!(plan.event_report(), report(|counted| counted.refused = 1));
}

#[test]
fn overloads_what_sends_past_the_pending_room() {
    // Room for one pending event: the host's, then the echo; the two own past it.
    let mut plan = plan(Delivery::default());
    delivery(&mut plan).flow.pending = Bounded::with_room(1).expect("a room");
    assert_eq!(
        render(&mut plan, &[], &[host(2, 1, 0, OWN)]).0,
        step_at(0.0, 2, 1.0)
    );
    assert_eq!(overflowed(&plan), (0, 0, 2));
    // No room at all: the host's event, which the quota accepts, an overload, an engine
    // limit, never refused as the host's fault.
    delivery(&mut plan).flow.pending = Bounded::with_room(0).expect("a room");
    let _rendered: (Vec<f64>, usize) = render(&mut plan, &[], &[host(0, 1, 0, 1.0)]);
    // The whole report (finding C50 of the deep review of the event delivery): the two
    // overloads of the first block kept, the host's event a third, never late as well.
    assert_eq!(
        plan.event_report(),
        report(|counted| (counted.overloaded, counted.refused) = (3, 0))
    );
}

#[test]
fn overloads_what_a_box_sends_past_its_room_and_stops_it_not() {
    // Room for one send: the echo kept, the two own lost as overloads, the box not stopped,
    // so that its next answer goes through.
    let mut plan = plan(Delivery::default());
    delivery(&mut plan).flow.room = vec![Sent::UNWRITTEN; 1];
    assert_eq!(
        render(&mut plan, &[], &[host(2, 1, 0, OWN)]).0,
        step_at(0.0, 2, 1.0)
    );
    let block = u64::try_from(BLOCK_SIZE).expect("a block fits");
    assert_eq!(
        render(&mut plan, &[], &[host(block + 3, 1, 0, 1.0)]).0,
        step_at(1.0, 3, 2.0)
    );
    assert_eq!(
        plan.event_report(),
        report(|counted| counted.overloaded = 2)
    );
}

#[test]
fn overloads_what_it_carries_past_the_next_block_s_room() {
    let last = u64::try_from(BLOCK_SIZE - 1).expect("a block fits");
    for (arena, pending) in [(0, 64), (64, 0)] {
        let mut plan = plan(limited(EventOverflow::Defer, 1_000));
        let _rendered: (Vec<f64>, usize) = render(&mut plan, &[], &two(last));
        assert_eq!(overflowed(&plan), (1, 0, 0), "one carried");
        // The next block's arena is this one's spare.
        delivery(&mut plan).flow.spare = Arena::with_room(arena).expect("a room");
        delivery(&mut plan).flow.pending = Bounded::with_room(pending).expect("a room");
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

/// The place in execution order of the box `id` of `plan`.
fn place_of(plan: &Plan<Binary64, Box<dyn BoxInstance<Binary64>>>, id: u32) -> usize {
    plan.execution_order()
        .position(|node| node == NodeId(id))
        .expect("a box of the plan")
}

/// The buffers bounded by the pool through a chain (`Events::of`), `mine`, the arrivals, their
/// causes, the events into parameters and the answers' counts, each reach the pool exactly, never
/// past it and without the heap, when the block's pending events fill their room, all to one box
/// (finding C26 of the deep review of the event delivery, its option 2): host events into the
/// tally's first event inlet, then into the inlet past its ports, a parameter's.
#[test]
fn fills_the_pool_bounded_buffers_to_the_pool_exactly_without_the_heap() {
    for (inlet, into_params) in [(0_u16, false), (2, true)] {
        let mut plan = plan(Delivery::default());
        let tally = place_of(&plan, 1);
        let place = u32::try_from(tally).expect("a place");
        let queue = delivery(&mut plan);
        let mut pool = 0_usize;
        let frames = u64::try_from(BLOCK_SIZE).expect("a block");
        while queue.flow.pending.has_room() {
            let path = queue
                .flow
                .arena
                .host(place)
                .expect("an arena past the pool");
            let frame = u64::try_from(pool)
                .expect("a count")
                .checked_rem(frames)
                .unwrap_or(0);
            assert!(
                queue
                    .flow
                    .pending
                    .push_with(|| Some(crate::delivery::Queued {
                        frame,
                        value: Binary64::new(1.0),
                        path,
                        to: place,
                        inlet,
                        deferrals: 0,
                        host: true,
                    }))
            );
            pool = pool.saturating_add(1);
        }
        let (gathered, operations) = alloc_counter::heap_operations_during(|| {
            queue.gather_block(tally, 0, BLOCK_SIZE).is_some()
        })
        .expect("counting");
        assert!(gathered, "inlet {inlet}");
        assert_eq!(operations, 0, "inlet {inlet}");
        let arrivals = if into_params { 0 } else { pool };
        let params = if into_params { pool } else { 0 };
        assert_eq!(
            (
                queue.flow.mine.len(),
                queue.flow.admitted.arrivals.len(),
                queue.flow.admitted.causes.len(),
                queue.flow.params.len(),
                queue.flow.answers.len(),
                queue.flow.report.overloaded,
            ),
            (pool, arrivals, arrivals, params, arrivals, 0),
            "inlet {inlet}"
        );
        assert!(pool > BLOCK_SIZE, "a pool past one event a frame: {pool}");
    }
}

#[test]
fn gathers_no_box_that_takes_and_sends_no_event() {
    // No box gathered, so none the delivery could run: the output box runs its own bodies.
    let mut plan = plan(Delivery::default());
    let index = place_of(&plan, 3);
    let gathered = delivery(&mut plan).gather_block(index, 0, BLOCK_SIZE);
    assert!(gathered.is_none(), "gathered: {gathered:?}");
}

#[test]
fn runs_a_gathered_box_with_its_own_events_and_routes_what_it_sends_as_its_own() {
    // A box runs through the delivery only as gathered, consumed by its run, so that it runs
    // with its own events and its sends leave from its own place (finding C80 of the deep
    // review of block 4 part 3): the sink, gathered first, has nothing; the tally gets the
    // host's event at frame 5 and answers it, and the sink, gathered again, gets the answer
    // down the tally's cable.
    let mut plan = plan(Delivery::default());
    let (tally, sink) = (place_of(&plan, 1), place_of(&plan, 2));
    let queue = delivery(&mut plan);
    queue.open((0, EventQuantum::FRAME), &[host(5, 1, 0, 1.0)]);
    let mut heard = Vec::new();
    let mut hear = |events: &mut crate::delivery::Events, place: usize| {
        let gathered = events
            .gather_block(place, 0, BLOCK_SIZE)
            .expect("an event box");
        gathered.run::<BLOCK_SIZE>(0, |arrivals, outbox| {
            heard.push((
                place,
                arrivals
                    .iter()
                    .copied()
                    .map(Arrival::offset)
                    .collect::<Vec<_>>(),
            ));
            for arrival in arrivals.iter().filter(|_| place == tally) {
                let answer =
                    outbox.send(arrival.offset(), 1, Binary64::new(1.0), Cause::Received(0));
                assert_eq!(answer, Ok(()), "answered at {}", arrival.offset());
            }
        });
    };
    hear(queue, sink);
    hear(queue, tally);
    hear(queue, sink);
    assert_eq!(
        heard,
        vec![(sink, vec![]), (tally, vec![5]), (sink, vec![5])]
    );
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
    // Stamped before the block, acting at its first frame: delayed, not late (finding C59 of
    // the deep review of block 4 part 3), a late event being one acting before the block.
    assert_eq!(plan.event_report(), report(|_| {}));
}

/// The paths of the arrivals of the last box of `plan` that took events, `sink~`, in
/// delivery order, each with its value.
fn sink_paths(plan: &mut Plan<Binary64, Box<dyn BoxInstance<Binary64>>>) -> Vec<(u32, f64)> {
    let events = delivery(plan);
    events
        .flow
        .admitted
        .causes
        .iter()
        .zip(&events.flow.admitted.arrivals)
        .map(|(&(path, _), arrival)| (path, arrival.value().raw()))
        .collect()
}

/// The order `plan`'s arena gives the paths `first` and `second`.
fn ordered(
    plan: &mut Plan<Binary64, Box<dyn BoxInstance<Binary64>>>,
    first: u32,
    second: u32,
) -> core::cmp::Ordering {
    delivery(plan).flow.arena.order(first, second)
}

#[test]
fn numbers_the_host_s_events_of_the_block_s_first_frame_in_their_order() {
    let mut plan = plan(Delivery::default());
    let _block = render(
        &mut plan,
        &[],
        &[host(0, 1, 0, 1.0_f64), host(0, 1, 1, 2.0_f64)],
    );
    let paths = sink_paths(&mut plan);
    let values: Vec<f64> = paths.iter().map(|&(_, value)| value).collect();
    assert_eq!(
        values,
        [1.0_f64, 2.0_f64],
        "both echoes, in the host's order"
    );
    let [(first, _), (second, _)] = *paths.as_slice() else {
        panic!("two echoes: {paths:?}");
    };
    assert_eq!(ordered(&mut plan, first, second), core::cmp::Ordering::Less);
}

#[test]
fn numbers_a_box_s_own_events_of_one_frame_in_their_order() {
    let mut plan = plan(Delivery::default());
    let _block = render(&mut plan, &[], &[host(3, 1, 0, OWN)]);
    // The echo, then the tally's two own events of its frame.
    let paths = sink_paths(&mut plan);
    let [_, (first, _), (second, _)] = *paths.as_slice() else {
        panic!("an echo and two own events: {paths:?}");
    };
    assert_eq!(ordered(&mut plan, first, second), core::cmp::Ordering::Less);
}

#[test]
fn carries_a_deferred_event_s_path_into_the_next_block_s_arena() {
    let last = u64::try_from(BLOCK_SIZE - 1).expect("a block fits");
    let mut plan = plan(limited(EventOverflow::Defer, 1_000));
    // Two echoes at the block's last frame, the second carried into the next block, where it
    // comes before a fresh echo at its first frame, having been deferred more often.
    let _first = render(&mut plan, &[], &two(last));
    let _second = render(&mut plan, &[], &[host(last + 1, 1, 0, 3.0_f64)]);
    let paths = sink_paths(&mut plan);
    let values: Vec<f64> = paths.iter().map(|&(_, value)| value).collect();
    assert_eq!(
        values,
        [2.0_f64, 3.0_f64],
        "the carried echo, then the fresh one"
    );
    let [(carried, _), (fresh, _)] = *paths.as_slice() else {
        panic!("two echoes: {paths:?}");
    };
    // The carried event's path, the host's second event of its frame, after the fresh one's,
    // the host's first of its own.
    assert_eq!(
        ordered(&mut plan, carried, fresh),
        core::cmp::Ordering::Greater
    );
}

#[test]
fn takes_the_changes_acting_before_the_block_s_end_beside_its_events() {
    let mut plan = plan(Delivery::default());
    let gain = plan.param(NodeId(1), "gain").expect("its parameter");
    let end = u64::try_from(BLOCK_SIZE).expect("a block fits");
    let changes = [
        Change::at(0, gain, 2.0, None),
        Change::at(end - 1, gain, 3.0, None),
        Change::at(end, gain, 4.0, None),
    ];
    let events = [host(5, 1, 0, 1.0_f64), host(end, 1, 0, 1.0_f64)];
    let mut out = vec![[Binary64::ZERO; BLOCK_SIZE]];
    let taken = plan.process_with(&mut out, &changes, &events);
    assert_eq!(
        (taken.changes, taken.events),
        (2, 1),
        "the changes, then the events"
    );
}

/// The plan of `metros` boxes of type `metro~` whose outlets have no cable, ids 1 on, before
/// a `tally~` (id 100) echoing into a `sink~` (id 101), read by the output (id 102), or alone
/// when `alone`, at the engine block `N`.
fn unconnected<const N: usize>(
    metros: u32,
    alone: bool,
) -> Plan<Binary64, Box<dyn BoxInstance<Binary64, N>>, N> {
    let mut nodes: Vec<Node> = (1..=metros).map(|id| node(id, "metro~")).collect();
    let mut wires = Vec::new();
    if !alone {
        nodes.extend([node(100, "tally~"), node(101, "sink~"), node(102, "out~")]);
        wires.extend([wire(100, 1, 101, 0), wire(101, 0, 102, 0)]);
    }
    let patch = Patch::new(nodes, wires).expect("a valid patch");
    Plan::build_with(
        &patch,
        &registry(),
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        Delivery::default(),
        EventBudget::COMMON,
    )
    .expect("a valid plan")
}

#[test]
fn counts_nothing_for_a_send_on_an_outlet_with_no_cable() {
    // A metronome alone: no room at all, and none needed.
    let mut plan = unconnected::<BLOCK_SIZE>(1, true);
    let mut out: Vec<[Binary64; BLOCK_SIZE]> = Vec::new();
    for _ in 0..3_u8 {
        let _taken = plan.process_with(&mut out, &[], &[]);
    }
    assert_eq!(plan.event_report(), EventReport::default());
}

/// The sink's count after five host events to the tally, at frames 1 to 5, beside forty
/// metronomes whose outlets have no cable, at the engine block `N`, and the overloads: forty
/// sends a frame, past the room the tally's cable needs at 1024 frames a block were each to
/// take a path.
fn beside_metronomes<const N: usize>() -> (f64, u64) {
    let mut plan = unconnected::<N>(40, false);
    let mut out = vec![[Binary64::ZERO; N]];
    let events: Vec<HostEvent> = (1..=5).map(|frame| host(frame, 100, 0, 1.0)).collect();
    let mut rest: &[HostEvent] = &events;
    // At least the six frames the events need, whole blocks.
    for _ in 0..6_usize.div_ceil(N) {
        let given = plan.process_with(&mut out, &[], rest).events;
        rest = rest.get(given..).unwrap_or_default();
    }
    let last = out
        .first()
        .and_then(|block| block.last())
        .map_or(f64::NAN, |sample| sample.raw());
    (last, plan.event_report().overloaded)
}

#[test]
fn delivers_within_every_declaration_beside_unconnected_senders_at_every_block() {
    assert_eq!(
        crate::ENGINE_BLOCKS,
        [16, 32, 64, 128, 256, 512, 1_024],
        "the blocks below"
    );
    for (block, (count, overloaded)) in [
        (16_usize, beside_metronomes::<16>()),
        (32_usize, beside_metronomes::<32>()),
        (64_usize, beside_metronomes::<64>()),
        (128_usize, beside_metronomes::<128>()),
        (256_usize, beside_metronomes::<256>()),
        (512_usize, beside_metronomes::<512>()),
        (1_024_usize, beside_metronomes::<1_024>()),
    ] {
        assert_eq!(
            (count, overloaded),
            (5.0_f64, 0),
            "{block} frames a block: the five echoes, nothing lost"
        );
    }
}

#[test]
fn builds_no_delivery_for_a_plan_without_event_ports() {
    let patch = Patch::new(
        vec![node(1, "still~"), node(2, "out~")],
        vec![Connection {
            from: NodeId(1),
            outlet: 0,
            to: NodeId(2),
            inlet: Inlet::Port(0),
        }],
    )
    .expect("a valid patch");
    // A fixed capacity, which a delivery would report.
    let plan: Plan<Binary64, Box<dyn BoxInstance<Binary64>>> = Plan::build_with(
        &patch,
        &registry(),
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        limited(EventOverflow::Defer, 1_000),
        EventBudget::COMMON,
    )
    .expect("a valid plan");
    assert!(plan.events.is_none(), "no delivery");
    assert_eq!(plan.event_report(), EventReport::default());
}

#[test]
fn refuses_and_counts_every_host_event_a_plan_without_event_ports_takes() {
    // A plan without event ports takes the host's events and refuses each, counted in its
    // report as a plan with event ports counts one to an inlet that takes none (finding C10
    // of the deep review of block 4 part 3), a late one refused, never late (finding C56).
    let patch = Patch::new(
        vec![node(1, "still~"), node(2, "out~")],
        vec![Connection {
            from: NodeId(1),
            outlet: 0,
            to: NodeId(2),
            inlet: Inlet::Port(0),
        }],
    )
    .expect("a valid patch");
    let mut plan: Plan<Binary64, Box<dyn BoxInstance<Binary64>>> = Plan::build_with(
        &patch,
        &registry(),
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        limited(EventOverflow::Defer, 1_000),
        EventBudget::COMMON,
    )
    .expect("a valid plan");
    let mut out = vec![[Binary64::ZERO; BLOCK_SIZE]];
    let first = plan
        .process_with(&mut out, &[], &[host(0, 1, 0, 1.0), host(0, 2, 0, 1.0)])
        .events;
    assert_eq!(first, 2, "both taken");
    let second = plan
        .process_with(&mut out, &[], &[host(0, 1, 0, 1.0)])
        .events;
    assert_eq!(second, 1, "a late one taken");
    assert_eq!(
        plan.event_report(),
        EventReport {
            refused: 3,
            ..EventReport::default()
        }
    );
}

#[test]
fn counts_a_refused_late_host_event_refused_and_never_late() {
    // A late host event to a box that takes none is refused, not delivered: counted refused
    // alone (finding C56), as one accepted is counted late alone.
    let mut plan = plan(Delivery::default());
    let _first = render(&mut plan, &[], &[]);
    let (_, given) = render(&mut plan, &[], &[host(1, 3, 0, 1.0), host(2, 2, 0, 1.0)]);
    assert_eq!(given, 2, "both taken");
    assert_eq!(
        plan.event_report(),
        report(|counted| (counted.refused, counted.late) = (1, 1)),
        "the output's refused, the sink's late"
    );
}

/// The sink's counts over the first 64 frames of box 1, of type `source`, sending into the sink
/// (box 2), read by the output (box 3), given the host's `events` into box 1 at the engine
/// block `N`, and its report.
fn into_sink<const N: usize>(source: &str, events: &[HostEvent]) -> (Vec<f64>, EventReport) {
    let patch = Patch::new(
        vec![node(1, source), node(2, "sink~"), node(3, "out~")],
        vec![wire(1, 0, 2, 0), wire(2, 0, 3, 0)],
    )
    .expect("a valid patch");
    let mut plan: Plan<Binary64, Box<dyn BoxInstance<Binary64, N>>, N> = Plan::build_with(
        &patch,
        &registry(),
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        Delivery::default(),
        EventBudget::COMMON,
    )
    .expect("a valid plan");
    let mut counts = Vec::new();
    let mut rest = events;
    for _ in 0..64_usize.div_ceil(N) {
        let mut out = vec![[Binary64::ZERO; N]];
        let given = plan.process_with(&mut out, &[], rest).events;
        rest = rest.get(given..).unwrap_or_default();
        counts.extend(out.iter().flatten().map(|sample| sample.raw()));
    }
    counts.truncate(64);
    (counts, plan.event_report())
}

#[test]
fn stops_a_box_answering_an_event_away_from_its_frame() {
    let (counts, report) = into_sink::<BLOCK_SIZE>("late~", &[host(2, 1, 0, 1.0)]);
    assert_eq!(counts, vec![0.0_f64; 64], "nothing heard");
    assert_eq!(
        report,
        EventReport {
            capacity: 1,
            worst_case: 1,
            stopped: 1,
            first_stop: Some(crate::FirstStop {
                node: NodeId(1),
                frame: 0,
                refusal: Breach::AwayFromCause {
                    offset: 63,
                    cause: 2
                },
            }),
            ..EventReport::default()
        }
    );
}

/// The sink's counts of [`into_sink`] through a `hold~`, given events at frames 3, 15, 16,
/// 40 and 63, each heard one frame later, and its report.
fn held<const N: usize>() -> (Vec<f64>, EventReport) {
    let events: Vec<HostEvent> = [3, 15, 16, 40, 63]
        .into_iter()
        .map(|frame| host(frame, 1, 0, 1.0))
        .collect();
    into_sink::<N>("hold~", &events)
}

#[test]
fn delays_events_as_its_own_alike_at_every_block_within_its_worst_case() {
    assert_eq!(
        crate::ENGINE_BLOCKS,
        [16, 32, 64, 128, 256, 512, 1_024],
        "the blocks below"
    );
    // Heard one frame after each event: at 4, 16, 17 and 41, the last past frame 63.
    let heard = |frame: usize| [4, 16, 17, 41].iter().filter(|&&at| at <= frame).count();
    let expected: Vec<f64> = (0..64_usize)
        .map(|frame| f64::from(u32::try_from(heard(frame)).expect("a count")))
        .collect();
    for (block, (counts, report)) in [
        (16_usize, held::<16>()),
        (32_usize, held::<32>()),
        (64_usize, held::<64>()),
        (128_usize, held::<128>()),
        (256_usize, held::<256>()),
        (512_usize, held::<512>()),
        (1_024_usize, held::<1_024>()),
    ] {
        assert_eq!(counts, expected, "{block} frames a block");
        assert_eq!(
            report,
            EventReport {
                capacity: 1,
                worst_case: 1,
                ..EventReport::default()
            },
            "{block} frames a block: nothing deferred"
        );
    }
}

/// What a `last~` (box 1), read by the output (box 2), writes over two blocks given the host's
/// `events`, and how many events were counted late.
fn last_of(events: &[HostEvent]) -> (Vec<f64>, u64) {
    let patch = Patch::new(
        vec![node(1, "last~"), node(2, "out~")],
        vec![Connection {
            from: NodeId(1),
            outlet: 0,
            to: NodeId(2),
            inlet: Inlet::Port(0),
        }],
    )
    .expect("a valid patch");
    let mut plan: Plan<Binary64, Box<dyn BoxInstance<Binary64>>> = Plan::build_with(
        &patch,
        &registry(),
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        Delivery::default(),
        EventBudget::COMMON,
    )
    .expect("a valid plan");
    let mut written = Vec::new();
    let mut rest = events;
    for _ in 0..2_u8 {
        let mut out = vec![[Binary64::ZERO; BLOCK_SIZE]];
        let given = plan.process_with(&mut out, &[], rest).events;
        rest = rest.get(given..).unwrap_or_default();
        written.extend(out.iter().flatten().map(|sample| sample.raw()));
    }
    (written, plan.event_report().late)
}

/// Two blocks of `last~`'s levels from `steps`, each a frame and the level from it on, from 0.
fn last_levels(steps: &[(usize, f64)]) -> Vec<f64> {
    (0..BLOCK_SIZE.saturating_mul(2))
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
fn acts_a_host_event_given_after_a_later_one_at_its_frame_in_the_order_given() {
    // Frames 5, 6, 5: the third acts at 6, after the second, as a change would.
    let events = [host(5, 1, 0, 1.0), host(6, 1, 1, 2.0), host(5, 1, 0, 3.0)];
    assert_eq!(
        last_of(&events),
        (last_levels(&[(5, 1.0_f64), (6, 3.0_f64)]), 0)
    );
}

#[test]
fn acts_an_event_given_after_one_past_the_block_at_that_one_s_frame_never_late() {
    // The first acts past the block, so neither is given in it; the second then acts at the
    // first's frame, after it, and is not late: an event counts late by the running maximum
    // of the frames given before it in its call, never by its own frame alone
    // (`EventReport::late`; finding C16 of the deep review of the event delivery).
    let block = u64::try_from(BLOCK_SIZE).expect("a block fits");
    let events = [host(block + 6, 1, 0, 1.0), host(10, 1, 1, 2.0)];
    assert_eq!(
        last_of(&events),
        (last_levels(&[(BLOCK_SIZE + 6, 2.0_f64)]), 0)
    );
}

/// A number below `below` drawn from `state`, the crate's one generator (finding C38 of the
/// deep review of the event delivery), so that the laws draw the same patches on every run
/// and target.
fn below(state: &mut Draws, below: u64) -> u64 {
    state.next().checked_rem(below).unwrap_or(0)
}

/// What the totality law saw over every block of one patch: the adjacent pairs of the sink's
/// sorted block it compared, those of one frame deferred alike (which only their paths
/// order), and those not in strict order.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Compared {
    /// The adjacent pairs compared.
    pairs: u64,
    /// Those of one frame and one count of deferrals.
    by_path: u64,
    /// Those not strictly ordered: none, for a total order.
    tied: u64,
    /// The adjacent events of the box's admitted block out of decision 4's order, by frame,
    /// then deferred more first, then by path: none.
    misordered: u64,
    /// The adjacent admitted events of one frame deferred a different number of times, which
    /// their deferrals order.
    admitted_by_deferrals: u64,
    /// The adjacent admitted events of one frame and one count of deferrals, which only their
    /// paths order.
    admitted_by_path: u64,
    /// The adjacent admitted events out of order once each frame's run is reversed, the
    /// admission's kept cheat: every pair of one frame, for a strict order.
    reversed_misordered: u64,
}

/// The adjacent pairs of `keyed` (each admitted event's frame, deferrals and path) out of
/// decision 4's order: by frame, then deferred more first, then by path in `arena`.
fn misordered_pairs(arena: &Arena, keyed: &[(u32, u32, u32)]) -> u64 {
    let mut misordered = 0_u64;
    for pair in keyed.windows(2) {
        if let [(at, more, path), (next_at, next_more, next_path)] = *pair {
            let ordered = at
                .cmp(&next_at)
                .then(next_more.cmp(&more))
                .then_with(|| arena.order(path, next_path));
            if ordered != core::cmp::Ordering::Less {
                misordered = misordered.saturating_add(1);
            }
        }
    }
    misordered
}

/// `keyed` with each run of one frame reversed: the cheat of an admission that gives a
/// frame's events backwards.
fn reversed_by_frame(keyed: &[(u32, u32, u32)]) -> Vec<(u32, u32, u32)> {
    keyed
        .chunk_by(|one, other| one.0 == other.0)
        .flat_map(|run| run.iter().rev().copied())
        .collect()
}

/// An order of two events a box receives at one frame, as the engine's
/// (`crate::delivery::order`) or a cheat of it.
type Order = fn(&Arena, &crate::delivery::Queued, &crate::delivery::Queued) -> core::cmp::Ordering;

/// The cheat the totality law keeps (finding C02 of the deep review of the event delivery):
/// a frame's events ordered by their frame and their deferrals alone, their paths left out.
fn by_frame_and_deferrals(
    _: &Arena,
    one: &crate::delivery::Queued,
    other: &crate::delivery::Queued,
) -> core::cmp::Ordering {
    one.frame
        .cmp(&other.frame)
        .then(other.deferrals.cmp(&one.deferrals))
}

/// The kinds the totality law observes last in turn: the box whose block the delivery keeps
/// sorted after the others ([`Flow::mine`](crate::delivery::Flow)).
const LASTS: [&str; 3] = ["sink~", "tally~", "hold~"];

/// A patch drawn from `state`: two to five boxes among `metro~`, `hold~` and `tally~`, each
/// cabled into the sink (the last box with events in execution order, so that the block it
/// sorts last is the one [`Flow::mine`](crate::delivery::Flow) keeps) and at random into
/// later ones, the sink read by the output; with up to twelve host events into their event
/// inlets, unsorted, of distinct values, over 96 frames, and a capacity of one to three.
fn drawn_patch(state: &mut Draws, last: &str) -> (Patch, Vec<HostEvent>, u32) {
    let kinds = ["metro~", "hold~", "tally~"];
    let count = 2_u32.saturating_add(u32::try_from(below(state, 4)).unwrap_or(0));
    let sink = count.saturating_add(1);
    let out = sink.saturating_add(1);
    let mut nodes = Vec::new();
    let mut cables = Vec::new();
    // The event outlet and the event inlets of each box drawn, by its id.
    let mut ports: Vec<(u32, usize, &[u16])> = Vec::new();
    for id in 1..=count {
        let kind = kinds
            .get(usize::try_from(below(state, 3)).unwrap_or(0))
            .copied()
            .unwrap_or("tally~");
        let (outlet, inlets): (usize, &[u16]) = match kind {
            "metro~" => (0, &[]),
            "hold~" => (0, &[0]),
            _ => (1, &[0, 1]),
        };
        ports.push((id, outlet, inlets));
        nodes.push(Node {
            id: NodeId(id),
            kind: String::from(kind),
            params: BTreeMap::new(),
        });
    }
    for &(from, outlet, _) in &ports {
        for &(to, _, inlets) in ports.iter().filter(|&&(to, _, _)| to > from) {
            for &inlet in inlets {
                if below(state, 3) == 0 {
                    cables.push(Connection {
                        from: NodeId(from),
                        outlet,
                        to: NodeId(to),
                        inlet: Inlet::Port(inlet),
                    });
                }
            }
        }
        cables.push(Connection {
            from: NodeId(from),
            outlet,
            to: NodeId(sink),
            inlet: Inlet::Port(0),
        });
    }
    nodes.push(node(sink, last));
    nodes.push(node(out, "out~"));
    // A hold has no signal outlet: the output then reads nothing.
    if last != "hold~" {
        cables.push(wire(sink, 0, out, 0));
    }
    // Into the event inlets of the boxes drawn and the sink's.
    let targets: Vec<(u32, u16)> = ports
        .iter()
        .flat_map(|&(id, _, inlets)| inlets.iter().map(move |&inlet| (id, inlet)))
        .chain([(sink, 0)])
        .collect();
    let given = below(state, 13);
    let events = (0..given)
        .filter_map(|index| {
            let place = usize::try_from(below(state, u64::try_from(targets.len()).ok()?)).ok()?;
            let &(node, inlet) = targets.get(place)?;
            let value = f64::from(u32::try_from(index).ok()?);
            Some(host(below(state, 96), node, inlet, value + 1.0_f64))
        })
        .collect();
    let capacity = 1_u32.saturating_add(u32::try_from(below(state, 3)).unwrap_or(0));
    (
        Patch::new(nodes, cables).expect("a valid patch"),
        events,
        capacity,
    )
}

/// The law on `patch` at the engine block `N` over 96 frames: after each block, every
/// adjacent pair of the sink's sorted block strictly ordered.
fn compared<const N: usize>(
    (patch, hz): (&Patch, u32),
    events: &[HostEvent],
    capacity: u32,
    order: Order,
) -> Compared {
    let mut plan: Plan<Binary64, Box<dyn BoxInstance<Binary64, N>>, N> = Plan::build_with(
        patch,
        &registry(),
        SampleRate::new(hz).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        Delivery::of(
            EventCapacity::Fixed(u16::try_from(capacity).expect("a capacity in u16")),
            EventOverflow::Defer,
            crate::DEFAULT_MAXIMUM_DEFERRAL_MICROSECONDS,
        )
        .expect("within its ranges"),
        EventBudget::COMMON,
    )
    .expect("a valid plan");
    let mut seen = Compared::default();
    let mut rest = events;
    for _ in 0..96_usize.div_ceil(N) {
        let mut out = vec![[Binary64::ZERO; N]];
        let given = plan.process_with(&mut out, &[], rest).events;
        rest = rest.get(given..).unwrap_or_default();
        let Some(delivery) = plan.events.as_ref() else {
            continue;
        };
        for pair in delivery.flow.mine.windows(2) {
            if let [one, other] = pair {
                seen.pairs = seen.pairs.saturating_add(1);
                if one.frame == other.frame && one.deferrals == other.deferrals {
                    seen.by_path = seen.by_path.saturating_add(1);
                }
                if order(&delivery.flow.arena, one, other) != core::cmp::Ordering::Less {
                    seen.tied = seen.tied.saturating_add(1);
                }
            }
        }
        // What the box's admission gave it, in decision 4's order (finding C20 of the deep
        // review of the event delivery).
        let admitted = &delivery.flow.admitted;
        let keyed: Vec<(u32, u32, u32)> = admitted
            .arrivals
            .iter()
            .zip(&admitted.causes)
            .map(|(arrival, &(path, deferrals))| (arrival.offset(), deferrals, path))
            .collect();
        for pair in keyed.windows(2) {
            if let [(at, more, _), (next_at, next_more, _)] = *pair
                && at == next_at
            {
                if more == next_more {
                    seen.admitted_by_path = seen.admitted_by_path.saturating_add(1);
                } else {
                    seen.admitted_by_deferrals = seen.admitted_by_deferrals.saturating_add(1);
                }
            }
        }
        let arena = &delivery.flow.arena;
        seen.misordered = seen
            .misordered
            .saturating_add(misordered_pairs(arena, &keyed));
        seen.reversed_misordered = seen
            .reversed_misordered
            .saturating_add(misordered_pairs(arena, &reversed_by_frame(&keyed)));
    }
    seen
}

#[test]
fn orders_every_box_event_of_a_frame_strictly_at_every_block() {
    assert_eq!(
        crate::ENGINE_BLOCKS,
        [16, 32, 64, 128, 256, 512, 1_024],
        "the blocks below"
    );
    // Decision 4's order of a frame's events is total: no two events a box receives compare
    // equal, so that no sort's tie-break decides them (finding C08 of the deep review of
    // block 4 part 3), over drawn patches at every engine block; and a box's admission gives
    // it its events in that order. The queue observed is the last box's with events: a sink,
    // a tally or a hold in turn, and each patch renders at the next rate of the matrix
    // (finding C20 of the deep review of the event delivery).
    let rates = crate::tests::matrix_rates();
    let mut state = Draws(0x9e37_79b9_7f4a_7c15);
    let mut total = Compared::default();
    let mut lasts = [0_u64; 3];
    for drawn in 0..64_usize {
        let last = drawn.checked_rem(LASTS.len()).unwrap_or(0);
        let kind = LASTS.get(last).copied().unwrap_or("sink~");
        let hz = rates
            .get(drawn.checked_rem(rates.len()).unwrap_or(0))
            .copied()
            .unwrap_or(48_000);
        let (patch, events, capacity) = drawn_patch(&mut state, kind);
        let patch = (&patch, hz);
        for seen in [
            compared::<16>(patch, &events, capacity, crate::delivery::order),
            compared::<32>(patch, &events, capacity, crate::delivery::order),
            compared::<64>(patch, &events, capacity, crate::delivery::order),
            compared::<128>(patch, &events, capacity, crate::delivery::order),
            compared::<256>(patch, &events, capacity, crate::delivery::order),
            compared::<512>(patch, &events, capacity, crate::delivery::order),
            compared::<1_024>(patch, &events, capacity, crate::delivery::order),
        ] {
            assert_eq!(
                (seen.tied, seen.misordered),
                (0, 0),
                "{patch:?} {events:?} {capacity}: {seen:?}"
            );
            // The admission's kept cheat: each frame's run reversed misorders every pair of
            // one frame, and only those, which the admission check refuses.
            assert_eq!(
                seen.reversed_misordered,
                seen.admitted_by_deferrals
                    .saturating_add(seen.admitted_by_path),
                "{patch:?} {events:?} {capacity}: {seen:?}"
            );
            total.admitted_by_deferrals = total
                .admitted_by_deferrals
                .saturating_add(seen.admitted_by_deferrals);
            total.admitted_by_path = total.admitted_by_path.saturating_add(seen.admitted_by_path);
            total.pairs = total.pairs.saturating_add(seen.pairs);
            total.by_path = total.by_path.saturating_add(seen.by_path);
            if let Some(count) = lasts.get_mut(last) {
                *count = count.saturating_add(seen.by_path);
            }
        }
    }
    // The regime the law was written for, reached: many pairs ordered by their paths alone,
    // at each kind of last box as well.
    assert!(total.by_path >= 1_000, "{total:?}");
    assert!(lasts.iter().all(|&count| count >= 1_000), "{lasts:?}");
    // The admission's regimes, reached: admitted pairs of one frame ordered by their
    // deferrals, and others by their paths alone.
    assert!(total.admitted_by_deferrals >= 16, "{total:?}");
    assert!(total.admitted_by_path >= 16, "{total:?}");
}

#[test]
fn refuses_the_totality_law_s_kept_cheat() {
    // The totality law's kept cheat (finding C02 of the deep review of the event delivery):
    // over the law's own drawn patches, an order of a frame's events by their frame and
    // deferrals alone, their paths left out, leaves pairs tied, which the law refuses; at the
    // engine block of 16 frames, as the law's every block draws the same patches.
    let mut state = Draws(0x9e37_79b9_7f4a_7c15);
    let (mut tied, mut by_path) = (0_u64, 0_u64);
    for drawn in 0..64_usize {
        let kind = LASTS
            .get(drawn.checked_rem(LASTS.len()).unwrap_or(0))
            .copied()
            .unwrap_or("sink~");
        let (patch, events, capacity) = drawn_patch(&mut state, kind);
        let seen = compared::<16>((&patch, 48_000), &events, capacity, by_frame_and_deferrals);
        tied = tied.saturating_add(seen.tied);
        by_path = by_path.saturating_add(seen.by_path);
    }
    // Every pair only its path would order is tied, and nothing else: as many as the law
    // counts ordered by their paths alone, at least the law's own floor at this one block.
    assert_eq!(
        tied, by_path,
        "every pair of one frame and one count of deferrals tied"
    );
    assert!(by_path >= 1_000, "{by_path} by their paths alone");
}

/// The report of a plan of a `metro~` sending into a sink read by the output, built at `hz`
/// under `delivery`; with `events` false, of an output alone, which takes no event.
fn built_under(delivery: Delivery, hz: u32, events: bool) -> Result<EventReport, CoreError> {
    let patch = if events {
        Patch::new(
            vec![node(1, "metro~"), node(2, "sink~"), node(3, "out~")],
            vec![wire(1, 0, 2, 0), wire(2, 0, 3, 0)],
        )
    } else {
        Patch::new(vec![node(3, "out~")], Vec::new())
    }?;
    Plan::<Binary64, Box<dyn BoxInstance<Binary64>>>::build_with(
        &patch,
        &registry(),
        SampleRate::new(hz)?,
        crate::ExecutionMode::Offline,
        delivery,
        EventBudget::COMMON,
    )
    .map(|plan| plan.event_report())
}

/// A plan builds at each setting's limit, with the capacity it sets: the largest fixed
/// capacity, each automatic ceiling from the capacity's lowest values to its largest, and the
/// longest deferral at every rate of the matrix (decided 2026-12-15). Their refusals one past
/// come where a delivery is made, before any plan (`delivery_tests`'
/// `refuses_each_setting_past_its_range_where_the_delivery_is_made`).
#[test]
fn builds_at_each_setting_s_limit_with_the_capacity_it_sets() {
    let of = |capacity: EventCapacity, deferral: u32| {
        Delivery::of(capacity, EventOverflow::Defer, deferral).expect("within its ranges")
    };
    assert_eq!(
        built_under(of(EventCapacity::Fixed(u16::MAX), 0), 48_000, true)
            .map(|report| report.capacity),
        Ok(65_535),
        "the largest fixed capacity"
    );
    // At each ceiling, the patch's worst case of one event a frame, capped by the ceiling's
    // capacity: none below 32 bytes.
    for ceiling in [0, 31, 32, 2_097_120, 2_097_151] {
        assert_eq!(
            built_under(of(EventCapacity::Auto { ceiling }, 0), 48_000, true)
                .map(|report| report.capacity),
            Ok(match ceiling {
                0 | 31 => 0,
                _ => 1,
            }),
            "{ceiling}"
        );
    }
    let rates = crate::tests::matrix_rates();
    assert_eq!(
        rates,
        [
            8_000, 11_025, 16_000, 22_050, 44_100, 48_000, 96_000, 384_000
        ]
    );
    for hz in rates {
        for events in [true, false] {
            assert_eq!(
                built_under(of(EventCapacity::Fixed(1), 1_000_000), hz, events)
                    .map(|report| report.capacity),
                Ok(u32::from(events)),
                "{hz} Hz, events {events}"
            );
        }
    }
}

/// The bytes the delivery of a plan of `nodes` (id, kind) and `cables` (from, outlet, to,
/// inlet) reserves at 48 kHz and the engine block of [`BLOCK_SIZE`] frames, under a fixed
/// capacity of 2 deferring at most 1 ms (48 frames, a backlog of 96).
fn reserved_by(nodes: &[(u32, &str)], cables: &[(u32, usize, u32, u16)]) -> u64 {
    let patch = Patch::new(
        nodes
            .iter()
            .map(|&(id, kind)| Node {
                id: NodeId(id),
                kind: String::from(kind),
                params: BTreeMap::new(),
            })
            .collect(),
        cables
            .iter()
            .map(|&(from, outlet, to, inlet)| Connection {
                from: NodeId(from),
                outlet,
                to: NodeId(to),
                inlet: Inlet::Port(inlet),
            })
            .collect(),
    )
    .expect("a valid patch");
    Plan::<Binary64, Box<dyn BoxInstance<Binary64>>>::build_with(
        &patch,
        &registry(),
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        Delivery::of(EventCapacity::Fixed(2), EventOverflow::Defer, 1_000)
            .expect("within its ranges"),
        EventBudget::COMMON,
    )
    .expect("a valid plan")
    .event_bytes()
}

#[test]
fn reserves_for_the_longest_chain_and_the_capacity_the_boxes_share() {
    // Worked by hand (finding C06 of the deep review of block 4 part 3), per item: a path's
    // entry 24 bytes, a queued event 32, an arrival 16, a cause 8, an event into a parameter
    // 24, an answer count 2, a frame's counts 16, a send 24, an inlet's last host frame 16, a
    // step of a carried path copied 12 (one per entry of the longest path, finding C22).
    assert_eq!(BLOCK_SIZE, 64, "the block below");
    // A metro (sending 1 of its own a frame) into a sink, read by the output. The sink's one
    // inlet takes one host event a frame; the metro hears nothing and sends 1 down its
    // cable: a pool of (1 + 1) * 64 + 96 = 224. The longest chain is one cable: a path of two
    // entries at most, so an arena of 2 * 224 + 96 * 2 = 640, never sized by every box. A
    // room of 1 * 64 sends; one port. 2 * 640 * 24 + 224 * (32 + 32 + 16 + 8 + 24 + 2)
    // + 3 * 96 * 32 + 64 * 16 + 64 * 24 + 16 + 2 * 12.
    let metro = [(1, "metro~"), (2, "sink~"), (3, "out~")];
    let wires = [(1, 0, 2, 0), (2, 0, 3, 0)];
    assert_eq!(reserved_by(&metro, &wires), 68_072, "a metro into a sink");
    // A tally beside it, fed by no cable, into the sink too: it hears only the host's event
    // into each of its two inlets, never a frame's capacity, and sends 1 * 2 + 2 = 4. Three
    // inlets, a pool of (3 + 1 + 4) * 64 + 96 = 608, an arena of 2 * 608 + 96 * 2 = 1,408, a
    // room of 4 * 64, three ports, a path of two steps.
    let beside = [(1, "metro~"), (2, "sink~"), (3, "out~"), (4, "tally~")];
    let tallied = [(1, 0, 2, 0), (2, 0, 3, 0), (4, 1, 2, 0)];
    assert_eq!(
        reserved_by(&beside, &tallied),
        153_352,
        "a tally fed by nothing"
    );
    // The metro into two tallies, each into the sink: the tallies, both reached, share the frame's
    // capacity of 2, so together they send for it what one sends for an event down its one cable, 1
    // * 2, never 2 each. Down the cables: the metro's 1 down two, each tally's own 1 * 2 + 2, and
    // the capacity's 2: 12, where each box counting the capacity gives 14 (308,916 bytes). Five
    // inlets, a pool of (5 + 12) * 64 + 96 = 1,184; two cables deep, an arena of 2 * 1,184 + 96 * 3
    // = 2,656; a room of (1 * (2 + 2) + 2) * 64 sends, a path of three steps.
    let shared = [
        (1, "metro~"),
        (2, "sink~"),
        (3, "out~"),
        (4, "tally~"),
        (5, "tally~"),
    ];
    let fanned = [
        (1, 0, 4, 0),
        (1, 0, 5, 0),
        (4, 1, 2, 0),
        (5, 1, 2, 0),
        (2, 0, 3, 0),
    ];
    assert_eq!(
        reserved_by(&shared, &fanned),
        282_036,
        "two tallies sharing the capacity"
    );
}

/// A box sending every event its declarations allow, so that a law fills a delivery's room:
/// one of its own every frame and two for each event it receives, all at their frame.
#[derive(Debug)]
struct Flood;

impl<S: Sample, const N: usize> Object<S, N> for Flood {
    fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}

    fn process_events(
        &mut self,
        _inputs: &[Block<S, N>],
        _outputs: &mut [Block<S, N>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        let mut arrivals = received.iter().enumerate().peekable();
        for offset in 0..N {
            let _own = outbox.send(
                crate::tests::narrow(offset),
                0,
                Binary64::new(1.0),
                Cause::Own,
            );
            while let Some((index, arrival)) =
                arrivals.next_if(|(_, arrival)| arrival.offset() == crate::tests::narrow(offset))
            {
                for _ in 0..2_u8 {
                    let _answer = outbox.send(
                        crate::tests::narrow(offset),
                        0,
                        arrival.value(),
                        Cause::Received(crate::tests::narrow(index)),
                    );
                }
            }
        }
    }
}

impl Create<0> for Flood {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const EVENTS_PER_EVENT: u16 = 2;
    const EVENTS_PER_FRAME: u16 = 1;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
    }
}

/// The frames a flood law renders, whatever its engine block.
const FLOODED_FRAMES: u64 = 256;

/// A patch of 2 to 7 floods drawn from `state`, each cabled to each later one with even odds,
/// with a host event into every flood at every one of [`FLOODED_FRAMES`], and a capacity of
/// 1 to 6.
fn flooded(state: &mut Draws) -> (Patch, Vec<HostEvent>, u32) {
    let count = 2_u32.saturating_add(u32::try_from(below(state, 6)).unwrap_or(0));
    let nodes = (1..=count)
        .map(|id| node(id, "flood~"))
        .chain([node(count.saturating_add(1), "out~")])
        .collect();
    let mut cables = Vec::new();
    for from in 1..=count {
        for to in from.saturating_add(1)..=count {
            if below(state, 2) == 0 {
                cables.push(wire(from, 0, to, 0));
            }
        }
    }
    let events = (0..FLOODED_FRAMES)
        .flat_map(|frame| (1..=count).map(move |id| host(frame, id, 0, 1.0)))
        .collect();
    let capacity = 1_u32.saturating_add(u32::try_from(below(state, 6)).unwrap_or(0));
    (
        Patch::new(nodes, cables).expect("a valid patch"),
        events,
        capacity,
    )
}

/// The test registry with the flood.
fn flood_specs() -> Vec<Spec> {
    let mut specs = registry().to_vec();
    specs.push(Spec::new(ObjectSpec::new::<Flood, 0>(
        "flood~",
        "sends every event its declarations allow",
        &[EVENTS],
        &[EVENTS],
        &[],
        AlgorithmVersion::FIRST,
    )));
    specs
}

/// The report of [`FLOODED_FRAMES`] of `patch`, in blocks of `N` frames, given `events`
/// under `capacity`, dropping past it and deferring nothing.
fn flood_report<const N: usize>(patch: &Patch, events: &[HostEvent], capacity: u32) -> EventReport {
    let mut plan: Plan<Binary64, Box<dyn BoxInstance<Binary64, N>>, N> = Plan::build_with(
        patch,
        &flood_specs(),
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        Delivery::of(
            EventCapacity::Fixed(u16::try_from(capacity).expect("a capacity in u16")),
            EventOverflow::Drop,
            0,
        )
        .expect("within its ranges"),
        EventBudget::COMMON,
    )
    .expect("a valid plan");
    let mut out = [[Binary64::ZERO; N]; 0];
    let mut rest = events;
    for _ in 0..FLOODED_FRAMES.div_ceil(u64::try_from(N).expect("a block")) {
        let given = plan.process_with(&mut out, &[], rest).events;
        rest = rest.get(given..).unwrap_or_default();
    }
    assert!(rest.is_empty(), "every host event given");
    plan.event_report()
}

#[test]
fn overloads_nothing_when_every_box_sends_all_it_declares_at_every_block() {
    // The delivery's room holds every event the declarations allow (finding C06 of the deep
    // review of block 4 part 3): the boxes a cable reaches share a frame's capacity, so their
    // answers together are bounded by the widest of them, never one capacity each, and the
    // room must still hold them all. Floods send all they declare, every inlet takes a host
    // event every frame, and the capacity binds: nothing may be overloaded, only dropped.
    let mut state = Draws(0x5DEE_CE66_D1CE_4E5B);
    let mut binding = 0_u32;
    for _ in 0..64_u8 {
        let (patch, events, capacity) = flooded(&mut state);
        for (block, report) in [
            (16_usize, flood_report::<16>(&patch, &events, capacity)),
            (64_usize, flood_report::<64>(&patch, &events, capacity)),
        ] {
            assert_eq!(
                (report.overloaded, report.stopped, report.refused),
                (0, 0, 0),
                "nothing overloaded at {block} frames a block: {report:?}"
            );
            if report.dropped > 0 {
                binding = binding.saturating_add(1);
            }
        }
    }
    // The control: the capacity bound the boxes' answers in most cases.
    assert!(binding >= 96, "the capacity bound {binding} cases of 128");
}

#[test]
fn places_an_answer_among_its_cause_s_afresh_at_every_block() {
    // The answer counts are zeroed for the block's arrivals alone, never the whole room
    // (finding C21 of the deep review of block 4 part 3), but always those: the tally's echo
    // of the host's event at the second block is its cause's first send, as at the first.
    let mut plan = plan(Delivery::default());
    let block = u64::try_from(BLOCK_SIZE).expect("a block");
    // The arena's whole list of entries, exactly (finding C50 of the deep review of the event
    // delivery), its room, a size the plan computes, left out.
    let first = "Arena { entries: Bounded { items: [Entry { parent: None, step: Host(0), \
                 depth: 0 }, Entry { parent: Some(0), step: Sent(0, 0), depth: 1 }]";
    for frame in [0, block] {
        let (_samples, given) = render(&mut plan, &[], &[host(frame, 1, 0, 1.0)]);
        assert_eq!(given, 1, "the host's event taken");
        let arena = alloc::format!("{:?}", delivery(&mut plan).flow.arena);
        assert_eq!(
            arena.split(", room: ").next(),
            Some(first),
            "at frame {frame}: {arena}"
        );
    }
}

/// The outlets of the outbox [`Replacing`] makes for itself: one of events.
static REPLACED_OUTLETS: [PortSpec; 1] = [EVENTS];

/// A box leaving the outbox the engine lent it for one of its own, declaring far more, and
/// sending three events of its own through it at frames 1 to 3: by assignment, sending
/// nothing before (`SWAP` false), or by a swap after one lawful send through the lent one at
/// frame 0 (`SWAP` true).
#[derive(Debug)]
struct Replacing<const SWAP: bool>;

impl<S: Sample, const N: usize, const SWAP: bool> Object<S, N> for Replacing<SWAP> {
    fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}

    fn process_events(
        &mut self,
        _inputs: &[Block<S, N>],
        _outputs: &mut [Block<S, N>],
        _received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        if SWAP {
            let _lawful = outbox.send(0, 0, Binary64::new(1.0), Cause::Own);
        }
        let mut other = Outbox::given(
            &REPLACED_OUTLETS,
            crate::Declared {
                per_event: 0,
                per_frame: 8,
            },
            &[],
            Box::leak(vec![Sent::UNWRITTEN; 8].into_boxed_slice()),
            Box::leak(Box::new([0_u16; 0])),
            Box::leak(Box::default()),
        )
        .expect("no arrival to count");
        if SWAP {
            core::mem::swap(outbox, &mut other);
        } else {
            *outbox = other;
        }
        for offset in 1..4 {
            let _replaced = outbox.send(
                crate::tests::narrow(offset),
                0,
                Binary64::new(1.0),
                Cause::Own,
            );
        }
    }
}

impl<const SWAP: bool> Create<0> for Replacing<SWAP> {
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

/// How many events a sink counts at the end of a block in which a [`Replacing`] box of
/// `SWAP` sends into it, with the plan's report.
fn heard_past_a_replaced_outbox<const SWAP: bool>() -> (f64, EventReport) {
    let mut specs = registry().to_vec();
    specs.push(Spec::new(ObjectSpec::new::<Replacing<SWAP>, 0>(
        "replacing~",
        "sends through an outbox of its own",
        &[],
        &[EVENTS],
        &[],
        AlgorithmVersion::FIRST,
    )));
    let patch = Patch::new(
        vec![node(1, "replacing~"), node(2, "sink~"), node(3, "out~")],
        vec![wire(1, 0, 2, 0), wire(2, 0, 3, 0)],
    )
    .expect("a valid patch");
    let mut plan: Plan<Binary64, Box<dyn BoxInstance<Binary64>>> = Plan::build_with(
        &patch,
        &specs,
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        Delivery::default(),
        EventBudget::COMMON,
    )
    .expect("a valid plan");
    let mut out = vec![[Binary64::ZERO; BLOCK_SIZE]];
    let _ = plan.process_with(&mut out, &[], &[]);
    let last = out[0][BLOCK_SIZE - 1].raw();
    (last, plan.event_report())
}

#[test]
fn routes_only_what_was_sent_through_the_outbox_it_lent() {
    // The engine counts a box's sends in state it owns, lent to the outbox, never in the
    // outbox a body may replace (finding C34 of the deep review of block 4 part 3): an
    // outbox assigned over the lent one, or swapped with it, sends nothing to the plan's
    // boxes, and what went through the lent one is routed whole.
    let (assigned, by_assignment) = heard_past_a_replaced_outbox::<false>();
    assert_eq!(
        assigned.to_bits(),
        0.0_f64.to_bits(),
        "nothing sent: {by_assignment:?}"
    );
    // The whole report (finding C50 of the deep review of the event delivery): the box sends
    // one event of its own a frame down one cable, the sink none, so a worst case of 1 and a
    // capacity of 1, and nothing deferred, dropped, overloaded, refused, late or stopped.
    let quiet = EventReport {
        capacity: 1,
        worst_case: 1,
        ..EventReport::default()
    };
    assert_eq!(by_assignment, quiet, "nothing refused");
    let (swapped, by_swap) = heard_past_a_replaced_outbox::<true>();
    assert_eq!(
        swapped.to_bits(),
        1.0_f64.to_bits(),
        "the one lawful send: {by_swap:?}"
    );
    assert_eq!(by_swap, quiet, "nothing refused");
}

/// A box answering the event it receives with one send its contract forbids, of the kind
/// `KIND` names: an outlet that is not an event outlet (0), a frame past the block (1), a cause
/// it never received (2), a frame away from its cause's (3), a frame before its last send's
/// (4), or past what it declares (5); then a lawful send, which the stop refuses.
#[derive(Debug)]
struct Breaking<const KIND: u8>;

impl<S: Sample, const N: usize, const KIND: u8> Object<S, N> for Breaking<KIND> {
    fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}

    fn process_events(
        &mut self,
        _inputs: &[Block<S, N>],
        _outputs: &mut [Block<S, N>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        let Some(arrival) = received.first() else {
            return;
        };
        let at = arrival.offset();
        let one = Binary64::new(1.0);
        let answer = Cause::Received(0);
        let _broken = match KIND {
            0 => outbox.send(at, 5, one, answer),
            1 => outbox.send(crate::tests::narrow(N), 0, one, Cause::Own),
            2 => outbox.send(at, 0, one, Cause::Received(7)),
            3 => outbox.send(at.saturating_add(1), 0, one, answer),
            4 => outbox
                .send(at.saturating_add(1), 0, one, Cause::Own)
                .and_then(|()| outbox.send(at, 0, one, answer)),
            _ => outbox
                .send(at, 0, one, Cause::Own)
                .and_then(|()| outbox.send(at, 0, one, Cause::Own)),
        };
        let _refused = outbox.send(
            crate::tests::narrow(N.saturating_sub(1)),
            0,
            one,
            Cause::Own,
        );
    }
}

impl<const KIND: u8> Create<0> for Breaking<KIND> {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const EVENTS_PER_EVENT: u16 = 1;
    const EVENTS_PER_FRAME: u16 = 1;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
    }
}

/// The report of two blocks of a [`Breaking`] box of `KIND`, box 5, sending into a sink, given
/// a host event at frame 2 of each block.
fn broken<const KIND: u8>() -> EventReport {
    let mut specs = registry().to_vec();
    specs.push(Spec::new(ObjectSpec::new::<Breaking<KIND>, 0>(
        "breaking~",
        "breaks its contract",
        &[EVENTS],
        &[EVENTS],
        &[],
        AlgorithmVersion::FIRST,
    )));
    let patch = Patch::new(
        vec![node(5, "breaking~"), node(6, "sink~"), node(7, "out~")],
        vec![wire(5, 0, 6, 0), wire(6, 0, 7, 0)],
    )
    .expect("a valid patch");
    let mut plan: Plan<Binary64, Box<dyn BoxInstance<Binary64>>> = Plan::build_with(
        &patch,
        &specs,
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        Delivery::default(),
        EventBudget::COMMON,
    )
    .expect("a valid plan");
    let block = u64::try_from(BLOCK_SIZE).expect("a block");
    for start in [0, block] {
        let mut out = vec![[Binary64::ZERO; BLOCK_SIZE]];
        let given = plan
            .process_with(&mut out, &[], &[host(start.saturating_add(2), 5, 0, 1.0)])
            .events;
        assert_eq!(given, 1, "the host's event taken");
    }
    plan.event_report()
}

#[test]
fn reports_the_first_stop_with_its_box_its_block_and_its_refusal_for_every_kind() {
    // A stopped box reaches the plan's user with its cause, never as a bare count (finding
    // C68 of the deep review of block 4 part 3): the first stop since the plan was built,
    // with the box, the first frame of its block and the refusal, kept through the later
    // ones, and each stop counted once per box and block.
    let first = |refusal: Breach| crate::FirstStop {
        node: NodeId(5),
        frame: 0,
        refusal,
    };
    let each = [
        (0_u8, broken::<0>(), Breach::NotEventOutlet { outlet: 5 }),
        (
            1,
            broken::<1>(),
            Breach::PastBlock {
                offset: crate::tests::narrow(BLOCK_SIZE),
            },
        ),
        (2, broken::<2>(), Breach::NoCause { index: 7 }),
        (
            3,
            broken::<3>(),
            Breach::AwayFromCause {
                offset: 3,
                cause: 2,
            },
        ),
        (
            4,
            broken::<4>(),
            Breach::OutOfOrder {
                offset: 2,
                after: 3,
            },
        ),
        (5, broken::<5>(), Breach::OverDeclared),
    ];
    for &(kind, report, refusal) in &each {
        assert_eq!(
            (report.first_stop, report.stopped),
            (Some(first(refusal)), 2),
            "kind {kind}"
        );
    }
    // Every breach of the box contract there, by its place.
    let mut places: Vec<usize> = each
        .iter()
        .map(|(_, _, refusal)| crate::tests::breach_place(refusal))
        .collect();
    places.sort_unstable();
    assert_eq!(places, [0, 1, 2, 3, 4, 5]);
}

/// The kinds the delivery's memory law draws, by their place in [`registry`]: a `metro~`, a
/// `hold~`, a `tally~` and a `sink~`, each with its event outlet, if any, and its event inlets.
const DRAWN_KINDS: [(usize, Option<u16>, &[u16]); 4] = [
    (5, Some(0), &[]),
    (1, Some(0), &[0]),
    (3, Some(1), &[0, 1]),
    (4, None, &[0]),
];

#[test]
fn keeps_on_the_heap_exactly_the_bytes_it_reserves() {
    // What `Events::of` keeps on the heap is its buffers alone, the per-box tables being built
    // before it (`shaped`), and decision 4 holds them equal to what it reserves, at every size
    // of `ENGINE_BLOCKS`, on this 64-bit host: every term of the count is seen, never only the
    // difference between two capacities, which a buffer left out of the count, not growing
    // with the capacity, passes (finding C05 of the deep review of the event delivery).
    assert_eq!(size_of::<usize>(), 8, "a 64-bit host");
    let kinds = registry();
    let mut state = Draws::new();
    for case in 0_u32..32 {
        // Two to six boxes, a capacity of one to eight, a deferral of one to 1,000
        // microseconds at 48 kHz: what any of them reserves is a few megabytes.
        let count = 2_usize.saturating_add(usize::try_from(below(&mut state, 5)).unwrap_or(0));
        let drawn: Vec<(usize, Option<u16>, &[u16])> = (0..count)
            .map(|_| {
                DRAWN_KINDS
                    .get(usize::try_from(below(&mut state, 4)).unwrap_or(0))
                    .copied()
                    .unwrap_or((4, None, &[0]))
            })
            .collect();
        let specs: Vec<Spec> = drawn
            .iter()
            .map(|&(kind, _, _)| kinds.get(kind).cloned().expect("a kind"))
            .collect();
        let order: Vec<NodeId> = (1..=u32::try_from(count).expect("a count"))
            .map(NodeId)
            .collect();
        let mut cables = Vec::new();
        // Each event outlet cabled at random into each event inlet of a later box.
        for (from, &(_, sent, _)) in (1_u32..).zip(&drawn) {
            for (to, &(_, _, inlets)) in (1_u32..).zip(&drawn).filter(|&(to, _)| to > from) {
                for (outlet, &inlet) in inlets.iter().filter_map(|inlet| sent.zip(Some(inlet))) {
                    if below(&mut state, 2) == 0 {
                        cables.push((NodeId(from), outlet, NodeId(to), inlet));
                    }
                }
            }
        }
        let capacity = 1_u32.saturating_add(u32::try_from(below(&mut state, 8)).unwrap_or(0));
        let overflow = if below(&mut state, 2) == 0 {
            EventOverflow::Defer
        } else {
            EventOverflow::Drop
        };
        let micros = 1_u32.saturating_add(u32::try_from(below(&mut state, 1_000)).unwrap_or(0));
        let delivery = Delivery::of(
            EventCapacity::Fixed(u16::try_from(capacity).expect("a capacity in u16")),
            overflow,
            micros,
        )
        .expect("within its ranges");
        for frames in crate::ENGINE_BLOCKS {
            let crate::delivery::Shaped {
                boxes,
                limits,
                inlets,
                ..
            } = crate::delivery::shaped(&specs, &order, &cables, delivery, 48_000)
                .expect("boxes with events");
            let (events, kept) = alloc_counter::heap_bytes_during(|| {
                crate::delivery::Events::of(
                    boxes,
                    limits,
                    (frames, inlets),
                    EventBudget::COMMON,
                    &mut || Ok(()),
                )
            })
            .expect("the heap counted");
            let events = events.expect("every room granted");
            assert_eq!(
                u64::try_from(kept),
                Ok(events.flow.reserved),
                "case {case}, {count} boxes, {} cables, at {frames} frames",
                cables.len()
            );
        }
    }
}

/// The delivery of one `metro~` cabled into a `sink~` read by the output, a frame's capacity
/// of 1 deferring at most a millisecond at 48 kHz, in blocks of 64 frames, each reservation
/// stood before by `grant`.
fn metronome_delivery(
    grant: &mut crate::delivery::Grant<'_>,
) -> Result<Option<crate::delivery::Events>, CoreError> {
    let kinds = registry();
    let specs: Vec<Spec> = [5, 4, 7]
        .iter()
        .map(|&kind| kinds.get(kind).cloned().expect("a kind"))
        .collect();
    let order: Vec<NodeId> = (1..=3).map(NodeId).collect();
    crate::delivery::delivery_of(
        &specs,
        &order,
        &[(NodeId(1), 0, NodeId(2), 0)],
        (
            Delivery::of(EventCapacity::Fixed(1), EventOverflow::Defer, 1_000)?,
            EventBudget::COMMON,
        ),
        (48_000, 64),
        grant,
    )
}

#[test]
fn refuses_each_reservation_the_allocator_refuses_by_the_delivery_s_bytes() {
    // A refusal needs a `TryReserveError`, which only a failed reservation makes: a room past
    // the address space, a token the delivery discards, naming its own bytes. The delivery of
    // `warns_alike_at_every_size_the_patcher_offers` at 64 frames reserves 460 * 64 + 19,336
    // = 48,776 bytes in 15 rooms: two arenas, the pending events, the carried, the box's
    // own, the two deferred, the arrivals, their causes, the events into parameters, the
    // counts, the sends, the answers, the inlets' last host frames, and a carried path's steps.
    let token = || {
        Vec::<u8>::new()
            .try_reserve_exact(usize::MAX)
            .expect_err("a room past the address space")
    };
    for refused_at in 0_u32..15 {
        let mut asked = 0_u32;
        let refusal = metronome_delivery(&mut || {
            let this = asked;
            asked = asked.saturating_add(1);
            if this == refused_at {
                Err(token())
            } else {
                Ok(())
            }
        })
        .err();
        assert_eq!(
            (refusal, asked),
            (
                Some(CoreError::EventMemoryRefused(48_776)),
                refused_at.saturating_add(1)
            ),
            "refused at reservation {refused_at}, asking no more"
        );
    }
    let mut asked = 0_u32;
    let built = metronome_delivery(&mut || {
        asked = asked.saturating_add(1);
        Ok(())
    })
    .expect("every reservation granted")
    .expect("a delivery");
    assert_eq!(
        (built.flow.reserved, asked),
        (48_776, 15),
        "each room asked once"
    );
}

#[test]
fn refuses_a_plan_whose_delivery_the_allocator_refuses() {
    // The plan's own path: the delivery of `metronome_delivery` built by the plan at 64
    // frames, its k-th reservation refused for every k of its fifteen, gives the delivery's
    // 48,776 bytes, worked by hand in `warns_alike_at_every_size_the_patcher_offers`, and
    // asks nothing after it; granting every one builds the plan and asks each once.
    let patch = Patch::new(
        vec![node(1, "metro~"), node(2, "sink~"), node(3, "out~")],
        vec![wire(1, 0, 2, 0), wire(2, 0, 3, 0)],
    )
    .expect("a valid patch");
    let build = |grant: &mut crate::delivery::Grant<'_>| {
        Plan::<Binary64, Box<dyn BoxInstance<Binary64, 64>>, 64>::build_granting(
            &patch,
            &registry(),
            SampleRate::new(48_000).expect("a valid rate"),
            crate::ExecutionMode::Offline,
            (
                Delivery::of(EventCapacity::Fixed(1), EventOverflow::Defer, 1_000)
                    .expect("within its ranges"),
                EventBudget::COMMON,
            ),
            grant,
        )
    };
    let token = || {
        Vec::<u8>::new()
            .try_reserve_exact(usize::MAX)
            .expect_err("a room past the address space")
    };
    for refused_at in 0_u32..15 {
        let mut asked = 0_u32;
        let refusal = build(&mut || {
            let this = asked;
            asked = asked.saturating_add(1);
            if this == refused_at {
                Err(token())
            } else {
                Ok(())
            }
        })
        .err();
        assert_eq!(
            (refusal, asked),
            (
                Some(CoreError::EventMemoryRefused(48_776)),
                refused_at.saturating_add(1)
            ),
            "refused at reservation {refused_at}, asking no more"
        );
    }
    let mut asked = 0_u32;
    let plan = build(&mut || {
        asked = asked.saturating_add(1);
        Ok(())
    })
    .expect("every reservation granted");
    assert_eq!(
        (plan.event_bytes(), asked),
        (48_776, 15),
        "each room asked once"
    );
}

/// One `metro~` cabled into a `sink~` read by the output, at `hz`, a frame's capacity of 1
/// deferring at most a millisecond, built at an engine block of `N` frames under a host's
/// budget of `budget` bytes: the bytes its delivery reserves, and its warning.
fn metronome_memory<const N: usize>(hz: u32, budget: u64) -> (u64, Option<PastBudget>) {
    let patch = Patch::new(
        vec![node(1, "metro~"), node(2, "sink~"), node(3, "out~")],
        vec![wire(1, 0, 2, 0), wire(2, 0, 3, 0)],
    )
    .expect("a valid patch");
    let plan: Plan<Binary64, Box<dyn BoxInstance<Binary64, N>>, N> = Plan::build_with(
        &patch,
        &registry(),
        SampleRate::new(hz).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        Delivery::of(EventCapacity::Fixed(1), EventOverflow::Defer, 1_000)
            .expect("within its ranges"),
        EventBudget::of(budget),
    )
    .expect("a plan past its budget loads");
    (plan.event_bytes(), plan.event_report().past_budget)
}

#[test]
fn warns_alike_at_every_size_the_patcher_offers() {
    // Worked by hand (the maintainer's decision of 2026-12-17: a budget warns, judged at the
    // largest block the patcher offers). The metronome sends one event a frame into the
    // sink's one inlet, which hears one host event a frame: at a block of F frames, with a
    // backlog of b = 1 * 48 events at 48 kHz, a pool of 2F + b, an arena of 2(2F + b) + 2b,
    // a room of F sends, one inlet and a path of 2 entries, so 48(4F + 4b) + 114(2F + b)
    // + 96b + 16F + 24F + 16 + 24 = 460F + 402b + 40 bytes: 460F + 19,336.
    assert_eq!(crate::ENGINE_BLOCKS, [16, 32, 64, 128, 256, 512, 1_024]);
    let each = [
        (
            metronome_memory::<16>(48_000, 490_375),
            metronome_memory::<16>(48_000, 490_376),
        ),
        (
            metronome_memory::<32>(48_000, 490_375),
            metronome_memory::<32>(48_000, 490_376),
        ),
        (
            metronome_memory::<64>(48_000, 490_375),
            metronome_memory::<64>(48_000, 490_376),
        ),
        (
            metronome_memory::<128>(48_000, 490_375),
            metronome_memory::<128>(48_000, 490_376),
        ),
        (
            metronome_memory::<256>(48_000, 490_375),
            metronome_memory::<256>(48_000, 490_376),
        ),
        (
            metronome_memory::<512>(48_000, 490_375),
            metronome_memory::<512>(48_000, 490_376),
        ),
        (
            metronome_memory::<1_024>(48_000, 490_375),
            metronome_memory::<1_024>(48_000, 490_376),
        ),
    ];
    // What each block reserves, and so what a warning judged at its own block would judge:
    // below the budget at every size but 1,024 frames, the cheat this law refuses.
    let reserved = [26_696, 34_056, 48_776, 78_216, 137_096, 254_856, 490_376];
    for (((bytes, warned), (also, within)), expected) in each.into_iter().zip(reserved) {
        assert_eq!(
            (bytes, also),
            (expected, expected),
            "reserved at its own block"
        );
        // Judged at 1,024 frames: 460 * 1,024 + 19,336 = 490,376 bytes needed.
        assert_eq!(
            warned,
            Some(PastBudget {
                need: 490_376,
                budget: 490_375,
                block: 1_024,
            }),
            "one byte past the need, at {expected} bytes reserved"
        );
        assert_eq!(
            within, None,
            "a budget of the need, at {expected} bytes reserved"
        );
    }
}

#[test]
fn judges_a_delivery_s_need_at_its_rate() {
    // At 96 kHz a millisecond is 96 frames, a backlog of 96 (decision 4: the need follows the
    // rate through the backlog): 460 * 1,024 + 402 * 96 + 40 = 509,672 bytes needed, and at
    // 64 frames 460 * 64 + 38,632 = 68,072 reserved.
    assert_eq!(
        metronome_memory::<64>(96_000, 509_671),
        (
            68_072,
            Some(PastBudget {
                need: 509_672,
                budget: 509_671,
                block: 1_024,
            })
        )
    );
    assert_eq!(metronome_memory::<64>(96_000, 509_672), (68_072, None));
}

/// Two metronomes cabled into one sink read by the output.
fn two_metronomes() -> Patch {
    Patch::new(
        vec![
            node(1, "metro~"),
            node(2, "metro~"),
            node(3, "sink~"),
            node(4, "out~"),
        ],
        vec![wire(1, 0, 3, 0), wire(2, 0, 3, 0), wire(3, 0, 4, 0)],
    )
    .expect("a valid patch")
}

/// The bytes `plan` reserves for its events and its report.
fn reserved_and_reported(
    plan: &Plan<Binary64, Box<dyn BoxInstance<Binary64>>>,
) -> (u64, EventReport) {
    (plan.event_bytes(), plan.event_report())
}

#[test]
fn builds_with_the_default_delivery_under_the_common_budget() {
    // `Plan::build`'s doc: its events delivered as the default delivery sets, judged against
    // the common budget. Each half is attacked by a build that differs in it alone: a fixed
    // capacity of 1 reserves other bytes, and a budget of 0 warns where the common one does not.
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let with = |delivery: Delivery, budget: EventBudget| {
        let plan: Plan<Binary64, Box<dyn BoxInstance<Binary64>>> = Plan::build_with(
            &two_metronomes(),
            &registry(),
            rate,
            crate::ExecutionMode::Offline,
            delivery,
            budget,
        )
        .expect("a valid plan");
        reserved_and_reported(&plan)
    };
    let built: Plan<Binary64, Box<dyn BoxInstance<Binary64>>> = Plan::build(
        &two_metronomes(),
        &registry(),
        rate,
        crate::ExecutionMode::Offline,
    )
    .expect("a valid plan");
    let built = reserved_and_reported(&built);
    assert_eq!(built, with(Delivery::default(), EventBudget::COMMON));
    // The automatic capacity of the two metronomes' worst case, as `renders_alike_under_any_budget`
    // derives it.
    assert_eq!((built.1.capacity, built.1.past_budget), (2, None));
    let fixed = Delivery::of(EventCapacity::Fixed(1), EventOverflow::Defer, 1_000)
        .expect("within its ranges");
    assert_ne!(
        built.0,
        with(fixed, EventBudget::COMMON).0,
        "a fixed capacity of 1"
    );
    assert_ne!(
        built.1.past_budget,
        with(Delivery::default(), EventBudget::of(0)).1.past_budget,
        "a budget of 0"
    );
}

/// What two metronomes cabled into one sink deliver over four blocks at 48 kHz, the default
/// delivery (the automatic capacity), under a host's budget of `budget` bytes: the sink's
/// count at every frame, and the report.
fn metronomes_under(budget: EventBudget) -> (Vec<f64>, EventReport) {
    let patch = two_metronomes();
    let mut plan: Plan<Binary64, Box<dyn BoxInstance<Binary64>>> = Plan::build_with(
        &patch,
        &registry(),
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        Delivery::default(),
        budget,
    )
    .expect("a valid plan");
    let mut out = vec![[Binary64::ZERO; BLOCK_SIZE]];
    let mut counts = Vec::new();
    for _ in 0..4_u32 {
        let _taken = plan.process_with(&mut out, &[], &[]);
        counts.extend(out.iter().flatten().map(|sample| sample.raw()));
    }
    (counts, plan.event_report())
}

#[test]
fn renders_alike_under_any_budget() {
    // A budget is read by no capacity and no room (the maintainer's decision of 2026-12-17):
    // the same patch renders the same samples and counts under a budget that warns of it.
    let (common, within) = metronomes_under(EventBudget::COMMON);
    let (none, warned) = metronomes_under(EventBudget::of(0));
    assert_eq!(within.past_budget, None, "within the common budget");
    // Two metronomes, each sending one event a frame down one cable into the sink: a
    // capacity of 2 and a backlog of 2 * 48 = 96 at 48 kHz; at 1,024 frames a pool of
    // 3 * 1,024 + 96, an arena of 2(3 * 1,024 + 96) + 2 * 96, so 670 * 1,024 + 402 * 96 + 40
    // = 724,712 bytes needed.
    assert_eq!(
        warned.past_budget,
        Some(PastBudget {
            need: 724_712,
            budget: 0,
            block: 1_024,
        })
    );
    // A budget that fed the capacity would defer one of the two events of each frame.
    assert_eq!(
        (warned.capacity, warned.deferred),
        (2, 0),
        "nothing deferred"
    );
    assert_eq!(none, common, "the same samples");
    assert_eq!(
        EventReport {
            past_budget: None,
            ..warned
        },
        within,
        "the same counts"
    );
}

/// What two metronomes cabled into one sink deliver over `frames` frames at `hz`, a frame's
/// capacity of 1 deferring at most `micros` microseconds: the sink's count at every frame,
/// and the report.
fn metronomes_at(hz: u32, micros: u32, frames: usize) -> (Vec<f64>, EventReport) {
    let patch = Patch::new(
        vec![
            node(1, "metro~"),
            node(2, "metro~"),
            node(3, "sink~"),
            node(4, "out~"),
        ],
        vec![wire(1, 0, 3, 0), wire(2, 0, 3, 0), wire(3, 0, 4, 0)],
    )
    .expect("a valid patch");
    let mut plan: Plan<Binary64, Box<dyn BoxInstance<Binary64>>> = Plan::build_with(
        &patch,
        &registry(),
        SampleRate::new(hz).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        Delivery::of(EventCapacity::Fixed(1), EventOverflow::Defer, micros)
            .expect("within its ranges"),
        EventBudget::COMMON,
    )
    .expect("a valid plan");
    let mut out = vec![[Binary64::ZERO; BLOCK_SIZE]];
    let mut counts = Vec::new();
    for _ in 0..frames.div_ceil(BLOCK_SIZE) {
        let _taken = plan.process_with(&mut out, &[], &[]);
        counts.extend(out.iter().flatten().map(|sample| sample.raw()));
    }
    (counts, plan.event_report())
}

#[test]
fn defers_an_event_at_most_the_deferral_at_each_rate_of_the_matrix() {
    // The maximum deferral is a time, so a delivery at `hz` deferring at most 1 ms must deliver
    // exactly as one at 48 kHz deferring at most the same count of frames, ⌈hz / 1000⌉, the frames
    // and their microseconds computed here apart from the engine, the counts compared with the
    // engine's own at 48 kHz, whose rounding `delivery_tests.rs` pins by literals (finding C15 of
    // the deep review of block 4 part 3): a plan reading 48 kHz for every rate defers 48 frames
    // everywhere and fails at every other rate. 2,048 frames are past twice the longest deferral,
    // 384 frames at 384 kHz, so that every rate overloads.
    const FRAMES: usize = 2_048;
    let mut overloads = Vec::new();
    for hz in crate::tests::matrix_rates() {
        let frames = u64::from(hz).div_ceil(1_000);
        // The microseconds whose frames at 48 kHz, rounded up, are `frames`: the greatest
        // whole count at or below frames × 10^6 / 48,000 = frames × 125 / 6, whose frames
        // are past frames - 1 since it falls short of that by less than 1 µs, 0.048 frames.
        let micros = u32::try_from(frames * 125 / 6).expect("below a second");
        let (counts, report) = metronomes_at(hz, 1_000, FRAMES);
        let (expected, at_48) = metronomes_at(48_000, micros, FRAMES);
        assert_eq!(counts, expected, "the sink's counts at {hz} Hz");
        assert_eq!(
            (report.deferred, report.dropped, report.overloaded),
            (at_48.deferred, at_48.dropped, at_48.overloaded),
            "the counts at {hz} Hz, {frames} frames of deferral"
        );
        assert!(report.overloaded > 0, "an overload reached at {hz} Hz");
        overloads.push(report.overloaded);
    }
    // The control: the overloads follow the rate, so that the sweep sees it.
    overloads.dedup();
    assert!(
        overloads.len() > 1,
        "the overloads differ across rates: {overloads:?}"
    );
}

/// The frames rendered by [`grid_counts`].
const GRID_FRAMES: usize = 256;

/// The stamps and inlets of the host events [`grid_counts`] gives the tally, in time order,
/// several falling on one grid frame and one inlet at the coarser quanta.
const GRID_EVENTS: [(u64, u16); 12] = [
    (0, 0),
    (3, 1),
    (9, 0),
    (20, 1),
    (33, 0),
    (64, 1),
    (70, 0),
    (71, 0),
    (130, 1),
    (200, 0),
    (250, 1),
    (255, 0),
];

/// The sink's counts over [`GRID_FRAMES`] frames of [`plan_on`]'s patch at the engine block
/// `N`, its host's events acting on `quantum`, given [`GRID_EVENTS`], with what the report
/// refused.
fn grid_counts<const N: usize>(quantum: u64) -> (Vec<f64>, u64) {
    let patch = Patch::new(
        vec![node(1, "tally~"), node(2, "sink~"), node(3, "out~")],
        vec![wire(1, 1, 2, 0), wire(2, 0, 3, 0)],
    )
    .expect("a valid patch")
    .quantized(EventQuantum::of(quantum).expect("a grid"));
    let mut plan: Plan<Binary64, Box<dyn BoxInstance<Binary64, N>>, N> = Plan::build_with(
        &patch,
        &registry(),
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        Delivery::default(),
        EventBudget::COMMON,
    )
    .expect("a valid plan");
    let events: Vec<HostEvent> = GRID_EVENTS
        .iter()
        .map(|&(frame, inlet)| host(frame, 1, inlet, 2.0))
        .collect();
    let mut rest: &[HostEvent] = &events;
    let mut out = vec![[Binary64::ZERO; N]];
    let mut counts = Vec::new();
    for _ in 0..GRID_FRAMES.div_ceil(N) {
        let given = plan.process_with(&mut out, &[], rest).events;
        rest = rest.get(given..).unwrap_or_default();
        counts.extend(out.iter().flatten().map(|sample| sample.raw()));
    }
    counts.truncate(GRID_FRAMES);
    (counts, plan.event_report().refused)
}

/// What [`grid_counts`] must give on `quantum`, counted apart from the engine from decision
/// 4's words: each event acts at `quantum · ⌈t / quantum⌉`, one a frame into each event
/// inlet, a later one into the same inlet at the same frame refused, and the tally echoes
/// each it takes once, at that frame.
fn grid_reference(quantum: u64) -> (Vec<f64>, u64) {
    grid_reference_by(|stamp| stamp.div_ceil(quantum).saturating_mul(quantum))
}

/// [`grid_reference`], each event acting at the frame `acting_at` gives its stamp.
fn grid_reference_by(acting_at: impl Fn(u64) -> u64) -> (Vec<f64>, u64) {
    let mut taken: Vec<(u64, u16)> = Vec::new();
    let mut refused = 0_u64;
    for &(stamp, inlet) in &GRID_EVENTS {
        let acting = acting_at(stamp);
        if taken.contains(&(acting, inlet)) {
            refused = refused.saturating_add(1);
        } else {
            taken.push((acting, inlet));
        }
    }
    let counts = (0..GRID_FRAMES)
        .map(|frame| {
            let frame = u64::try_from(frame).expect("a frame");
            let heard = taken.iter().filter(|&&(acting, _)| acting <= frame).count();
            f64::from(u32::try_from(heard).expect("a count"))
        })
        .collect();
    (counts, refused)
}

#[test]
fn acts_the_host_s_events_on_their_grid_alike_at_every_engine_block() {
    // The event quantum's engine-block law (decision 4), for the host's events: on grids of
    // 1, 7, 16 and 100 frames, every engine block of 16, 32 and 64 frames renders the
    // reference's counts and refusals (finding C15 of the deep review of block 4 part 3).
    let mut refusals = Vec::new();
    for quantum in [1_u64, 7, 16, 100] {
        let expected = grid_reference(quantum);
        assert_eq!(grid_counts::<16>(quantum), expected, "on {quantum}: 16");
        assert_eq!(grid_counts::<32>(quantum), expected, "on {quantum}: 32");
        assert_eq!(grid_counts::<64>(quantum), expected, "on {quantum}: 64");
        refusals.push(expected.1);
    }
    // The control: the grids move the events and refuse some, so that the sweep sees them.
    assert_eq!(
        refusals.first(),
        Some(&0),
        "none refused on one frame's grid"
    );
    assert!(
        refusals.iter().any(|&refused| refused > 0),
        "some refused on a coarser grid: {refusals:?}"
    );
}

#[test]
fn refuses_the_rate_and_grid_laws_kept_cheats() {
    // The two laws' kept cheats (finding C02 of the deep review of the event delivery). A plan
    // that defers as at 48 kHz whatever its rate, rendered at 48 kHz deferring 1 ms, differs
    // from the render the deferral law expects at every other rate of the matrix.
    let at_48 = metronomes_at(48_000, 1_000, 2_048);
    let mut refused = 0_usize;
    for hz in crate::tests::matrix_rates()
        .into_iter()
        .filter(|&hz| hz != 48_000)
    {
        let frames = u64::from(hz).div_ceil(1_000);
        let micros = u32::try_from(frames.saturating_mul(125) / 6).expect("below a second");
        let expected = metronomes_at(48_000, micros, 2_048);
        let report = |(_, report): &(Vec<f64>, EventReport)| {
            (report.deferred, report.dropped, report.overloaded)
        };
        assert_ne!(
            report(&at_48),
            report(&expected),
            "a plan reading 48 kHz at {hz} Hz"
        );
        refused = refused.saturating_add(1);
    }
    assert_eq!(
        refused,
        crate::tests::matrix_rates().len().saturating_sub(1),
        "every other rate"
    );
    // A grid counted from each block's start, `start + quantum · ⌈(t - start) / quantum⌉`, the
    // reference's rule otherwise, differs from the engine's counts at an engine block no
    // multiple of the grid.
    let from_block = grid_reference_by(|stamp| {
        let start = stamp / 16 * 16;
        start.saturating_add(stamp.saturating_sub(start).div_ceil(7).saturating_mul(7))
    });
    assert_ne!(
        grid_counts::<16>(7),
        from_block,
        "a grid of 7 counted from each block of 16"
    );
}

#[test]
fn counts_a_late_change_by_its_own_frame_and_a_late_event_by_the_running_maximum() {
    // The two counters' rules on one unsorted list, given in the second block: a change or an
    // event at the block's frame 6, then one stamped at frame 10, in the first block. Both
    // second ones act at the first's frame, after it; the change is counted late by its own
    // frame (`Plan::late`), the event not, by the running maximum (`EventReport::late`)
    // (finding C16 of the deep review of the event delivery).
    let block = u64::try_from(BLOCK_SIZE).expect("a block fits");
    let mut plan = plan(Delivery::default());
    let gain = plan.param(NodeId(1), "gain").expect("its parameter");
    let _first: (Vec<f64>, usize) = render(&mut plan, &[], &[]);
    let changes = [
        Change::at(block + 6, gain, 2.0, None),
        Change::at(10, gain, 3.0, None),
    ];
    let events = [host(block + 6, 1, 0, 1.0), host(10, 1, 1, 1.0)];
    let _second: (Vec<f64>, usize) = render(&mut plan, &changes, &events);
    assert_eq!(
        (plan.late(), plan.event_report().late),
        (1, 0),
        "the change counted late by its own frame, the event not"
    );
}

/// The late count of a plan of the tally at the engine block `N`, given `events` at once over
/// three blocks.
fn late_at<const N: usize>(events: &[HostEvent]) -> u64 {
    let patch = Patch::new(
        vec![node(1, "tally~"), node(2, "sink~"), node(3, "out~")],
        vec![wire(1, 1, 2, 0), wire(2, 0, 3, 0)],
    )
    .expect("a valid patch");
    let mut plan: Plan<Binary64, Box<dyn BoxInstance<Binary64, N>>, N> = Plan::build_with(
        &patch,
        &registry(),
        SampleRate::new(48_000).expect("a valid rate"),
        crate::ExecutionMode::Offline,
        Delivery::default(),
        EventBudget::COMMON,
    )
    .expect("a valid plan");
    let mut out = vec![[Binary64::ZERO; N]];
    let mut rest = events;
    for _ in 0..3_u8 {
        let given = plan.process_with(&mut out, &[], rest).events;
        rest = rest.get(given..).unwrap_or_default();
    }
    plan.event_report().late
}

/// The late count the cheat of the late events' block law gives: each event late when its own
/// frame is before the block that took it, the block where the running maximum acts, in
/// blocks of `block` frames.
fn late_by_own_frame(events: &[HostEvent], block: u64) -> u64 {
    let mut latest = 0_u64;
    let mut late = 0_u64;
    for event in events {
        latest = latest.max(event.frame);
        let start = latest.div_euclid(block).saturating_mul(block);
        if event.frame < start {
            late = late.saturating_add(1);
        }
    }
    late
}

#[test]
fn counts_the_late_events_given_at_once_alike_at_every_engine_block() {
    // Unsorted host events given at once, into the tally's two inlets at distinct frames:
    // the report's late count, by the running maximum, is the same at every engine block,
    // none (finding C16 of the deep review of the event delivery). The kept cheat, each event
    // late by its own frame, counts differently from one block to another in a share of the
    // cases.
    let mut state = Draws(0x1a7e_0016_c0de_d1ce);
    let mut cheat = 0_u32;
    for _ in 0..128_u8 {
        let count = 2_u64.saturating_add(below(&mut state, 6));
        let events: Vec<HostEvent> = (0..count)
            .map(|place| {
                let inlet = u16::try_from(place.checked_rem(2).unwrap_or(0)).unwrap_or(0);
                host(below(&mut state, 192), 1, inlet, 1.0)
            })
            .collect();
        for (block, late) in [
            (16_usize, late_at::<16>(&events)),
            (32, late_at::<32>(&events)),
            (64, late_at::<64>(&events)),
        ] {
            assert_eq!(late, 0, "{events:?} at {block} frames a block");
        }
        let own: Vec<u64> = [16_u64, 32, 64]
            .into_iter()
            .map(|block| late_by_own_frame(&events, block))
            .collect();
        if own
            .windows(2)
            .any(|pair| matches!(pair, [one, other] if one != other))
        {
            cheat = cheat.saturating_add(1);
        }
    }
    // The cheat refused, its count following the block, in at least 16 of the 128 cases.
    assert!(cheat >= 16, "{cheat} cases of 128");
}
