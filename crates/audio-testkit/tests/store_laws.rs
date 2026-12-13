//! Laws of the store of an engine's box types (`audio_core::Store`), in both precisions and at
//! every sample rate of the matrix, on the engine's plans (`audio_boxes::EnginePlan`): a box
//! type loaded at run time and unloaded while plans hold it renders on, bit for bit as a run
//! never unloaded, until the last of them is dropped; a plan built after the unload is
//! refused; and the box type's description is released exactly with the last plan holding
//! it, counted by the counting allocator. Each law comes with the cheat it refuses: instances
//! started over or silenced at the unload, and a description kept past its last user.

#![forbid(unsafe_code)]

/// Counts heap operations, so that the release of a description can be counted.
#[global_allocator]
static ALLOCATOR: audio_testkit::CountingAllocator = audio_testkit::CountingAllocator;

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::borrow::Cow;
    use alloc::sync::Arc;

    use audio_boxes::EnginePlan;
    use audio_core::host::Raw;
    use audio_core::{
        AlgorithmVersion, Binary32, Binary64, Block, Connection, Create, Driven, ExecutionMode,
        Node, NodeId, Object, ObjectSpec, ParamSpec, Patch, PortSpec, Precision, Sample,
        SampleRate, Spec, Store, Values,
    };
    use audio_testkit::matrix::{PRECISIONS, SAMPLE_RATES, sample_rates};
    use audio_testkit::{heap_operations_during, sample_of as of};

    /// A ramp from 0 up to 1, wrapping, rising by 997 Hz over the rate each frame: its output
    /// depends on its state across blocks and on the rate. 997 is a prime that divides no
    /// rate of the matrix, so that the ramp's exact period is the rate itself in frames, far
    /// longer than the blocks the laws render, and an instance started over renders other
    /// bits; at 1,000 Hz, whose period at 8 kHz is 8 frames, one started over at a block's
    /// start renders the same, which the cheat of restarted plans showed.
    #[derive(Debug)]
    struct Ramp {
        /// The next frame's value, from 0 up to 1.
        phase: f64,
        /// What it rises by each frame.
        step: f64,
    }

    impl<S: Sample, const N: usize> Object<S, N> for Ramp {
        fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
            let block: Block<S, N> = core::array::from_fn(|_| {
                let value = of::<S>(self.phase);
                let next = self.phase + self.step;
                self.phase = if next < 1.0_f64 { next } else { next - 1.0_f64 };
                value
            });
            for output in outputs {
                *output = block;
            }
        }
    }

    impl Create<0> for Ramp {
        const BOX_MODE: audio_core::BoxMode = audio_core::BoxMode::LiveCapable;
        const PARAMS: &'static [ParamSpec; 0] = &[];

        fn create<S: Sample, const N: usize>(
            rate: SampleRate,
            _: Values<0>,
        ) -> impl Driven<S, N, 0> + 'static {
            Self {
                phase: 0.0,
                step: f64::from(RISE) / f64::from(rate.hz()),
            }
        }
    }

    /// What [`Ramp`] rises by each second, in hertz: a prime.
    const RISE: u32 = 997;

    /// The name of the box type loaded.
    const RAMP: &str = "ramp~";

    /// The heap blocks of [`ramp`]'s description, each released with it: the `Arc`'s, its
    /// name's, its description's, its list of outlets', and its one outlet's name and
    /// description; its lists of inlets and capabilities, empty, hold none.
    const DESCRIPTION_BLOCKS: usize = 6;

    /// The box type [`RAMP`], its description owned, as one read at run time.
    fn ramp() -> Spec {
        Spec::new(ObjectSpec::loaded::<Ramp, 0>(
            String::from(RAMP),
            String::from("A ramp, loaded at run time."),
            vec![],
            vec![PortSpec {
                name: Cow::Owned(String::from("out")),
                description: Cow::Owned(String::from("The ramp")),
                kind: audio_core::PortKind::Signal,
            }],
            vec![],
            AlgorithmVersion::FIRST,
        ))
    }

    /// The store of an engine: the engine's registry, then [`ramp`] loaded.
    fn store() -> Result<Store, String> {
        let mut store = Store::new(audio_boxes::registry().into());
        store.load(ramp()).map_err(|refused| refused.to_string())?;
        Ok(store)
    }

    /// A ramp into both channels of the output.
    fn patch() -> Result<Patch, String> {
        let node = |id: u32, kind: &str| Node {
            id: NodeId(id),
            kind: String::from(kind),
            params: alloc::collections::BTreeMap::new(),
        };
        let cable = |inlet: usize| Connection {
            from: NodeId(1),
            outlet: 0,
            to: NodeId(2),
            inlet: audio_core::Inlet::Port(inlet),
        };
        Patch::new(
            vec![node(1, RAMP), node(2, "dac~")],
            vec![cable(0), cable(1)],
        )
        .map_err(|refused| refused.to_string())
    }

    /// The engine's plan of `patch` with the box types of `store` at `rate`.
    fn build<S: Sample>(
        patch: &Patch,
        store: &Store,
        rate: SampleRate,
    ) -> Result<EnginePlan<S>, String> {
        EnginePlan::<S>::build(patch, store.specs(), rate, ExecutionMode::Live)
            .map_err(|refused| refused.to_string())
    }

    /// The bits of `blocks` blocks of `plan`, channel by channel within each block.
    fn render<S: Raw>(plan: &mut EnginePlan<S>, blocks: usize) -> Vec<u64> {
        let mut out = [S::SILENCE; 2];
        let mut bits = Vec::new();
        for _ in 0..blocks {
            plan.process(&mut out);
            bits.extend(out.iter().flatten().map(|&sample| sample.bits()));
        }
        bits
    }

    /// What an engine does to unload [`RAMP`] while `live` plans of `patch` at a rate hold
    /// it: the store's unload ([`unloads`]), or a cheat, returning the heap operations of the
    /// store's own unload.
    type Unload<S> =
        fn(&mut Store, &mut Vec<EnginePlan<S>>, &Patch, SampleRate) -> Result<usize, String>;

    /// The store's unload of [`RAMP`], with its heap operations.
    fn unloads_from(store: &mut Store) -> Result<usize, String> {
        let (unloaded, operations) = heap_operations_during(|| store.unload(RAMP))?;
        unloaded.map_err(|refused| refused.to_string())?;
        Ok(operations)
    }

    /// The store's unload, and nothing else.
    fn unloads<S: Sample>(
        store: &mut Store,
        _live: &mut Vec<EnginePlan<S>>,
        _patch: &Patch,
        _rate: SampleRate,
    ) -> Result<usize, String> {
        unloads_from(store)
    }

    /// Blocks rendered before the unload, and between two drops.
    const BLOCKS: usize = 3;

    /// The laws of unloading [`RAMP`] by `unload` in `S`, at every rate of the matrix: two
    /// plans built before render on as a plan of a store never unloaded, from the unload until
    /// each is dropped; a plan built after it is refused, with its whole error; the unload
    /// releases nothing, nor does dropping the first plan release more than the second's own
    /// blocks, the description released with the last ([`DESCRIPTION_BLOCKS`]).
    fn unloaded_in<S: Raw>(unload: Unload<S>) -> Result<(), String> {
        let patch = patch()?;
        for rate in sample_rates() {
            let hz = rate.hz();
            let mut reference = build::<S>(&patch, &store()?, rate)?;
            let mut store = store()?;
            let mut live = vec![
                build::<S>(&patch, &store, rate)?,
                build(&patch, &store, rate)?,
            ];
            let before = render(&mut reference, BLOCKS);
            let opening = before.first().copied();
            if before.iter().all(|&bits| Some(bits) == opening) {
                return Err(format!("{hz} Hz: the reference renders one value"));
            }
            for plan in &mut live {
                if render(plan, BLOCKS) != before {
                    return Err(format!("{hz} Hz: another render before the unload"));
                }
            }
            let operations = unload(&mut store, &mut live, &patch, rate)?;
            if operations != 0 {
                return Err(format!(
                    "{hz} Hz: {operations} heap operation(s) at the unload, none expected"
                ));
            }
            match build::<S>(&patch, &store, rate).map(|_| ()) {
                Err(refused) if refused == "box 1: unknown box type \"ramp~\"" => {}
                built => return Err(format!("{hz} Hz: a plan after the unload: {built:?}")),
            }
            let mut released = Vec::new();
            while !live.is_empty() {
                let expected = render(&mut reference, BLOCKS);
                for plan in &mut live {
                    if render(plan, BLOCKS) != expected {
                        return Err(format!(
                            "{hz} Hz: another render after the unload, {} plan(s) live",
                            live.len()
                        ));
                    }
                }
                let ((), count) = heap_operations_during(|| drop(live.remove(0)))?;
                released.push(count);
            }
            let &[first, last] = released.as_slice() else {
                return Err(format!("{hz} Hz: {} plan(s) dropped", released.len()));
            };
            if first.checked_add(DESCRIPTION_BLOCKS) != Some(last) {
                return Err(format!(
                    "{hz} Hz: the last plan dropped made {} heap operation(s) more than the \
                     first, {DESCRIPTION_BLOCKS} expected",
                    last.saturating_sub(first)
                ));
            }
        }
        Ok(())
    }

    /// [`unloaded_in`] by `unload` in each precision of the matrix, each result named by it.
    fn unloaded(
        unload64: Unload<Binary64>,
        unload32: Unload<Binary32>,
    ) -> Vec<(Precision, Result<(), String>)> {
        PRECISIONS
            .into_iter()
            .map(|precision| {
                let result = match precision {
                    Precision::Binary64 => unloaded_in::<Binary64>(unload64),
                    Precision::Binary32 => unloaded_in::<Binary32>(unload32),
                };
                (precision, result)
            })
            .collect()
    }

    /// Every result `Ok`, in each precision of the matrix.
    fn passed() -> Vec<(Precision, Result<(), String>)> {
        PRECISIONS
            .into_iter()
            .map(|precision| (precision, Ok(())))
            .collect()
    }

    /// The same refusal `said` in each precision of the matrix.
    fn refused(said: &str) -> Vec<(Precision, Result<(), String>)> {
        PRECISIONS
            .into_iter()
            .map(|precision| (precision, Err(String::from(said))))
            .collect()
    }

    #[test]
    fn renders_a_box_type_unloaded_on_until_its_last_plan_is_dropped() {
        assert_eq!(
            SAMPLE_RATES.map(|hz| hz % RISE == 0),
            [false; SAMPLE_RATES.len()],
            "no rate a multiple of the ramp's rise, its period the rate in frames"
        );
        assert_eq!(unloaded(unloads, unloads), passed());
    }

    /// The cheat of an engine that starts its plans over at the unload, as if it rebuilt
    /// them: their boxes' state is lost.
    fn restarts<S: Sample>(
        store: &mut Store,
        live: &mut Vec<EnginePlan<S>>,
        patch: &Patch,
        rate: SampleRate,
    ) -> Result<usize, String> {
        for plan in live.iter_mut() {
            *plan = build(patch, store, rate)?;
        }
        unloads_from(store)
    }

    #[test]
    fn refuses_plans_started_over_at_the_unload() {
        let first = SAMPLE_RATES[0];
        assert_eq!(
            unloaded(restarts, restarts),
            refused(&format!(
                "{first} Hz: another render after the unload, 2 plan(s) live"
            ))
        );
    }

    /// The cheat of an engine that invalidates the plans of a box type it unloads: each
    /// renders silence from then on, the plan of an empty patch.
    fn silences<S: Sample>(
        store: &mut Store,
        live: &mut Vec<EnginePlan<S>>,
        _patch: &Patch,
        rate: SampleRate,
    ) -> Result<usize, String> {
        let operations = unloads_from(store)?;
        let empty = Patch::new(vec![], vec![]).map_err(|refused| refused.to_string())?;
        for plan in live.iter_mut() {
            *plan = build(&empty, store, rate)?;
        }
        Ok(operations)
    }

    #[test]
    fn refuses_plans_silenced_at_the_unload() {
        let first = SAMPLE_RATES[0];
        assert_eq!(
            unloaded(silences, silences),
            refused(&format!(
                "{first} Hz: another render after the unload, 2 plan(s) live"
            ))
        );
    }

    /// The cheat of a store that keeps what it unloads, leaking an `Arc` of it without a heap
    /// operation: the description outlives its last plan.
    fn keeps<S: Sample>(
        store: &mut Store,
        _live: &mut Vec<EnginePlan<S>>,
        _patch: &Patch,
        _rate: SampleRate,
    ) -> Result<usize, String> {
        let kept = store
            .specs()
            .iter()
            .find(|spec| spec.name() == RAMP)
            .map(Arc::clone);
        let _leaked: Option<*const ObjectSpec> = kept.map(Arc::into_raw);
        unloads_from(store)
    }

    #[test]
    fn refuses_a_description_kept_past_its_last_plan() {
        let first = SAMPLE_RATES[0];
        assert_eq!(
            unloaded(keeps, keeps),
            refused(&format!(
                "{first} Hz: the last plan dropped made 0 heap operation(s) more than the \
                 first, 6 expected"
            ))
        );
    }
}
