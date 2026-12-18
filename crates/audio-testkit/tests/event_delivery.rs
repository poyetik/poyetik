//! The law of a plan's delivery of events: over random graphs of relaying boxes, random host
//! events, capacities and overflows, at two engine blocks, a plan renders the samples and delivers
//! the events, in order, that the testkit's reference delivers
//! ([`audio_testkit::cascade::limited`], decisions 4 and 19 of `spec/engine-design.md`), and counts
//! the same deferrals, drops and overloads, from the first block of a fresh plan without the heap;
//! a cable may end on a box's parameter, its level ([`audio_testkit::cascade::LEVEL`]), whose
//! events the plan delivers as changes of it at their frames, counted as any box event and never
//! given to the box's bodies (decision 4, "Events into a parameter").

#![forbid(unsafe_code)]

/// Counts heap operations, so that delivering events can be checked not to use the heap.
#[global_allocator]
static ALLOCATOR: audio_testkit::CountingAllocator = audio_testkit::CountingAllocator;

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::borrow::Cow;
    use alloc::collections::BTreeMap;
    use core::num::{NonZeroU32, NonZeroU64};

    use audio_core::host::Raw as _;
    use audio_core::{
        AlgorithmVersion, Arrival, Binary32, Binary64, Block, BoxInstance, Capability, Cause,
        Connection, Create, Delivery, Driven, Driving, EventCapacity, EventOverflow, HostEvent,
        Inlet, Node, NodeId, Object, ObjectSpec, Outbox, ParamKind, ParamSpec, Patch, Plan,
        PortKind, PortSpec, Sample, SampleRate, Spec, Values,
    };
    use audio_testkit::cascade::{
        Cable, Cheat, Event, LEVEL, Limit, Overflow, Received, TestBox, Trace, cheated, limited,
        relayed,
    };
    use audio_testkit::runner::runner;
    use audio_testkit::{heap_bytes_during, heap_operations_during, sample_of as of};
    use proptest::collection::vec;
    use proptest::strategy::Strategy;
    use proptest::test_runner::TestCaseError;
    use std::sync::LazyLock;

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

    /// The most boxes of a graph, each read through [`OUTLETS`] inlets of the output box.
    const MOST_BOXES: usize = 4;

    /// The signal outlets of a [`Relay`], each read by the output box: its sum, its fold and
    /// its level; its event outlet follows them.
    const OUTLETS: usize = 3;

    /// The event outlet of a graph's box, after its [`OUTLETS`] signal outlets.
    const EVENT_OUTLET: u16 = 3;

    /// `count`, a frame or a place of a block's events, as the `u32` an event carries: past
    /// its range, its largest value, which no block of the test reaches.
    fn narrow(count: usize) -> u32 {
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// The bound of a [`Relay`]'s level, either way: far above every value a case sends it, so
    /// that the level is never clamped.
    const LEVEL_BOUND: f64 = 1.0e30;

    /// The factor of a box's fold of the events it received, which tells their order.
    const FOLD: f64 = 1.5;

    /// The rate the law renders at: its maximum deferral is then frames enough for every
    /// event to be delivered within the render, as the reference does.
    const HZ: u32 = 8_000;

    /// A reference [`TestBox`] as a box type: two event inlets and a level, a stepped
    /// parameter; outlets of its running sum of the events its ports received (the reference's
    /// sample), of a fold of them in order, of its level, and of its events, `sends` relayed
    /// for each event received ([`relayed`]) and its sum every `every` frames, if not 0.
    #[derive(Debug)]
    struct Relay {
        /// The events it relays for each it receives.
        sends: u8,
        /// Every how many frames it sends its sum, 0 for never.
        every: u64,
        /// The sum of the values it received.
        sum: f64,
        /// The fold of the events it received, in order.
        fold: f64,
        /// The first frame of its next block.
        frame: u64,
        /// Its level, as last set or driven.
        level: f64,
    }

    /// The whole number `value` holds, among those a parameter of [`Relay`] takes.
    fn whole(value: Binary64) -> u8 {
        (0..=8_u8)
            .find(|&count| f64::from(count).to_bits() == value.raw().to_bits())
            .unwrap_or(0)
    }

    impl Relay {
        /// Runs a block, receiving `received` and sending through `outbox`, if any, its level
        /// driven frame by frame by `levels`, or kept where none is given.
        fn step<S: Sample, const N: usize>(
            &mut self,
            outputs: &mut [Block<S, N>],
            (received, mut outbox): (&[Arrival], Option<&mut Outbox<'_, N>>),
            levels: Option<&Block<Binary64, N>>,
        ) {
            let mut arrivals = received.iter().enumerate().peekable();
            for offset in 0..N {
                while let Some((index, arrival)) =
                    arrivals.next_if(|(_, arrival)| arrival.offset() == narrow(offset))
                {
                    let value = arrival.value().raw();
                    let inlet = u8::try_from(arrival.inlet()).unwrap_or(u8::MAX);
                    self.sum += value;
                    self.fold = self.fold * FOLD + value + 0.5_f64 * f64::from(inlet);
                    for send in 0..self.sends {
                        if let Some(outbox) = outbox.as_deref_mut() {
                            let relay = Binary64::from_raw(relayed(value, send));
                            let _sent = outbox.send(
                                narrow(offset),
                                EVENT_OUTLET,
                                relay,
                                Cause::Received(narrow(index)),
                            );
                        }
                    }
                }
                self.level = levels
                    .and_then(|levels| levels.get(offset))
                    .map_or(self.level, |level| level.raw());
                let (sum, fold, level) = (self.sum, self.fold, self.level);
                for (outlet, value) in outputs.iter_mut().zip([sum, fold, level]) {
                    if let Some(sample) = outlet.get_mut(offset) {
                        *sample = of::<S>(value);
                    }
                }
                let frame = self
                    .frame
                    .saturating_add(u64::try_from(offset).unwrap_or(u64::MAX));
                let due = frame.checked_rem(self.every).is_some_and(|rest| rest == 0);
                if let (true, Some(outbox)) = (due, outbox.as_deref_mut()) {
                    let _sent = outbox.send(
                        narrow(offset),
                        EVENT_OUTLET,
                        Binary64::from_raw(sum),
                        Cause::Own,
                    );
                }
            }
            self.frame = self
                .frame
                .saturating_add(u64::try_from(N).unwrap_or(u64::MAX));
        }
    }

    impl<S: Sample, const N: usize> Object<S, N> for Relay {
        fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
            self.step(outputs, (&[], None), None);
        }

        fn process_events(
            &mut self,
            _inputs: &[Block<S, N>],
            outputs: &mut [Block<S, N>],
            received: &[Arrival],
            outbox: &mut Outbox<'_, N>,
        ) {
            self.step(outputs, (received, Some(outbox)), None);
        }
    }

    impl<S: Sample, const N: usize> Driven<S, N, 3> for Relay {
        fn set(&mut self, values: Values<3>) {
            let [_, _, level] = values.get();
            self.level = level.raw();
        }

        fn process_driven(
            &mut self,
            _inputs: &[Block<S, N>],
            outputs: &mut [Block<S, N>],
            driving: Driving<'_, N, 3>,
        ) {
            let [_, _, levels] = driving.blocks();
            self.step(outputs, (&[], None), Some(levels));
        }

        fn process_driven_events(
            &mut self,
            _inputs: &[Block<S, N>],
            outputs: &mut [Block<S, N>],
            driving: Driving<'_, N, 3>,
            received: &[Arrival],
            outbox: &mut Outbox<'_, N>,
        ) {
            let [_, _, levels] = driving.blocks();
            self.step(outputs, (received, Some(outbox)), Some(levels));
        }
    }

    impl Create<3> for Relay {
        const BOX_MODE: audio_core::BoxMode = audio_core::BoxMode::LiveCapable;
        const EVENTS_PER_EVENT: u16 = 2;
        const EVENTS_PER_FRAME: u16 = 1;
        const PARAMS: &'static [ParamSpec; 3] = &[
            audio_core::param!("sends", "events relayed per event", 0.0, 0.0, 2.0),
            audio_core::param!("every", "frames between sends, 0 for none", 0.0, 0.0, 8.0),
            audio_core::param!(
                "level",
                "set by events",
                0.0,
                -LEVEL_BOUND,
                LEVEL_BOUND,
                ParamKind::Stepped
            ),
        ];

        fn create<S: Sample, const N: usize>(
            _rate: SampleRate,
            values: Values<3>,
        ) -> impl Driven<S, N, 3> + 'static {
            let [sends, every, level] = values.get();
            Self {
                sends: whole(sends),
                every: u64::from(whole(every)),
                sum: 0.0,
                fold: 0.0,
                frame: 0,
                level: level.raw(),
            }
        }
    }

    /// [`Relay`]'s box type.
    static RELAY: LazyLock<Spec> = LazyLock::new(|| {
        Spec::new(ObjectSpec::new::<Relay, 3>(
            "relay~",
            "relays events",
            &[EVENTS, EVENTS],
            &[SIGNAL, SIGNAL, SIGNAL, EVENTS],
            &[],
            AlgorithmVersion::FIRST,
        ))
    });

    /// An output box doing nothing, whose inlets are the render's channels.
    #[derive(Debug)]
    struct Taps;
    impl<S: Sample, const N: usize> Object<S, N> for Taps {
        fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
    }
    impl Create<0> for Taps {
        const BOX_MODE: audio_core::BoxMode = audio_core::BoxMode::LiveCapable;
        const PARAMS: &'static [ParamSpec; 0] = &[];

        fn create<S: Sample, const N: usize>(
            _rate: SampleRate,
            _: Values<0>,
        ) -> impl Driven<S, N, 0> + 'static {
            Self
        }
    }

    /// [`Taps`]'s box type: [`OUTLETS`] inlets per box of a graph.
    static TAPS: LazyLock<Spec> = LazyLock::new(|| {
        Spec::new(ObjectSpec::new::<Taps, 0>(
            "taps~",
            "output",
            &[SIGNAL; OUTLETS * MOST_BOXES],
            &[],
            &[Capability::AudioOutput],
            AlgorithmVersion::FIRST,
        ))
    });

    /// The id of the output box.
    const TAPS_ID: NodeId = NodeId(100);

    /// The id of the box at `place` in the graph.
    fn id(place: usize) -> NodeId {
        NodeId(u32::try_from(place).unwrap_or(u32::MAX).saturating_add(1))
    }

    /// The patch of `boxes`, each read by the output box.
    fn patch(boxes: &[TestBox]) -> Patch {
        let mut nodes = vec![Node {
            id: TAPS_ID,
            kind: String::from("taps~"),
            params: BTreeMap::new(),
        }];
        let mut connections = Vec::new();
        for (place, test_box) in boxes.iter().enumerate() {
            let every = test_box.sends_every.map_or(0, NonZeroU32::get);
            nodes.push(Node {
                id: id(place),
                kind: String::from("relay~"),
                params: BTreeMap::from([
                    (String::from("sends"), f64::from(test_box.sends)),
                    (String::from("every"), f64::from(every)),
                ]),
            });
            for outlet in 0..OUTLETS {
                connections.push(Connection {
                    from: id(place),
                    outlet,
                    to: TAPS_ID,
                    inlet: Inlet::Port(
                        u16::try_from(place.saturating_mul(OUTLETS).saturating_add(outlet))
                            .expect("a tap's inlet within a u16"),
                    ),
                });
            }
            for cable in &test_box.cables {
                connections.push(Connection {
                    from: id(place),
                    outlet: OUTLETS,
                    to: id(cable.to),
                    inlet: if cable.inlet == LEVEL {
                        Inlet::Param("level".into())
                    } else {
                        Inlet::Port(u16::from(cable.inlet))
                    },
                });
            }
        }
        Patch::new(nodes, connections).expect("a valid patch")
    }

    /// The fold [`Relay`] writes at each frame of `frames`, from the events its ports received.
    fn folds(received: &[Received], frames: u64) -> Vec<f64> {
        let mut fold = 0.0_f64;
        let mut events = received
            .iter()
            .filter(|event| event.inlet != LEVEL)
            .peekable();
        (0..frames)
            .map(|frame| {
                while let Some(event) = events.next_if(|event| event.frame == frame) {
                    fold = fold * FOLD + event.value + 0.5_f64 * f64::from(event.inlet);
                }
                fold
            })
            .collect()
    }

    /// The level [`Relay`] writes at each frame of `frames`: 0, its default, until a change of
    /// it, then, at each frame, the last of the host's changes acting at it (`host`: a frame
    /// and a value each, in frame order), then the last event into it of that frame (decision
    /// 4, "Events into a parameter": the host's changes of a frame first, then its box
    /// events); or, when not `host_first`, the box events first, as a broken merge would.
    fn levels(
        received: &[Received],
        host: &[(u64, f64)],
        host_first: bool,
        frames: u64,
    ) -> Vec<f64> {
        let mut level = 0.0_f64;
        let mut events = received
            .iter()
            .filter(|event| event.inlet == LEVEL)
            .peekable();
        let mut changes = host.iter().peekable();
        (0..frames)
            .map(|frame| {
                let mut of_box = None;
                while let Some(event) = events.next_if(|event| event.frame == frame) {
                    of_box = Some(event.value);
                }
                let mut of_host = None;
                while let Some(&(_, value)) = changes.next_if(|change| change.0 == frame) {
                    of_host = Some(value);
                }
                let (first, second) = if host_first {
                    (of_host, of_box)
                } else {
                    (of_box, of_host)
                };
                level = second.or(first).unwrap_or(level);
                level
            })
            .collect()
    }

    /// A case of the law: a graph, its host events, a capacity, an overflow and, if any, a
    /// longest deferral of a few frames, short enough to overload.
    type Case = (Vec<TestBox>, Vec<Event>, u32, bool, Option<u8>);

    /// Random cases over `frames` frames.
    fn cases(frames: u64) -> impl Strategy<Value = Case> {
        (1..=MOST_BOXES).prop_flat_map(move |count| {
            let boxes = vec(
                (0..=2_u8, 0..=3_u32, vec((1..=3_usize, 0..=LEVEL), 0..=2)),
                count,
            )
            .prop_map(move |drawn| {
                drawn
                    .into_iter()
                    .enumerate()
                    .map(|(place, (sends, every, cables))| {
                        let mut cables: Vec<(usize, u8)> = cables
                            .into_iter()
                            .map(|(ahead, inlet)| (place.saturating_add(ahead), inlet))
                            .filter(|&(to, _)| to < count)
                            .collect();
                        // The patch's canonical order, which the reference follows as given.
                        cables.sort_unstable();
                        cables.dedup();
                        TestBox {
                            sends,
                            sends_every: NonZeroU32::new(every),
                            cables: cables
                                .into_iter()
                                .map(|(to, inlet)| Cable { to, inlet })
                                .collect(),
                        }
                    })
                    .collect::<Vec<_>>()
            });
            // Up to sixteen events on up to three frames, so that a frame's events burst past its
            // capacity and a short deferral overloads.
            let events = (
                vec(0..frames, 1..=3),
                vec((0..3_usize, 0..count, 0..2_u8, 1..=4_u8), 0..=16),
            )
                .prop_map(|(at, drawn)| {
                    // In the order drawn, unsorted as a host may give them: one before an
                    // earlier one acts at that one's frame, in the engine and the reference.
                    let events: Vec<Event> = drawn
                        .into_iter()
                        .map(|(place, to, inlet, value)| Event {
                            frame: place
                                .checked_rem(at.len())
                                .and_then(|place| at.get(place))
                                .copied()
                                .unwrap_or_default(),
                            to,
                            inlet,
                            value: f64::from(value),
                        })
                        .collect();
                    events
                });
            (
                boxes,
                events,
                1..=4_u32,
                proptest::bool::ANY,
                proptest::option::of(1..=2_u8),
            )
        })
    }

    /// What a case of the law showed: whether it deferred, whether it dropped, whether it
    /// overloaded, whether it refused a host event, and whether each broken delivery of
    /// [`broken`], each of [`ENGINE_CHEATS`] and each dimension's cheat ([`caught`]) would
    /// have failed it.
    type Shown = (bool, bool, bool, bool, [bool; 8]);

    /// The engine's mistakes the law keeps as cheats (finding C17 of the deep review of block
    /// 4 part 3), rendered by the reference as [`cheated`] makes them: deferred events
    /// delivered last, the host's events counted against the capacity, and paths ordered by
    /// their deepest difference.
    const ENGINE_CHEATS: [Cheat; 3] = [
        Cheat::DeferredLast,
        Cheat::HostCounted,
        Cheat::DeepestDifference,
    ];

    /// The deferrals, drops, overloads, refused and late host events a plan reported, and the
    /// samples it rendered, channel by channel, as the output box reads them, in binary64.
    type Rendered<'run> = ((u64, u64, u64, u64, u64), &'run [Vec<f64>]);

    /// The first way `rendered` differs from what `expected` says over `frames` frames, if
    /// any: the counts of deferrals, drops, overloads, refused host events and late ones, none
    /// in an offline render given every event at once, then, box by box, its sums, the fold of
    /// what its ports received, in order, and its level, each by its bits once `rounded` to
    /// the precision the plan renders in, as [`Relay`] writes them.
    fn differs(
        expected: &Trace,
        (counts, rendered): Rendered<'_>,
        frames: u64,
        rounded: fn(f64) -> f64,
        level_of: &dyn Fn(usize, &[Received]) -> Vec<f64>,
    ) -> Option<String> {
        let counted = (
            expected.deferred,
            expected.dropped,
            expected.overloaded,
            expected.refused,
            0,
        );
        if counts != counted {
            return Some(format!(
                "deferred, dropped, overloaded, refused and late {counts:?}, expected {counted:?}"
            ));
        }
        let bits = |values: &[f64]| {
            values
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>()
        };
        for (place, (samples, received)) in
            expected.samples.iter().zip(&expected.received).enumerate()
        {
            let channel = |outlet: usize| {
                rendered
                    .get(place.saturating_mul(OUTLETS).saturating_add(outlet))
                    .map(Vec::as_slice)
                    .unwrap_or_default()
            };
            for (outlet, (what, wanted)) in [
                ("sums", samples.clone()),
                ("events, in order", folds(received, frames)),
                ("level", level_of(place, received)),
            ]
            .into_iter()
            .enumerate()
            {
                let wanted: Vec<f64> = wanted.into_iter().map(rounded).collect();
                if bits(channel(outlet)) != bits(&wanted) {
                    return Some(format!(
                        "box {place}'s {what}: {:?}, expected {wanted:?}",
                        channel(outlet)
                    ));
                }
            }
        }
        None
    }

    /// What two broken deliveries of the events into a box's level would render, as the
    /// reference renders them: their events given to the box's bodies, on its first port,
    /// as an engine not telling a parameter from a port would; and never set, as an engine
    /// dropping them after counting them would.
    fn broken(
        boxes: &[TestBox],
        events: &[Event],
        frames: u64,
        block: NonZeroU64,
        limit: Limit,
        expected: &Trace,
    ) -> Result<[Trace; 2], TestCaseError> {
        let to_ports: Vec<TestBox> = boxes
            .iter()
            .map(|test_box| TestBox {
                cables: test_box
                    .cables
                    .iter()
                    .map(|cable| Cable {
                        inlet: if cable.inlet == LEVEL { 0 } else { cable.inlet },
                        ..*cable
                    })
                    .collect(),
                ..test_box.clone()
            })
            .collect();
        let given = limited(&to_ports, events, frames, block, Some(limit))
            .map_err(|error| TestCaseError::fail(format!("{error:?}")))?;
        let unset = Trace {
            received: expected
                .received
                .iter()
                .map(|received| {
                    received
                        .iter()
                        .filter(|event| event.inlet != LEVEL)
                        .copied()
                        .collect()
                })
                .collect(),
            ..expected.clone()
        };
        Ok([given, unset])
    }

    /// The rate and the event quantum a case of the law renders at.
    #[derive(Debug, Clone, Copy)]
    struct Setting {
        /// The sample rate, in hertz.
        hz: u32,
        /// The grid of the host's events, in frames.
        quantum: u64,
    }

    /// The setting of the law's fixed cases: [`HZ`], and every event at its own frame.
    const AT_FRAMES: Setting = Setting { hz: HZ, quantum: 1 };

    /// `events` as the host's events act on the grid of `quantum` over `frames` frames,
    /// counted apart from the engine from decision 4's words: each moved to
    /// `quantum · ⌈t / quantum⌉`, and the list cut at the first one acting at or past
    /// `frames`, after which every event acts past the render (one acting before an event
    /// given earlier acts at that one's frame), so that no block takes it.
    fn gridded(events: &[Event], quantum: u64, frames: u64) -> Vec<Event> {
        let mut latest = 0_u64;
        events
            .iter()
            .map(|event| Event {
                frame: event.frame.div_ceil(quantum).saturating_mul(quantum),
                ..*event
            })
            .take_while(|event| {
                latest = latest.max(event.frame);
                latest < frames
            })
            .collect()
    }

    /// The host's events of `events`, as a plan takes them.
    fn host_events(events: &[Event]) -> Vec<HostEvent> {
        events
            .iter()
            .map(|event| {
                HostEvent::at(
                    event.frame,
                    id(event.to),
                    u16::from(event.inlet),
                    Binary64::from_raw(event.value),
                )
            })
            .collect()
    }

    /// [`gridded`] as a broken grid would move `events`: counted from the start of each block
    /// of `block` frames, `start + quantum · ⌈(t - start) / quantum⌉`.
    fn gridded_from_block(events: &[Event], quantum: u64, block: u64, frames: u64) -> Vec<Event> {
        let mut latest = 0_u64;
        events
            .iter()
            .map(|event| {
                let start = event.frame.div_euclid(block).saturating_mul(block);
                let past = event.frame.saturating_sub(start).div_ceil(quantum);
                Event {
                    frame: start.saturating_add(past.saturating_mul(quantum)),
                    ..*event
                }
            })
            .take_while(|event| {
                latest = latest.max(event.frame);
                latest < frames
            })
            .collect()
    }

    /// Whether the law refuses a render of the reference: whether it differs from the plan's.
    type Refuses<'law> = &'law dyn Fn(&Trace) -> bool;

    /// Whether the law refuses each of its counterexamples, as `refuses` tells: the broken
    /// deliveries of a level ([`broken`]), each of [`ENGINE_CHEATS`], each rendered by the
    /// reference over `boxes` given `acting`, `frames` frames in blocks of `block`, under
    /// `limit`; then the dimensions' cheats (finding C02 of the deep review of the event
    /// delivery): the reference deferring as at 48 kHz the `micros` the plan was given at
    /// `setting`'s rate, the host's `events` gridded from each block's start, and, when the
    /// plan renders `narrow` (binary32), its render compared unrounded, as `unrounded` tells.
    fn caught(
        boxes: &[TestBox],
        (events, acting, frames, block, limit): (&[Event], &[Event], u64, NonZeroU64, Limit),
        (micros, setting, narrow): (u32, Setting, bool),
        expected: &Trace,
        (refuses, unrounded): (Refuses<'_>, Refuses<'_>),
    ) -> Result<[bool; 8], TestCaseError> {
        let fail =
            |error: audio_testkit::cascade::CascadeError| TestCaseError::fail(format!("{error:?}"));
        let [given, unset] =
            broken(boxes, acting, frames, block, limit, expected)?.map(|broken| refuses(&broken));
        let mut cheats = [false; 3];
        for (seen, cheat) in cheats.iter_mut().zip(ENGINE_CHEATS) {
            let render = cheated(boxes, acting, frames, block, Some(limit), cheat).map_err(fail)?;
            *seen = refuses(&render);
        }
        let [last, counted, deepest] = cheats;
        let at_48 = u64::from(micros).saturating_mul(48_000).div_ceil(1_000_000);
        let deferring_at_48 = Limit {
            deferral: at_48,
            backlog: limit.capacity.saturating_mul(at_48),
            ..limit
        };
        let rate =
            refuses(&limited(boxes, acting, frames, block, Some(deferring_at_48)).map_err(fail)?);
        let from_block = gridded_from_block(events, setting.quantum, block.get(), frames);
        let grid = refuses(&limited(boxes, &from_block, frames, block, Some(limit)).map_err(fail)?);
        let rounding = narrow && unrounded(expected);
        Ok([given, unset, last, counted, deepest, rate, grid, rounding])
    }

    /// The law on one case at the engine block `N`, over three blocks, rendering in the
    /// precision `S` at `setting`'s rate, the host's events on its grid.
    fn law<S: Sample, const N: usize>(
        (boxes, events, capacity, drops, short): &Case,
        setting: Setting,
    ) -> Result<Shown, TestCaseError> {
        let frames = u64::try_from(N.saturating_mul(3)).unwrap_or(u64::MAX);
        // A few frames, or ten times the render, where no event is overloaded for its age or
        // its backlog.
        let longest = short.map_or(frames.saturating_mul(10), u64::from);
        let limit = Limit {
            capacity: u64::from(*capacity),
            overflow: if *drops {
                Overflow::Drop
            } else {
                Overflow::Defer
            },
            deferral: longest,
            backlog: u64::from(*capacity).saturating_mul(longest),
            one_per_inlet: true,
        };
        let block = NonZeroU64::new(u64::try_from(N).unwrap_or(1)).unwrap_or(NonZeroU64::MIN);
        let acting = gridded(events, setting.quantum, frames);
        let expected = limited(boxes, &acting, frames, block, Some(limit))
            .map_err(|error| TestCaseError::fail(format!("{error:?}")))?;
        let overflow = if *drops {
            EventOverflow::Drop
        } else {
            EventOverflow::Defer
        };
        // In microseconds: the greatest whole count at or below `longest` frames at the
        // case's rate, short of it by less than a microsecond, under 0.384 frames at every
        // rate of the matrix, so that the plan, rounding frames up, defers at most `longest`.
        let longest = longest
            .saturating_mul(1_000_000)
            .checked_div(u64::from(setting.hz))
            .and_then(|micros| u32::try_from(micros).ok())
            .unwrap_or(u32::MAX);
        let fixed =
            u16::try_from(*capacity).map_err(|error| TestCaseError::fail(error.to_string()))?;
        let delivery = Delivery::of(EventCapacity::Fixed(fixed), overflow, longest)
            .map_err(|error| TestCaseError::fail(error.to_string()))?;
        let rate =
            SampleRate::new(setting.hz).map_err(|error| TestCaseError::fail(error.to_string()))?;
        let quantum = audio_core::EventQuantum::of(setting.quantum)
            .ok_or_else(|| TestCaseError::fail("a quantum of no frame"))?;
        let mut plan = Plan::<S, Box<dyn BoxInstance<S, N>>, N>::build_with(
            &patch(boxes).quantized(quantum),
            &[Spec::clone(&RELAY), Spec::clone(&TAPS)],
            rate,
            audio_core::ExecutionMode::Offline,
            delivery,
            audio_core::EventBudget::COMMON,
        )
        .map_err(|error| TestCaseError::fail(error.to_string()))?;
        let host = host_events(events);
        let mut out = vec![[S::ZERO; N]; OUTLETS * MOST_BOXES];
        // Room for the whole render, so that only the plan could use the heap.
        let mut rendered: Vec<Vec<f64>> = (0..OUTLETS * MOST_BOXES)
            .map(|_| Vec::with_capacity(N.saturating_mul(3)))
            .collect();
        let ((), operations) = heap_operations_during(|| {
            let mut rest: &[HostEvent] = &host;
            for _ in 0..3_u8 {
                let given = plan.process_with(&mut out, &[], rest).events;
                rest = rest.get(given..).unwrap_or_default();
                for (channel, samples) in rendered.iter_mut().zip(&out) {
                    channel.extend(samples.iter().map(|sample| sample.to_binary64().raw()));
                }
            }
        })
        .map_err(|error| TestCaseError::fail(format!("{error:?}")))?;
        let report = plan.event_report();
        proptest::prop_assert_eq!(report.stopped, 0, "nothing stopped");
        let shown = (
            (
                report.deferred,
                report.dropped,
                report.overloaded,
                report.refused,
                report.late,
            ),
            rendered.as_slice(),
        );
        let rounded: fn(f64) -> f64 = |value| of::<S>(value).to_binary64().raw();
        let unchanged = |_: usize, received: &[Received]| levels(received, &[], true, frames);
        if let Some(difference) = differs(&expected, shown, frames, rounded, &unchanged) {
            return Err(TestCaseError::fail(difference));
        }
        proptest::prop_assert_eq!(operations, 0, "no heap operation");
        let refuses =
            |render: &Trace| differs(render, shown, frames, rounded, &unchanged).is_some();
        let unrounded =
            |render: &Trace| differs(render, shown, frames, |value| value, &unchanged).is_some();
        let narrow = rounded(0.1).to_bits() != 0.1_f64.to_bits();
        let caught = caught(
            boxes,
            (events, &acting, frames, block, limit),
            (longest, setting, narrow),
            &expected,
            (&refuses, &unrounded),
        )?;
        Ok((
            report.deferred > 0,
            report.dropped > 0,
            report.overloaded > 0,
            report.refused > 0,
            caught,
        ))
    }

    /// The reservation `boxes` make deferring at most a millisecond under `capacity`, as the
    /// plan reports it, and the bytes its build kept on the heap.
    fn kept<const N: usize>(
        boxes: &[TestBox],
        capacity: u32,
    ) -> Result<(u64, usize), TestCaseError> {
        let patch = patch(boxes);
        let specs = [Spec::clone(&RELAY), Spec::clone(&TAPS)];
        let rate = SampleRate::new(HZ).map_err(|error| TestCaseError::fail(error.to_string()))?;
        let fixed =
            u16::try_from(capacity).map_err(|error| TestCaseError::fail(error.to_string()))?;
        let delivery = Delivery::of(EventCapacity::Fixed(fixed), EventOverflow::Defer, 1_000)
            .map_err(|error| TestCaseError::fail(error.to_string()))?;
        let (plan, bytes) = heap_bytes_during(|| {
            Plan::<Binary64, Box<dyn BoxInstance<Binary64, N>>, N>::build_with(
                &patch,
                &specs,
                rate,
                audio_core::ExecutionMode::Offline,
                delivery,
                audio_core::EventBudget::COMMON,
            )
        })
        .map_err(|error| TestCaseError::fail(format!("{error:?}")))?;
        let plan = plan.map_err(|error| TestCaseError::fail(error.to_string()))?;
        Ok((plan.event_bytes(), bytes))
    }

    /// The memory of a plan's delivery (finding C06 of the deep review of block 4 part 3): two
    /// builds of one graph under two capacities keep on the heap exactly the difference of the
    /// bytes their plans report, at every engine block, so that the report counts every buffer
    /// that grows with the capacity at its size on this 64-bit host, and each is within the
    /// budget. Refuses a buffer left out of the count, or counted at another size.
    #[test]
    fn keeps_on_the_heap_the_bytes_its_delivery_reports_at_every_capacity() {
        let varied = core::cell::Cell::new(0_u32);
        let mut runner = runner(256);
        let result = runner.run(&(cases(48), 1..=4_u32), |((boxes, _, one, _, _), other)| {
            for (reported, bytes) in [
                (kept::<16>(&boxes, one)?, kept::<16>(&boxes, other)?),
                (kept::<64>(&boxes, one)?, kept::<64>(&boxes, other)?),
            ]
            .map(|((first, first_bytes), (second, second_bytes))| {
                (
                    i128::from(second) - i128::from(first),
                    i128::try_from(second_bytes).unwrap_or(i128::MAX)
                        - i128::try_from(first_bytes).unwrap_or(i128::MAX),
                )
            }) {
                proptest::prop_assert_eq!(bytes, reported, "kept and reported apart");
            }
            for (reported, _) in [kept::<16>(&boxes, one)?, kept::<64>(&boxes, other)?] {
                proptest::prop_assert!(reported <= audio_core::DEFAULT_EVENT_BYTES);
            }
            varied.set(varied.get().saturating_add(u32::from(one != other)));
            Ok(())
        });
        assert_eq!(result.map_err(|error| error.to_string()), Ok(()));
        // The control: most cases compare two capacities, whose reservations differ.
        assert!(
            varied.get() >= 128,
            "{} cases of two capacities",
            varied.get()
        );
    }

    /// The worst case of a frame of `boxes`, computed apart from the engine from decision 4's
    /// words: in plan order (every cable runs forward), a relay hears one host event a frame on
    /// each of its two event inlets and what every cable into one of them carries, and sends
    /// [`Relay`]'s declared events for each event it hears and its own a frame; a frame's box
    /// events are what every cable carries, a cable into a level counted once and never heard.
    fn worst_case(boxes: &[TestBox]) -> u64 {
        worst_case_with(
            boxes,
            (
                u64::from(<Relay as Create<3>>::EVENTS_PER_EVENT),
                u64::from(<Relay as Create<3>>::EVENTS_PER_FRAME),
            ),
        )
    }

    /// [`worst_case`] for boxes sending `per_event` events for each they hear and `own` of
    /// their own a frame: [`Relay`]'s declarations, or, for the auto arm's kept cheat, others.
    fn worst_case_with(boxes: &[TestBox], (per_event, own): (u64, u64)) -> u64 {
        let mut heard = vec![2_u64; boxes.len()];
        let mut total = 0_u64;
        for (place, test_box) in boxes.iter().enumerate() {
            let sent = heard
                .get(place)
                .copied()
                .unwrap_or_default()
                .saturating_mul(per_event)
                .saturating_add(own);
            for cable in &test_box.cables {
                total = total.saturating_add(sent);
                if cable.inlet != LEVEL
                    && let Some(to) = heard.get_mut(cable.to)
                {
                    *to = to.saturating_add(sent);
                }
            }
        }
        total
    }

    /// The default delivery on one graph at the engine block `N`, over three blocks, given
    /// `events`, at most one a frame into each event inlet: its worst case and capacity are
    /// [`worst_case`]'s, capped by the ceiling, it neither defers, drops, overloads, refuses
    /// nor stops anything, and it renders what the reference renders with no limit.
    fn auto<const N: usize>(boxes: &[TestBox], events: &[Event]) -> Result<bool, TestCaseError> {
        let frames = u64::try_from(N.saturating_mul(3)).unwrap_or(u64::MAX);
        let block = NonZeroU64::new(u64::try_from(N).unwrap_or(1)).unwrap_or(NonZeroU64::MIN);
        let expected = limited(boxes, events, frames, block, None)
            .map_err(|error| TestCaseError::fail(format!("{error:?}")))?;
        let rate = SampleRate::new(HZ).map_err(|error| TestCaseError::fail(error.to_string()))?;
        let mut plan = Plan::<Binary64, Box<dyn BoxInstance<Binary64, N>>, N>::build_with(
            &patch(boxes),
            &[Spec::clone(&RELAY), Spec::clone(&TAPS)],
            rate,
            audio_core::ExecutionMode::Offline,
            Delivery::default(),
            audio_core::EventBudget::COMMON,
        )
        .map_err(|error| TestCaseError::fail(error.to_string()))?;
        let host = host_events(events);
        let mut out = vec![[Binary64::ZERO; N]; OUTLETS * MOST_BOXES];
        let mut rendered: Vec<Vec<f64>> = (0..OUTLETS * MOST_BOXES)
            .map(|_| Vec::with_capacity(N.saturating_mul(3)))
            .collect();
        let mut rest: &[HostEvent] = &host;
        for _ in 0..3_u8 {
            let given = plan.process_with(&mut out, &[], rest).events;
            rest = rest.get(given..).unwrap_or_default();
            for (channel, samples) in rendered.iter_mut().zip(&out) {
                channel.extend(samples.iter().map(|sample| sample.raw()));
            }
        }
        let report = plan.event_report();
        let unchanged = |_: usize, received: &[Received]| levels(received, &[], true, frames);
        let worst = worst_case(boxes);
        let ceiling = u64::from(audio_core::DEFAULT_CEILING_BYTES / audio_core::QUEUED_EVENT_BYTES);
        proptest::prop_assert_eq!(
            (report.worst_case, u64::from(report.capacity)),
            (worst, worst.min(ceiling)),
            "the worst case and the capacity"
        );
        proptest::prop_assert_eq!(report.stopped, 0, "nothing stopped");
        let shown = (
            (
                report.deferred,
                report.dropped,
                report.overloaded,
                report.refused,
                report.late,
            ),
            rendered.as_slice(),
        );
        if let Some(difference) = differs(&expected, shown, frames, |value| value, &unchanged) {
            return Err(TestCaseError::fail(difference));
        }
        // The kept cheat (finding C02 of the deep review of the event delivery): a worst case
        // not read from the declarations, one event relayed for each heard, differs from the
        // plan's wherever a relay relays what it hears down a cable.
        Ok(worst_case_with(
            boxes,
            (1, u64::from(<Relay as Create<3>>::EVENTS_PER_FRAME)),
        ) != report.worst_case)
    }

    /// The auto capacity (finding C16 of the deep review of block 4 part 3): under the default
    /// delivery, a plan's worst case is the one decision 4 defines, counted apart from the
    /// engine, its capacity that worst case below the ceiling, and below the ceiling nothing
    /// is ever deferred, dropped or overloaded, at every engine block: the plan renders what
    /// the reference renders with no limit. Refuses a worst case leaving out the cables into a
    /// level, or hearing them, and the host's events left out of what a box hears; and keeps
    /// its cheat, a worst case not read from the declarations, refused in a counted share.
    #[test]
    fn delivers_all_below_the_ceiling_at_the_worst_case_under_the_default_at_every_engine_block() {
        let (into_levels, below) = (core::cell::Cell::new(0_u32), core::cell::Cell::new(0_u32));
        let cheat_refused = core::cell::Cell::new(0_u32);
        let mut runner = runner(1_024);
        let result = runner.run(&cases(48), |(boxes, mut events, _, _, _)| {
            // At most one host event a frame into each event inlet, as decision 19 takes them.
            events.sort_by_key(|event| (event.frame, event.to, event.inlet));
            events.dedup_by_key(|event| (event.frame, event.to, event.inlet));
            let refused = [
                auto::<16>(&boxes, &events)?,
                auto::<32>(&boxes, &events)?,
                auto::<64>(&boxes, &events)?,
            ];
            cheat_refused.set(
                cheat_refused
                    .get()
                    .saturating_add(u32::from(refused.contains(&true))),
            );
            let levels = boxes
                .iter()
                .any(|test_box| test_box.cables.iter().any(|cable| cable.inlet == LEVEL));
            into_levels.set(into_levels.get().saturating_add(u32::from(levels)));
            let ceiling =
                u64::from(audio_core::DEFAULT_CEILING_BYTES / audio_core::QUEUED_EVENT_BYTES);
            below.set(
                below
                    .get()
                    .saturating_add(u32::from(worst_case(&boxes) < ceiling)),
            );
            Ok(())
        });
        assert_eq!(result.map_err(|error| error.to_string()), Ok(()));
        // The control: an eighth of the cases at least are graphs with a cable into a level,
        // which the worst case counts once and never as heard, and as many below the ceiling,
        // which defer nothing.
        let (into_levels, below) = (into_levels.into_inner(), below.into_inner());
        assert!(
            into_levels >= 128 && below >= 128,
            "{into_levels} into levels, {below} below"
        );
        // The kept cheat refused in as large a share.
        let cheat_refused = cheat_refused.into_inner();
        assert!(cheat_refused >= 128, "{cheat_refused} refused");
    }

    /// A change the host gives a parameter of the relay at `to`: its level, or its `every`,
    /// which a relay reads only when created, so that a change of it changes nothing.
    #[derive(Debug, Clone, Copy)]
    struct HostChange {
        /// The frame it is stamped at.
        frame: u64,
        /// The box, by its place in the graph.
        to: usize,
        /// Whether it sets the level, else `every`.
        level: bool,
        /// Its value, within both parameters' ranges.
        value: f64,
        /// Its ramp, in microseconds, which a stepped level ignores.
        ramp: Option<u64>,
    }

    /// What a case of [`changed`] showed: whether a host change and a box event met at one
    /// frame of one level, and whether each broken merge of the two would have failed it:
    /// the box events of a frame taken before its host changes, and the host's changes of
    /// another parameter of the box given to its level.
    type Merged = [bool; 3];

    /// `events` with at most one into each event inlet at each frame of the grid of
    /// `quantum`, as decision 19 takes them: the first of each, `events` being in frame order.
    fn one_a_frame(events: &[Event], quantum: u64) -> Vec<Event> {
        let mut kept = alloc::collections::BTreeSet::new();
        events
            .iter()
            .filter(|event| {
                let at = event.frame.div_ceil(quantum).saturating_mul(quantum);
                kept.insert((at, event.to, event.inlet))
            })
            .copied()
            .collect()
    }

    /// Three blocks of `plan` given the host's `events` and `changes`, each block taking what
    /// acts in it: the samples, channel by channel, as the output box reads them.
    fn with_changes<const N: usize>(
        plan: &mut Plan<Binary64, Box<dyn BoxInstance<Binary64, N>>, N>,
        events: &[Event],
        changes: &[audio_core::Change],
    ) -> Vec<Vec<f64>> {
        let host = host_events(events);
        let mut out = vec![[Binary64::ZERO; N]; OUTLETS * MOST_BOXES];
        let mut rendered: Vec<Vec<f64>> = (0..OUTLETS * MOST_BOXES)
            .map(|_| Vec::with_capacity(N.saturating_mul(3)))
            .collect();
        let (mut later, mut rest): (&[audio_core::Change], &[HostEvent]) = (changes, &host);
        for _ in 0..3_u8 {
            let taken = plan.process_with(&mut out, later, rest);
            later = later.get(taken.changes..).unwrap_or_default();
            rest = rest.get(taken.events..).unwrap_or_default();
            for (channel, samples) in rendered.iter_mut().zip(&out) {
                channel.extend(samples.iter().map(|sample| sample.raw()));
            }
        }
        rendered
    }

    /// The host's changes beside box events into one level (finding C14 of the deep review of
    /// block 4 part 3): under the default delivery, which defers nothing, at the engine block
    /// `N` over three blocks, the host's events and `changes` on the grid of `quantum`, each
    /// relay's level is, at each frame, the last of the host's changes of it acting at that
    /// frame, then the last box event into it of that frame, as written in this test from
    /// decision 4's words, and everything else is as the reference renders it. `changes` are
    /// in frame order, as a caller's queue gives them (decision 19).
    fn changed<const N: usize>(
        boxes: &[TestBox],
        events: &[Event],
        changes: &[HostChange],
        quantum: u64,
    ) -> Result<Merged, TestCaseError> {
        let frames = u64::try_from(N.saturating_mul(3)).unwrap_or(u64::MAX);
        let block = NonZeroU64::new(u64::try_from(N).unwrap_or(1)).unwrap_or(NonZeroU64::MIN);
        let events = one_a_frame(events, quantum);
        let events = events.as_slice();
        let acting = gridded(events, quantum, frames);
        let expected = limited(boxes, &acting, frames, block, None)
            .map_err(|error| TestCaseError::fail(format!("{error:?}")))?;
        let rate = SampleRate::new(HZ).map_err(|error| TestCaseError::fail(error.to_string()))?;
        let grid = audio_core::EventQuantum::of(quantum)
            .ok_or_else(|| TestCaseError::fail("a quantum of no frame"))?;
        let mut plan = Plan::<Binary64, Box<dyn BoxInstance<Binary64, N>>, N>::build_with(
            &patch(boxes).quantized(grid),
            &[Spec::clone(&RELAY), Spec::clone(&TAPS)],
            rate,
            audio_core::ExecutionMode::Offline,
            Delivery::default(),
            audio_core::EventBudget::COMMON,
        )
        .map_err(|error| TestCaseError::fail(error.to_string()))?;
        let given: Vec<audio_core::Change> = changes
            .iter()
            .filter_map(|change| {
                let name = if change.level { "level" } else { "every" };
                plan.param(id(change.to), name).map(|param| {
                    audio_core::Change::at(change.frame, param, change.value, change.ramp)
                })
            })
            .collect();
        proptest::prop_assert_eq!(given.len(), changes.len(), "every change has its parameter");
        let rendered = with_changes(&mut plan, events, &given);
        let report = plan.event_report();
        proptest::prop_assert_eq!(report.stopped, 0, "nothing stopped");
        let shown = (
            (
                report.deferred,
                report.dropped,
                report.overloaded,
                report.refused,
                report.late,
            ),
            rendered.as_slice(),
        );
        // The host's changes of the box at `place`, each at the frame it acts at on the grid,
        // those of its level alone or, as a merge without its filter by parameter, them all.
        let of_host = |place: usize, every_parameter: bool| -> Vec<(u64, f64)> {
            changes
                .iter()
                .filter(|change| change.to == place && (change.level || every_parameter))
                .map(|change| {
                    (
                        change.frame.div_ceil(quantum).saturating_mul(quantum),
                        change.value,
                    )
                })
                .collect()
        };
        let merged = |host_first: bool, every_parameter: bool| {
            move |place: usize, received: &[Received]| {
                levels(
                    received,
                    &of_host(place, every_parameter),
                    host_first,
                    frames,
                )
            }
        };
        if let Some(difference) = differs(
            &expected,
            shown,
            frames,
            |value| value,
            &merged(true, false),
        ) {
            return Err(TestCaseError::fail(difference));
        }
        // The kept cheats, as the reference renders them: each must differ from the plan's
        // render in a counted share of the cases.
        let boxes_first = differs(
            &expected,
            shown,
            frames,
            |value| value,
            &merged(false, false),
        );
        let unfiltered = differs(&expected, shown, frames, |value| value, &merged(true, true));
        let met = expected
            .received
            .iter()
            .enumerate()
            .any(|(place, received)| {
                of_host(place, false).iter().any(|&(frame, _)| {
                    received
                        .iter()
                        .any(|event| event.inlet == LEVEL && event.frame == frame)
                })
            });
        Ok([met, boxes_first.is_some(), unfiltered.is_some()])
    }

    /// Rule 1 of "Events into a parameter" (decision 4; finding C14 of the deep review of block
    /// 4 part 3), as a law over random graphs, host events and host changes of the relays'
    /// levels, with and without a ramp, which a stepped level ignores, and of another of their
    /// parameters, on a grid drawn from [`QUANTA`], at engine blocks of 16 and 32 frames: the
    /// host's changes of a frame first, then its box events, each parameter its own. Keeps two
    /// cheats, as [`changed`] renders them, each refused in a counted share of the cases: the
    /// box events of a frame before its host changes, and a merge without its filter by
    /// parameter. A deferred box event's order against its frame's host changes is not drawn:
    /// the default delivery defers nothing here.
    #[test]
    fn takes_the_host_s_changes_of_a_frame_first_then_its_box_events_at_every_engine_block() {
        let shown: [core::cell::Cell<u32>; 3] = Default::default();
        let mut runner = runner(1_024);
        let drawn = cases(48).prop_flat_map(|(boxes, events, _, _, _)| {
            let count = boxes.len();
            (
                proptest::strategy::Just(boxes),
                proptest::strategy::Just(events),
                vec(
                    (
                        0..48_u64,
                        0..count,
                        proptest::bool::weighted(0.75),
                        5..=8_u8,
                        proptest::option::of(500..=2_000_u64),
                    ),
                    0..=8,
                ),
                0..QUANTA.len(),
            )
        });
        let result = runner.run(&drawn, |(boxes, mut events, drawn, quantum)| {
            // At most one host event a frame into each event inlet, as decision 19 takes them.
            events.sort_by_key(|event| (event.frame, event.to, event.inlet));
            events.dedup_by_key(|event| (event.frame, event.to, event.inlet));
            let mut changes: Vec<HostChange> = drawn
                .into_iter()
                .map(|(frame, to, level, value, ramp)| HostChange {
                    frame,
                    to,
                    level,
                    value: f64::from(value),
                    ramp,
                })
                .collect();
            changes.sort_by_key(|change| change.frame);
            let quantum = QUANTA.get(quantum).copied().unwrap_or(1);
            let twice = |frame: u64| frame.saturating_mul(2);
            let seen_16 = changed::<16>(&boxes, &events, &changes, quantum)?;
            let seen_32 = changed::<32>(
                &boxes,
                &events
                    .iter()
                    .map(|event| Event {
                        frame: twice(event.frame),
                        ..*event
                    })
                    .collect::<Vec<_>>(),
                &changes
                    .iter()
                    .map(|change| HostChange {
                        frame: twice(change.frame),
                        ..*change
                    })
                    .collect::<Vec<_>>(),
                quantum,
            )?;
            for (count, (at_16, at_32)) in shown.iter().zip(seen_16.into_iter().zip(seen_32)) {
                count.set(count.get().saturating_add(u32::from(at_16 || at_32)));
            }
            Ok(())
        });
        assert_eq!(result.map_err(|error| error.to_string()), Ok(()));
        // The regime and the cheats, each reached by a share of the cases: a host change and a
        // box event at one frame of one level, the box events taken first refused, and the
        // merge without its filter refused.
        let shown = shown.map(core::cell::Cell::into_inner);
        assert!(shown.iter().all(|&count| count >= 16), "{shown:?}");
    }

    /// The grids of the host's events the law draws, in frames: each frame, a grid that
    /// divides every engine block, and grids that divide none.
    const QUANTA: [u64; 4] = [1, 2, 5, 7];

    /// The engine blocks the law draws beside 16 frames, each case's events spread over its
    /// render in proportion.
    const BLOCKS: [usize; 3] = [32, 64, 128];

    /// The law at 16 frames a block and at `BLOCKS[block]`, the case's events spread in
    /// proportion, rendering in `S`.
    fn at_blocks<S: Sample>(
        case: &Case,
        setting: Setting,
        block: usize,
    ) -> Result<[Shown; 2], TestCaseError> {
        let spread = |scale: u64| -> Case {
            (
                case.0.clone(),
                case.1
                    .iter()
                    .map(|event| Event {
                        frame: event.frame.saturating_mul(scale),
                        ..*event
                    })
                    .collect(),
                case.2,
                case.3,
                case.4,
            )
        };
        let first = law::<S, 16>(case, setting)?;
        let second = match block {
            0 => law::<S, 32>(&spread(2), setting)?,
            1 => law::<S, 64>(&spread(4), setting)?,
            _ => law::<S, 128>(&spread(8), setting)?,
        };
        Ok([first, second])
    }

    /// The event law (findings C15 and C83 of the deep review of block 4 part 3): over random
    /// graphs, capacities, overflows and short deferrals, a plan renders and reports what the
    /// reference renders and counts, and no event late (an offline render given every event at once
    /// has none, so the law holds no late count: `audio-core`'s
    /// `counts_the_late_events_given_at_once_alike_at_every_engine_block` does), at 16 frames a
    /// block and at an engine block drawn from [`BLOCKS`], in a precision drawn, at a rate of the
    /// test matrix drawn and with the host's events on a grid drawn from [`QUANTA`], gridded apart
    /// from the engine. Each value of each dimension is reached by a counted share of the cases, so
    /// that a plan reading one rate, one grid or one precision for all fails.
    #[test]
    fn delivers_the_events_the_reference_delivers_at_each_engine_block() {
        let shown: [core::cell::Cell<u32>; 13] = Default::default();
        let rates: [core::cell::Cell<u32>; 8] = Default::default();
        let quanta: [core::cell::Cell<u32>; 4] = Default::default();
        let blocks: [core::cell::Cell<u32>; 3] = Default::default();
        let precisions: [core::cell::Cell<u32>; 2] = Default::default();
        assert_eq!(
            rates.len(),
            audio_testkit::matrix::SAMPLE_RATES.len(),
            "a count per rate"
        );
        let tick = |cells: &[core::cell::Cell<u32>], at: usize| {
            if let Some(cell) = cells.get(at) {
                cell.set(cell.get().saturating_add(1));
            }
        };
        let mut runner = runner(1_024);
        let drawn = (
            cases(48),
            0..audio_testkit::matrix::SAMPLE_RATES.len(),
            0..QUANTA.len(),
            0..BLOCKS.len(),
            proptest::bool::ANY,
        );
        let result = runner.run(&drawn, |(case, rate, quantum, block, narrow)| {
            let setting = Setting {
                hz: audio_testkit::matrix::SAMPLE_RATES
                    .get(rate)
                    .copied()
                    .unwrap_or(HZ),
                quantum: QUANTA.get(quantum).copied().unwrap_or(1),
            };
            let [at_16, at_other] = if narrow {
                at_blocks::<Binary32>(&case, setting, block)?
            } else {
                at_blocks::<Binary64>(&case, setting, block)?
            };
            tick(&rates, rate);
            tick(&quanta, quantum);
            tick(&blocks, block);
            tick(&precisions, usize::from(narrow));
            let (deferred_16, dropped_16, overloaded_16, refused_16, caught_16) = at_16;
            let (deferred_2, dropped_2, overloaded_2, refused_2, caught_2) = at_other;
            let caught: Vec<bool> = caught_16
                .iter()
                .zip(caught_2)
                .map(|(seen_16, seen_other)| *seen_16 || seen_other)
                .collect();
            let unsorted = case
                .1
                .windows(2)
                .any(|pair| matches!(pair, [first, second] if second.frame < first.frame));
            let regimes = [
                deferred_16 || deferred_2,
                dropped_16 || dropped_2,
                overloaded_16 || overloaded_2,
                refused_16 || refused_2,
                unsorted,
            ];
            for (count, seen) in shown.iter().zip(regimes.into_iter().chain(caught)) {
                count.set(count.get().saturating_add(u32::from(seen)));
            }
            Ok(())
        });
        assert_eq!(result.map_err(|error| error.to_string()), Ok(()));
        // The regimes the law was written for, each reached by a share of the cases: deferrals,
        // drops, overloads past a short deferral, host events refused past one an inlet and a
        // frame, host events given out of frame order, events into a level, which the law
        // tells from each broken delivery of them (given to the box's bodies, never set), each
        // kept engine cheat refused, and each dimension's cheat refused (the reference
        // deferring as at 48 kHz, the grid from each block's start, binary32 unrounded).
        let shown = shown.map(core::cell::Cell::into_inner);
        assert!(shown.iter().all(|&count| count >= 16), "{shown:?}");
        // Every rate, grid, engine block and precision, each by a share of the cases. The
        // runner's seed fixes the draws; of 1,024 drawn uniformly, a rate is drawn 128 times
        // on average, a grid 256, a block 341 and a precision 512, and 64, half the least,
        // leaves room for another seed: fewer for a rate has a chance below exp(-16), under
        // 10^-6 (a Chernoff bound on a binomial of 1,024 draws at 1/8).
        let counts: Vec<u32> = rates
            .iter()
            .chain(&quanta)
            .chain(&blocks)
            .chain(&precisions)
            .map(core::cell::Cell::get)
            .collect();
        assert!(counts.iter().all(|&count| count >= 64), "{counts:?}");
    }

    /// A flood of `count` relays, each relaying twice what it hears and sending every frame,
    /// cabled to every later box on its first two inlets, and a host event into each event
    /// inlet of each box at every frame of `frames`.
    fn flood(count: usize, frames: u64) -> (Vec<TestBox>, Vec<Event>) {
        let boxes = (0..count)
            .map(|place| TestBox {
                sends: 2,
                sends_every: NonZeroU32::new(1),
                cables: (place.saturating_add(1)..count)
                    .flat_map(|to| [0_u8, 1].map(|inlet| Cable { to, inlet }))
                    .collect(),
            })
            .collect();
        let events = (0..frames)
            .flat_map(|frame| {
                (0..count).flat_map(move |to| {
                    [0_u8, 1].map(|inlet| Event {
                        frame,
                        to,
                        inlet,
                        value: 1.0,
                    })
                })
            })
            .collect();
        (boxes, events)
    }

    /// The flood under deferral: every box sends all it declares and every event inlet takes a
    /// host event at every frame, past a capacity of 1 to 4, deferring at most 1 or 2 frames
    /// or longer than the render, at 16 and 32 frames a block. The plan renders and counts
    /// what the reference does: the reference holds no room, so an event the plan's rooms
    /// could not hold would show as a difference. That the rooms the backlog sizes fill is
    /// not shown here: their peak occupancy needs a formula of its own, kept for the step that
    /// changes the delivery's sizing.
    #[test]
    fn defers_a_flood_as_the_reference_does_at_every_engine_block() {
        let mut seen = Vec::new();
        // The corners: two relays and four, a capacity of 1 and of 4, a deferral of 1 frame and
        // one longer than the render.
        for count in [2_usize, 4] {
            for capacity in [1_u32, 4] {
                for short in [Some(1_u8), None] {
                    let (boxes_16, events_16) = flood(count, 48);
                    let at_16 = law::<Binary64, 16>(
                        &(boxes_16, events_16, capacity, false, short),
                        AT_FRAMES,
                    )
                    .expect("as the reference at 16 frames a block");
                    let (boxes_32, events_32) = flood(count, 96);
                    let at_32 = law::<Binary64, 32>(
                        &(boxes_32, events_32, capacity, false, short),
                        AT_FRAMES,
                    )
                    .expect("as the reference at 32 frames a block");
                    assert_eq!(
                        (at_16.0, at_16.2),
                        (at_32.0, at_32.2),
                        "alike at both blocks"
                    );
                    seen.push((count, capacity, short, at_16.0, at_16.2));
                }
            }
        }
        // Every flood defers, its demand past any capacity of 4; each deferring at most 1 frame
        // overloads by age, and the four relays' floods deferred past the render overload by
        // their backlog, which the two relays' never fill: each corner by what binds it.
        assert_eq!(
            seen,
            [
                (2, 1, Some(1), true, true),
                (2, 1, None, true, false),
                (2, 4, Some(1), true, true),
                (2, 4, None, true, false),
                (4, 1, Some(1), true, true),
                (4, 1, None, true, true),
                (4, 4, Some(1), true, true),
                (4, 4, None, true, true),
            ]
        );
    }

    /// The backlog shared across engine blocks (finding C02 of the deep review of block 4
    /// part 3): A relays to X and B to Y, X running before Y, each relay sending two events
    /// down each of its cables for each it receives, B into both of Y's inlets and A into
    /// both of X's and its level. At frame 3 the host gives B one event into each inlet,
    /// eight box events for Y, and at frame 15 A one, six for X, under a capacity of one box
    /// event a frame deferred at most eight frames, a backlog of eight. Y defers seven from
    /// frame 3 and X five from frame 15, none past the backlog of its frame, at every engine
    /// block; a backlog counting X's carry past a block's end would overload Y's.
    #[test]
    fn bounds_each_frame_s_deferrals_alike_at_every_engine_block() {
        let relay = |inlets: &[(usize, u8)]| TestBox {
            sends: 2,
            sends_every: None,
            cables: inlets
                .iter()
                .map(|&(to, inlet)| Cable { to, inlet })
                .collect(),
        };
        let still = TestBox {
            sends: 0,
            sends_every: None,
            cables: Vec::new(),
        };
        let boxes = vec![
            relay(&[(2, 0), (2, 1), (2, LEVEL)]),
            relay(&[(3, 0), (3, 1)]),
            still.clone(),
            still,
        ];
        let host = |frame: u64, to: usize, inlet: u8| Event {
            frame,
            to,
            inlet,
            value: 1.0,
        };
        let at = |scale: u64| -> Vec<Event> {
            vec![
                host(3_u64.saturating_mul(scale), 1, 0),
                host(3_u64.saturating_mul(scale), 1, 1),
                host(15_u64.saturating_mul(scale), 0, 0),
            ]
        };
        // The counts the doc states, exactly (finding C50 of the deep review of the event
        // delivery), in the reference the law holds the plan to, at both blocks: seven
        // deferred from frame 3 and five from frame 15, each frame's backlog, none overloaded.
        // The report counts each deferral, an event deferred again counted again: frames 4
        // to 10 deliver one a frame of the seven, deferring the rest, 7 + 6 + ... + 1 = 28,
        // and frames 16 to 20 the five, 5 + 4 + ... + 1 = 15: 43.
        let limit = Limit {
            capacity: 1,
            overflow: Overflow::Defer,
            deferral: 8,
            backlog: 8,
            one_per_inlet: true,
        };
        for (scale, frames_a_block) in [(1_u64, 16_u64), (2, 32)] {
            let block = NonZeroU64::new(frames_a_block).expect("a block");
            let frames = frames_a_block.saturating_mul(3);
            let trace = limited(&boxes, &at(scale), frames, block, Some(limit)).expect("a render");
            assert_eq!(
                (trace.deferred, trace.overloaded),
                (28 + 15, 0),
                "seven and five deferred, none overloaded, at {frames_a_block} frames a block"
            );
        }
        let shown_16 = law::<Binary64, 16>(&(boxes.clone(), at(1), 1, false, Some(8)), AT_FRAMES)
            .expect("as the reference");
        let shown_32 = law::<Binary64, 32>(&(boxes, at(2), 1, false, Some(8)), AT_FRAMES)
            .expect("as the reference");
        assert_eq!(
            (shown_16.0, shown_16.2, shown_32.0, shown_32.2),
            (true, false, true, false),
            "deferred, nothing overloaded"
        );
    }

    /// The host's events against a pool of a block (finding C03 of the deep review of block 4
    /// part 3): twenty host events at frame 0 into one inlet of a box. An inlet takes one a
    /// frame, so nineteen are refused at every engine block, never as many as a block's pool
    /// leaves no room for.
    #[test]
    fn refuses_alike_at_every_engine_block_past_one_host_event_an_inlet_and_a_frame() {
        let boxes = vec![TestBox {
            sends: 0,
            sends_every: None,
            cables: Vec::new(),
        }];
        let events: Vec<Event> = (1..=20_u8)
            .map(|value| Event {
                frame: 0,
                to: 0,
                inlet: 0,
                value: f64::from(value),
            })
            .collect();
        let limit = Limit {
            capacity: 1,
            overflow: Overflow::Defer,
            deferral: 1,
            backlog: 1,
            one_per_inlet: true,
        };
        for frames_a_block in [16, 32] {
            let block = NonZeroU64::new(frames_a_block).expect("a block");
            let trace = limited(&boxes, &events, 48, block, Some(limit)).expect("a render");
            assert_eq!(trace.refused, 19, "{frames_a_block} frames a block");
        }
        let shown_16 = law::<Binary64, 16>(
            &(boxes.clone(), events.clone(), 1, false, Some(1)),
            AT_FRAMES,
        )
        .expect("as the reference");
        let shown_32 = law::<Binary64, 32>(&(boxes, events, 1, false, Some(1)), AT_FRAMES)
            .expect("as the reference");
        assert_eq!((shown_16.3, shown_32.3), (true, true), "refused at both");
    }
}
