//! The law of a plan's delivery of events: over random graphs of relaying boxes, random host
//! events, capacities and overflows, at two engine blocks, a plan renders the samples and
//! delivers the events, in order, that the testkit's reference delivers
//! ([`audio_testkit::cascade::limited`], decisions 4 and 19 of `spec/engine-design.md`), and
//! counts the same deferrals and drops, from the first block of a fresh plan without the heap.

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
        AlgorithmVersion, Arrival, Binary64, Block, BoxInstance, Capability, Cause, Connection,
        Create, Delivery, Driven, Driving, EventCapacity, EventOverflow, HostEvent, Inlet, Node,
        NodeId, Object, ObjectSpec, Outbox, ParamSpec, Patch, Plan, PortKind, PortSpec, Sample,
        SampleRate, Spec, Values,
    };
    use audio_testkit::cascade::{Cable, Event, Limit, Overflow, TestBox, limited, relayed};
    use audio_testkit::runner::runner;
    use audio_testkit::{heap_operations_during, sample_of as of};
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

    /// The most boxes of a graph, each read through two inlets of the output box.
    const MOST_BOXES: usize = 4;

    /// The factor of a box's fold of the events it received, which tells their order.
    const FOLD: f64 = 1.5;

    /// The rate the law renders at: its maximum deferral is then frames enough for every
    /// event to be delivered within the render, as the reference does.
    const HZ: u32 = 8_000;

    /// A reference [`TestBox`] as a box type: two event inlets; outlets of its running sum of
    /// the events it received (the reference's sample), of a fold of them in order, and of its
    /// events, `sends` relayed for each event received ([`relayed`]) and its sum every `every`
    /// frames, if not 0.
    #[derive(Debug)]
    struct Relay {
        /// The events it relays for each it receives.
        sends: u8,
        /// Every how many frames it emits its sum, 0 for never.
        every: u64,
        /// The sum of the values it received.
        sum: f64,
        /// The fold of the events it received, in order.
        fold: f64,
        /// The first frame of its next block.
        frame: u64,
    }

    /// The whole number `value` holds, among those a parameter of [`Relay`] takes.
    fn whole(value: Binary64) -> u8 {
        (0..=8_u8)
            .find(|&count| f64::from(count).to_bits() == value.raw().to_bits())
            .unwrap_or(0)
    }

    impl Relay {
        /// Runs a block, receiving `received` and sending through `outbox`, if any.
        fn step<S: Sample, const N: usize>(
            &mut self,
            outputs: &mut [Block<S, N>],
            received: &[Arrival],
            mut outbox: Option<&mut Outbox<'_, N>>,
        ) {
            let mut arrivals = received.iter().enumerate().peekable();
            for offset in 0..N {
                while let Some((index, arrival)) =
                    arrivals.next_if(|(_, arrival)| arrival.offset() == offset)
                {
                    let value = arrival.value().raw();
                    let inlet = u8::try_from(arrival.inlet()).unwrap_or(u8::MAX);
                    self.sum += value;
                    self.fold = self.fold * FOLD + value + 0.5_f64 * f64::from(inlet);
                    for send in 0..self.sends {
                        if let Some(outbox) = outbox.as_deref_mut() {
                            let relay = Binary64::from_raw(relayed(value, send));
                            let _sent = outbox.send(offset, 2, relay, Cause::Received(index));
                        }
                    }
                }
                let (sum, fold) = (self.sum, self.fold);
                for (outlet, value) in outputs.iter_mut().zip([sum, fold]) {
                    if let Some(sample) = outlet.get_mut(offset) {
                        *sample = of::<S>(value);
                    }
                }
                let frame = self
                    .frame
                    .saturating_add(u64::try_from(offset).unwrap_or(u64::MAX));
                let emits = frame.checked_rem(self.every).is_some_and(|rest| rest == 0);
                if let (true, Some(outbox)) = (emits, outbox.as_deref_mut()) {
                    let _sent = outbox.send(offset, 2, Binary64::from_raw(sum), Cause::Own);
                }
            }
            self.frame = self
                .frame
                .saturating_add(u64::try_from(N).unwrap_or(u64::MAX));
        }
    }

    impl<S: Sample, const N: usize> Object<S, N> for Relay {
        fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
            self.step(outputs, &[], None);
        }

        fn process_events(
            &mut self,
            _inputs: &[Block<S, N>],
            outputs: &mut [Block<S, N>],
            received: &[Arrival],
            outbox: &mut Outbox<'_, N>,
        ) {
            self.step(outputs, received, Some(outbox));
        }
    }

    impl<S: Sample, const N: usize> Driven<S, N, 2> for Relay {
        fn set(&mut self, _: Values<2>) {}

        fn process_driven(
            &mut self,
            inputs: &[Block<S, N>],
            outputs: &mut [Block<S, N>],
            _: Driving<'_, N, 2>,
        ) {
            Object::<S, N>::process(self, inputs, outputs);
        }
    }

    impl Create<2> for Relay {
        const BOX_MODE: audio_core::BoxMode = audio_core::BoxMode::LiveCapable;
        const EVENTS_PER_EVENT: u16 = 2;
        const EVENTS_PER_FRAME: u16 = 1;
        const PARAMS: &'static [ParamSpec; 2] = &[
            audio_core::param!("sends", "events relayed per event", 0.0, 0.0, 2.0),
            audio_core::param!(
                "every",
                "frames between emissions, 0 for none",
                0.0,
                0.0,
                8.0
            ),
        ];

        fn create<S: Sample, const N: usize>(
            _rate: SampleRate,
            values: Values<2>,
        ) -> impl Driven<S, N, 2> + 'static {
            let [sends, every] = values.get();
            Self {
                sends: whole(sends),
                every: u64::from(whole(every)),
                sum: 0.0,
                fold: 0.0,
                frame: 0,
            }
        }
    }

    /// [`Relay`]'s box type.
    static RELAY: LazyLock<Spec> = LazyLock::new(|| {
        Spec::new(ObjectSpec::new::<Relay, 2>(
            "relay~",
            "relays events",
            &[EVENTS, EVENTS],
            &[SIGNAL, SIGNAL, EVENTS],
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

    /// [`Taps`]'s box type: two inlets per box of a graph.
    static TAPS: LazyLock<Spec> = LazyLock::new(|| {
        Spec::new(ObjectSpec::new::<Taps, 0>(
            "taps~",
            "output",
            &[SIGNAL; 2 * MOST_BOXES],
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
            let every = test_box.emits_every.map_or(0, NonZeroU32::get);
            nodes.push(Node {
                id: id(place),
                kind: String::from("relay~"),
                params: BTreeMap::from([
                    (String::from("sends"), f64::from(test_box.sends)),
                    (String::from("every"), f64::from(every)),
                ]),
            });
            for outlet in 0..2 {
                connections.push(Connection {
                    from: id(place),
                    outlet,
                    to: TAPS_ID,
                    inlet: Inlet::Port(place.saturating_mul(2).saturating_add(outlet)),
                });
            }
            for cable in &test_box.cables {
                connections.push(Connection {
                    from: id(place),
                    outlet: 2,
                    to: id(cable.to),
                    inlet: Inlet::Port(usize::from(cable.inlet)),
                });
            }
        }
        Patch::new(nodes, connections).expect("a valid patch")
    }

    /// The fold [`Relay`] writes at each frame of `frames`, from the events it received.
    fn folds(received: &[audio_testkit::cascade::Received], frames: u64) -> Vec<f64> {
        let mut fold = 0.0_f64;
        let mut events = received.iter().peekable();
        (0..frames)
            .map(|frame| {
                while let Some(event) = events.next_if(|event| event.frame == frame) {
                    fold = fold * FOLD + event.value + 0.5_f64 * f64::from(event.inlet);
                }
                fold
            })
            .collect()
    }

    /// A case of the law: a graph, its host events, a capacity and an overflow.
    type Case = (Vec<TestBox>, Vec<Event>, u32, bool);

    /// Random cases over `frames` frames.
    fn cases(frames: u64) -> impl Strategy<Value = Case> {
        (1..=MOST_BOXES).prop_flat_map(move |count| {
            let boxes = vec(
                (0..=2_u8, 0..=3_u32, vec((1..=3_usize, 0..2_u8), 0..=2)),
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
                            emits_every: NonZeroU32::new(every),
                            cables: cables
                                .into_iter()
                                .map(|(to, inlet)| Cable { to, inlet })
                                .collect(),
                        }
                    })
                    .collect::<Vec<_>>()
            });
            let events = vec((0..frames, 0..count, 0..2_u8, 1..=4_u8), 0..=6).prop_map(|drawn| {
                let mut events: Vec<Event> = drawn
                    .into_iter()
                    .map(|(frame, to, inlet, value)| Event {
                        frame,
                        to,
                        inlet,
                        value: f64::from(value),
                    })
                    .collect();
                // In frame order, the host's order kept within a frame.
                events.sort_by_key(|event| event.frame);
                events
            });
            (boxes, events, 1..=4_u32, proptest::bool::ANY)
        })
    }

    /// What a case of the law showed: whether it deferred, whether it dropped.
    type Shown = (bool, bool);

    /// The law on one case at the engine block `N`, over three blocks.
    fn law<const N: usize>(
        (boxes, events, capacity, drops): &Case,
    ) -> Result<Shown, TestCaseError> {
        let frames = u64::try_from(N.saturating_mul(3)).unwrap_or(u64::MAX);
        let limit = Limit {
            capacity: u64::from(*capacity),
            overflow: if *drops {
                Overflow::Drop
            } else {
                Overflow::Defer
            },
        };
        let block = NonZeroU64::new(u64::try_from(N).unwrap_or(1)).unwrap_or(NonZeroU64::MIN);
        let expected = limited(boxes, events, frames, block, Some(limit))
            .map_err(|error| TestCaseError::fail(format!("{error:?}")))?;
        let overflow = if *drops {
            EventOverflow::Drop
        } else {
            EventOverflow::Defer
        };
        // Ten times the render: no event is overloaded for its age.
        let longest = frames
            .saturating_mul(10_000_000)
            .checked_div(u64::from(HZ))
            .and_then(|micros| u32::try_from(micros).ok())
            .unwrap_or(u32::MAX);
        let delivery = Delivery::of(EventCapacity::Fixed(*capacity), overflow, longest);
        let rate = SampleRate::new(HZ).map_err(|error| TestCaseError::fail(error.to_string()))?;
        let mut plan = Plan::<Binary64, Box<dyn BoxInstance<Binary64, N>>, N>::build_with(
            &patch(boxes),
            &[Spec::clone(&RELAY), Spec::clone(&TAPS)],
            rate,
            audio_core::ExecutionMode::Offline,
            delivery,
        )
        .map_err(|error| TestCaseError::fail(error.to_string()))?;
        let host: Vec<HostEvent> = events
            .iter()
            .map(|event| {
                HostEvent::at(
                    event.frame,
                    id(event.to),
                    usize::from(event.inlet),
                    Binary64::from_raw(event.value),
                )
            })
            .collect();
        let mut out = vec![[Binary64::ZERO; N]; 2 * MOST_BOXES];
        // Room for the whole render, so that only the plan could use the heap.
        let mut rendered: Vec<Vec<f64>> = (0..2 * MOST_BOXES)
            .map(|_| Vec::with_capacity(N.saturating_mul(3)))
            .collect();
        let ((), operations) = heap_operations_during(|| {
            let mut rest: &[HostEvent] = &host;
            for _ in 0..3_u8 {
                let (_, given) = plan.process_with(&mut out, &[], rest);
                rest = rest.get(given..).unwrap_or_default();
                for (channel, samples) in rendered.iter_mut().zip(&out) {
                    channel.extend(samples.iter().map(|sample| sample.raw()));
                }
            }
        })
        .map_err(|error| TestCaseError::fail(format!("{error:?}")))?;
        let report = plan.event_report();
        proptest::prop_assert_eq!(
            (report.overloaded, report.refused, report.stopped),
            (0, 0, 0),
            "nothing overloaded, refused or stopped"
        );
        proptest::prop_assert_eq!(
            (report.deferred, report.dropped),
            (expected.deferred, expected.dropped),
            "the same deferrals and drops"
        );
        for (place, (samples, received)) in
            expected.samples.iter().zip(&expected.received).enumerate()
        {
            let bits = |values: &[f64]| {
                values
                    .iter()
                    .map(|value| value.to_bits())
                    .collect::<Vec<_>>()
            };
            let sum = rendered
                .get(place.saturating_mul(2))
                .map(Vec::as_slice)
                .unwrap_or_default();
            let fold = rendered
                .get(place.saturating_mul(2).saturating_add(1))
                .map(Vec::as_slice)
                .unwrap_or_default();
            proptest::prop_assert_eq!(bits(sum), bits(samples), "box {}'s sums", place);
            proptest::prop_assert_eq!(
                bits(fold),
                bits(&folds(received, frames)),
                "box {}'s events, in order",
                place
            );
        }
        proptest::prop_assert_eq!(operations, 0, "no heap operation");
        Ok((report.deferred > 0, report.dropped > 0))
    }

    #[test]
    fn delivers_the_events_the_reference_delivers_at_each_engine_block() {
        let shown = [core::cell::Cell::new(0_u32), core::cell::Cell::new(0_u32)];
        let mut runner = runner(256);
        let result = runner.run(&cases(48), |case| {
            let (deferred_16, dropped_16) = law::<16>(&case)?;
            let (deferred_32, dropped_32) = law::<32>(&(
                case.0.clone(),
                case.1
                    .iter()
                    .map(|event| Event {
                        frame: event.frame.saturating_mul(2),
                        ..*event
                    })
                    .collect(),
                case.2,
                case.3,
            ))?;
            for (count, seen) in shown
                .iter()
                .zip([deferred_16 || deferred_32, dropped_16 || dropped_32])
            {
                count.set(count.get().saturating_add(u32::from(seen)));
            }
            Ok(())
        });
        assert_eq!(result.map_err(|error| error.to_string()), Ok(()));
        // The regimes the law was written for, each reached by a share of the cases.
        let shown = shown.map(core::cell::Cell::into_inner);
        assert!(shown.iter().all(|&count| count >= 16), "{shown:?}");
    }
}
