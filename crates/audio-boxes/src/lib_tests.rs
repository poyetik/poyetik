//! Tests of the registry.

/// The test binary counts heap operations, so that the no-heap law can be checked.
#[global_allocator]
static ALLOCATOR: audio_testkit::CountingAllocator = audio_testkit::CountingAllocator;

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use audio_core::host::{ParamBounds as _, Raw};
use audio_core::{
    AlgorithmVersion, Binary32, Binary64, Block, BoxInstance, Dispatch, DrivenValues, Object,
    ObjectSpec, ParamValues, PortSpec, Sample, Spec,
};
use audio_testkit::DrivenCases;
use audio_testkit::matrix::{ENGINE_BLOCK_SIZES, SPECIAL_INPUTS_BINARY64, sample_rates};

use super::{BuiltIn, Kind, registry, signal_only};

#[test]
fn every_box_passes_the_generic_laws() {
    for spec in registry() {
        assert_eq!(
            audio_testkit::check_laws(&spec),
            Ok(()),
            "{} breaks a law",
            spec.name()
        );
    }
}

#[test]
fn every_box_gives_the_same_bits_by_either_body() {
    for spec in registry() {
        assert_eq!(
            audio_testkit::check_driven_laws::<
                BuiltIn<Binary64>,
                BuiltIn<Binary64, 1>,
                BuiltIn<Binary32>,
                BuiltIn<Binary32, 1>,
                1,
            >(&spec),
            Ok(()),
            "{}: a parameter changing at any frame",
            spec.name()
        );
        // Through its factory too: its smallest engine block is 16 frames.
        assert_eq!(
            audio_testkit::check_driven_laws::<
                Box<dyn BoxInstance<Binary64>>,
                Box<dyn BoxInstance<Binary64, 16>>,
                Box<dyn BoxInstance<Binary32>>,
                Box<dyn BoxInstance<Binary32, 16>>,
                16,
            >(&spec),
            Ok(()),
            "{}: through its factory",
            spec.name()
        );
    }
}

/// The driven laws of every box of the registry for `cases`, in engine blocks of `N` frames,
/// every frame checked, each box created by [`BuiltIn`]. Returns `N`.
fn driven_at<const N: usize>(cases: DrivenCases) -> usize {
    for spec in registry() {
        assert_eq!(
            audio_testkit::check_driven_laws_at::<
                BuiltIn<Binary64, N>,
                BuiltIn<Binary64, 1>,
                BuiltIn<Binary32, N>,
                BuiltIn<Binary32, 1>,
                N,
                1,
            >(&spec, cases),
            Ok(()),
            "{}: blocks of {N}, {cases:?}",
            spec.name()
        );
    }
    N
}

/// The driven laws of every box of the registry for `cases`, in engine blocks of `N` frames,
/// each box created through its factory, checked every 16 frames, its smallest engine block.
/// Returns `N`.
fn factory_at<const N: usize>(cases: DrivenCases) -> usize {
    for spec in registry() {
        assert_eq!(
            audio_testkit::check_driven_laws_at::<
                Box<dyn BoxInstance<Binary64, N>>,
                Box<dyn BoxInstance<Binary64, 16>>,
                Box<dyn BoxInstance<Binary32, N>>,
                Box<dyn BoxInstance<Binary32, 16>>,
                N,
                16,
            >(&spec, cases),
            Ok(()),
            "{}: blocks of {N} through its factory, {cases:?}",
            spec.name()
        );
    }
    N
}

/// The driven laws for `cases` at every engine block of the matrix but the largest, whose
/// runs are too long to render (as the plan's engine-block law leaves it out).
fn driven_at_every_engine_block(cases: DrivenCases) {
    let checked = [
        driven_at::<1>(cases),
        driven_at::<16>(cases),
        driven_at::<32>(cases),
        driven_at::<64>(cases),
        driven_at::<128>(cases),
        driven_at::<256>(cases),
        driven_at::<441>(cases),
        driven_at::<512>(cases),
        driven_at::<1024>(cases),
    ];
    let (largest, below) = ENGINE_BLOCK_SIZES.split_last().expect("a matrix of sizes");
    assert_eq!(
        checked, below,
        "every engine block of the matrix but the largest"
    );
    assert_eq!(
        *largest,
        audio_core::MAX_ENGINE_BLOCK,
        "the largest left out"
    );
}

/// The values that move, at every engine block: in the slow group of `.config/nextest.toml`,
/// like the two below, so that a mutant a faster test catches stops before them; a mutant
/// none of those catches runs them all.
#[test]
fn every_box_gives_the_same_bits_by_either_body_at_every_engine_block() {
    driven_at_every_engine_block(DrivenCases::Moving);
}

/// The values held, at every engine block: in the slow group of `.config/nextest.toml`.
#[test]
fn every_box_holds_its_values_by_either_body_at_every_engine_block() {
    driven_at_every_engine_block(DrivenCases::Held);
}

/// Every case through the factory, at every size a build offers: in the slow group of
/// `.config/nextest.toml`.
#[test]
fn every_box_gives_the_same_bits_through_its_factory_at_every_engine_block() {
    let cases = DrivenCases::Every;
    let through = [
        factory_at::<16>(cases),
        factory_at::<32>(cases),
        factory_at::<64>(cases),
        factory_at::<128>(cases),
        factory_at::<256>(cases),
        factory_at::<512>(cases),
        factory_at::<1024>(cases),
    ];
    assert_eq!(
        through,
        audio_core::ENGINE_BLOCKS,
        "through the factory at every size a build offers"
    );
}

#[test]
fn the_registry_is_consistent() {
    let registry = registry();
    assert_eq!(
        audio_testkit::check_registry(&registry),
        Ok(()),
        "unique, valid names"
    );
    let names: Vec<&str> = registry.iter().map(|spec| spec.name()).collect();
    assert_eq!(names, ["osc~", "dac~"], "registered boxes");
}

#[test]
fn every_box_type_declares_its_algorithm_version() {
    // Each box type's version, as its algorithm stands (decision 29): a change of bits
    // takes a new one, and the conformance check refuses references blessed with another.
    let registry = registry();
    let versions: Vec<(&str, u32)> = registry
        .iter()
        .map(|spec| (spec.name(), spec.algorithm_version().get()))
        .collect();
    assert_eq!(versions, [("osc~", 1), ("dac~", 1)], "registered versions");
}

/// The benchmark baseline, written by `cargo xtask bless-benchmarks` (spec/benchmarks.md).
const BASELINE: &str = include_str!("../../../spec/benchmark-baseline.json");

#[test]
fn every_box_type_has_a_benchmark_and_every_benchmark_a_box_type() {
    let baseline: serde_json::Value = serde_json::from_str(BASELINE).expect("valid JSON");
    let measured: alloc::collections::BTreeSet<&str> = baseline["boxes"]
        .as_array()
        .expect("a list of box benchmarks")
        .iter()
        .map(|entry| entry["box"].as_str().expect("a box type"))
        .collect();
    let registry = registry();
    let registered: alloc::collections::BTreeSet<&str> =
        registry.iter().map(|spec| spec.name()).collect();
    assert_eq!(
        measured, registered,
        "the box types of spec/benchmark-baseline.json are those of the registry"
    );
}

/// The box types of `registry` with parameters that `baseline` (the benchmark baseline's
/// JSON) does not measure by their driven body in a precision, each as "`<box>` in
/// `<precision>`": a box type with parameters has a driven setting in each precision
/// (spec/benchmarks.md, "Adding a benchmark").
fn undriven_box_types(baseline: &serde_json::Value, registry: &[Spec]) -> Vec<String> {
    let entries = baseline["boxes"]
        .as_array()
        .expect("a list of box benchmarks");
    registry
        .iter()
        .filter(|spec| !spec.params().is_empty())
        .flat_map(|spec| {
            ["binary64", "binary32"]
                .into_iter()
                .filter_map(move |precision| {
                    let driven = entries.iter().any(|entry| {
                        entry["box"].as_str() == Some(spec.name())
                            && entry["precision"].as_str() == Some(precision)
                            && entry["driven"].as_bool() == Some(true)
                    });
                    (!driven).then(|| format!("{} in {precision}", spec.name()))
                })
        })
        .collect()
}

#[test]
fn every_box_type_with_parameters_is_measured_by_its_driven_body_in_each_precision() {
    let baseline: serde_json::Value = serde_json::from_str(BASELINE).expect("valid JSON");
    assert_eq!(
        undriven_box_types(&baseline, &registry()),
        Vec::<String>::new(),
        "every box type with parameters has a driven entry in spec/benchmark-baseline.json"
    );
    // The cheat it refuses: a baseline measuring `osc~` by its steady body only, or driven
    // in one precision, or with `driven` written as anything but true.
    let steady = serde_json::json!({"boxes": [
        {"box": "osc~", "precision": "binary64", "setting": "s", "driven": false, "instructions": 1_u32},
        {"box": "osc~", "precision": "binary32", "setting": "s", "driven": "true", "instructions": 1_u32},
        {"box": "dac~", "precision": "binary64", "setting": "d", "driven": true, "instructions": 1_u32},
    ]});
    assert_eq!(
        undriven_box_types(&steady, &registry()),
        ["osc~ in binary64", "osc~ in binary32"]
    );
    let one = serde_json::json!({"boxes": [
        {"box": "osc~", "precision": "binary64", "setting": "s", "driven": true, "instructions": 1_u32},
    ]});
    assert_eq!(undriven_box_types(&one, &registry()), ["osc~ in binary32"]);
}

/// A box type outside the registry: a second spec of `osc~`'s type, the one copy its own
/// crate can write (its type, private, is named nowhere else), under another name: its
/// parameters and instances are still `osc~`'s.
const COPY: ObjectSpec = ObjectSpec::new::<crate::osc::Osc, 1>(
    "copy~",
    "a second spec of the sine oscillator",
    &[],
    &[PortSpec {
        name: Cow::Borrowed("out"),
        description: Cow::Borrowed("The sine wave"),
        kind: audio_core::PortKind::Signal,
    }],
    &[],
    AlgorithmVersion::FIRST,
);

/// A second spec of `dac~`'s type, as [`COPY`] is of `osc~`'s: the box type of no
/// parameter whose values an instance of `dac~` refuses as another box type's.
const DAC_COPY: ObjectSpec = ObjectSpec::new::<crate::dac::Dac, 0>(
    "dac-copy~",
    "a second spec of the output",
    &[],
    &[],
    &[],
    AlgorithmVersion::FIRST,
);

/// A box type of as many parameters as `spec`, of another `Arc`: `osc~` and [`COPY`] each
/// the other's, [`DAC_COPY`] `dac~`'s, so that an instance of `spec` refusing its values
/// refuses them by their box type, their number the same (the cheat of finding D14-1 of the
/// second deep review of #12 block 3 ("3a")).
fn twin_of(spec: &Spec) -> Spec {
    if spec.name() == COPY.name() {
        Spec::new(crate::osc::OSC)
    } else if spec.params().is_empty() {
        Spec::new(DAC_COPY)
    } else {
        Spec::new(COPY)
    }
}

/// A second `Arc` of the spec `spec` was made from, [`COPY`]'s, [`crate::OSC`]'s or
/// [`crate::DAC`]'s: a box type of equal content, which is another box type all the same.
fn equal_to(spec: &Spec) -> Spec {
    if spec.name() == COPY.name() {
        Spec::new(COPY)
    } else if spec.params().is_empty() {
        Spec::new(crate::DAC)
    } else {
        Spec::new(crate::OSC)
    }
}

/// How [`BuiltIn`] holds an instance of `spec`: `"osc~"`, `"dac~"`, or `"other"` for the
/// virtual table.
fn held_as(spec: &Spec) -> &'static str {
    let rate = sample_rates()[0];
    match BuiltIn::<Binary64>::create(rate, &ParamValues::defaults(spec))
        .expect("a test build creates every box type")
        .0
    {
        Kind::Osc(_) => "osc~",
        Kind::Dac(_) => "dac~",
        Kind::Other(_) => "other",
    }
}

#[test]
fn calls_every_box_type_of_the_registry_directly() {
    let registry = registry();
    let held: Vec<(&str, &str)> = registry
        .iter()
        .map(|spec| (spec.name(), held_as(spec)))
        .collect();
    assert_eq!(
        held,
        [("osc~", "osc~"), ("dac~", "dac~")],
        "every registered box type has its own arm, none the virtual table"
    );
    assert_eq!(
        held_as(&Spec::new(COPY)),
        "other",
        "a box type outside the registry, even a copy of one, goes through its factory"
    );
}

/// One block per inlet of the special values of the test matrix, each inlet and each
/// block starting at a different one.
fn inputs<S: Sample>(inlets: usize, block: usize) -> Vec<Block<S>> {
    (0..inlets)
        .map(|inlet| {
            let mut input = S::SILENCE;
            let values = SPECIAL_INPUTS_BINARY64
                .iter()
                .cycle()
                .skip(inlet)
                .skip(block);
            for (sample, &value) in input.iter_mut().zip(values) {
                *sample = audio_testkit::sample_of(value);
            }
            input
        })
        .collect()
}

/// The bit pattern of every sample of `blocks`, block by block.
fn bits<S: Raw>(blocks: &[Block<S>]) -> Vec<u64> {
    blocks
        .iter()
        .flatten()
        .map(|sample| sample.bits())
        .collect()
}

/// The parameter lists `spec` is tried with: its defaults, then each parameter at its
/// minimum, at its maximum and at three eighths of its range, the others at their default.
fn param_lists(spec: &Spec) -> Vec<ParamValues> {
    let defaults: Vec<Binary64> = spec
        .params()
        .iter()
        .map(|param| Binary64::from_raw(param.default_value()))
        .collect();
    let mut lists = vec![ParamValues::defaults(spec)];
    for (index, param) in spec.params().iter().enumerate() {
        let (low, high) = (param.minimum(), param.maximum());
        for value in [low, high, low + (high - low) * 0.375_f64] {
            let values: Vec<Binary64> = defaults
                .iter()
                .enumerate()
                .map(|(at, default)| {
                    if at == index {
                        Binary64::from_raw(value)
                    } else {
                        *default
                    }
                })
                .collect();
            lists.push(ParamValues::of(spec, &values).expect("within range"));
        }
    }
    lists
}

/// A box type of another number of parameters than `spec`'s: whose values and blocks of
/// values an instance of `spec` refuses.
fn other_than(spec: &Spec) -> Spec {
    registry()
        .into_iter()
        .find(|other| other.params().len() != spec.params().len())
        .expect("the registry holds box types of 0 and 1 parameters")
}

/// The blocks of values driving `list`'s box type over a block: each parameter at its value
/// of `list` on even frames, at its default on odd ones, so that a body reading one frame
/// for all of them, or none, differs.
fn driving(list: &ParamValues) -> DrivenValues {
    let spec = list.spec();
    let blocks = spec
        .params()
        .iter()
        .zip(list.params().iter())
        .map(|(param, &value)| {
            core::array::from_fn(|frame| {
                if frame % 2 == 0 {
                    value
                } else {
                    Binary64::from_raw(param.default_value())
                }
            })
        })
        .collect();
    DrivenValues::of(spec, blocks).expect("values of the box type")
}

/// Gives `direct` and `reference` the values of `list`, then drives a block of `given`
/// through both by [`driving`]; then the values and the blocks of another number of
/// parameters, those of a box type of as many ([`twin_of`]) and those of a box type of
/// equal content ([`equal_to`]), which both refuse, leaving
/// their outputs as they were. The same answers, and
/// the same bits, from NaN outputs on entry.
fn driven_as_the_factory<S: Raw>(
    direct: &mut BuiltIn<S>,
    reference: &mut Box<dyn BoxInstance<S>>,
    list: &ParamValues,
    given: &[Block<S>],
) {
    let spec = list.spec();
    let name = spec.name();
    assert!(direct.receive(list), "{name}: its values");
    assert!(
        reference.receive(list),
        "{name}: its values, by its factory"
    );
    let nan = S::from_binary64(Binary64::from_raw(f64::NAN));
    let mut out = vec![[nan; audio_core::BLOCK_SIZE]; spec.outlets().len()];
    let mut expected = out.clone();
    let values = driving(list);
    assert!(
        direct.run_driven(given, &mut out, &values),
        "{name}: driven"
    );
    assert!(
        reference.run_driven(given, &mut expected, &values),
        "{name}: driven by its factory"
    );
    assert_eq!(bits(&out), bits(&expected), "{name} driven, with {list:?}");
    let before = bits(&out);
    for other in [other_than(spec), twin_of(spec), equal_to(spec)] {
        let wrong = ParamValues::defaults(&other);
        let of = other.name();
        assert!(!direct.receive(&wrong), "{name}: {of}'s values");
        assert!(
            !reference.receive(&wrong),
            "{name}: {of}'s values, by its factory"
        );
        let refused = driving(&wrong);
        assert!(
            !direct.run_driven(given, &mut out, &refused),
            "{name}: {of}'s blocks"
        );
        assert!(
            !reference.run_driven(given, &mut expected, &refused),
            "{name}: {of}'s blocks, by its factory"
        );
        assert_eq!(bits(&out), before, "{name}: nothing written");
        assert_eq!(
            bits(&expected),
            before,
            "{name}: nothing written by its factory"
        );
    }
    // The event bodies, given no event, through both: the factory's bits, driven and steady.
    assert!(
        with_outbox(spec, |outbox| direct.run_driven_events(
            given,
            &mut out,
            &values,
            &[],
            outbox
        )),
        "{name}: driven, with its events"
    );
    assert!(
        with_outbox(spec, |outbox| {
            reference.run_driven_events(given, &mut expected, &values, &[], outbox)
        }),
        "{name}: driven, with its events, by its factory"
    );
    assert_eq!(
        bits(&out),
        bits(&expected),
        "{name} driven, with its events"
    );
    with_outbox(spec, |outbox| {
        direct.process_events(given, &mut out, &[], outbox);
    });
    with_outbox(spec, |outbox| {
        reference.process_events(given, &mut expected, &[], outbox);
    });
    assert_eq!(
        bits(&out),
        bits(&expected),
        "{name} steady, with its events"
    );
}

/// What `body` returns, given an outbox for a block of `spec`'s box type with no room.
fn with_outbox<R>(
    spec: &Spec,
    body: impl FnOnce(&mut audio_core::Outbox<'_, { audio_core::BLOCK_SIZE }>) -> R,
) -> R {
    let mut room = [audio_core::Sent::UNWRITTEN; 0];
    let mut counts = [0_u16; 0];
    let declared = audio_core::Declared::of(spec);
    let mut ledger = audio_core::Ledger::default();
    let mut outbox = audio_core::Outbox::given(
        spec.outlets(),
        declared,
        &[],
        &mut room,
        &mut counts,
        &mut ledger,
    )
    .expect("one count per arrival");
    body(&mut outbox)
}

/// Checks, at every sample rate and for several parameter lists ([`param_lists`]), that
/// `spec` held by [`BuiltIn`] gives the same blocks, bit for bit, as its factory's instance,
/// by either body ([`driven_as_the_factory`]), and that processing performs no heap
/// operation.
fn same_as_the_factory<S: Raw>(spec: &Spec) {
    let params = param_lists(spec);
    for rate in sample_rates() {
        for list in &params {
            let mut direct =
                BuiltIn::<S>::create(rate, list).expect("a test build creates every box type");
            let mut reference = <Box<dyn BoxInstance<S>> as Dispatch<S>>::create(rate, list)
                .expect("a test build creates every box type");
            for block in 0..3 {
                let given = inputs::<S>(spec.inlets().len(), block);
                let mut out = vec![S::SILENCE; spec.outlets().len()];
                let mut expected = out.clone();
                let ((), operations) = audio_testkit::heap_operations_during(|| {
                    direct.process(&given, &mut out);
                })
                .expect("the counting allocator is installed");
                assert_eq!(operations, 0, "{} allocates while processing", spec.name());
                reference.process(&given, &mut expected);
                // Bit for bit: equality of the samples would take -0 for +0.
                assert_eq!(
                    bits(&out),
                    bits(&expected),
                    "{} at {rate:?} with {list:?}, block {block}",
                    spec.name()
                );
            }
            let given = inputs::<S>(spec.inlets().len(), 3);
            driven_as_the_factory(&mut direct, &mut reference, list, &given);
        }
    }
}

#[test]
fn processes_every_box_type_as_its_factory_does() {
    for spec in registry().into_iter().chain([Spec::new(COPY)]) {
        same_as_the_factory::<Binary64>(&spec);
        same_as_the_factory::<Binary32>(&spec);
    }
}

/// `osc~` into both channels of `dac~`, and `copy~` (a box type outside the registry) when
/// `with_copy`, into the left channel too.
fn sine_patch(with_copy: bool) -> audio_core::Patch {
    let node = |id: u32, kind: &str| audio_core::Node {
        id: audio_core::NodeId(id),
        kind: kind.into(),
        params: alloc::collections::BTreeMap::new(),
    };
    let wire = |from: u32, to: u32, inlet: u16| audio_core::Connection {
        from: audio_core::NodeId(from),
        outlet: 0,
        to: audio_core::NodeId(to),
        inlet: audio_core::Inlet::Port(inlet),
    };
    let mut nodes = vec![node(1, "osc~"), node(2, "dac~")];
    let mut cables = vec![wire(1, 2, 0), wire(1, 2, 1)];
    if with_copy {
        nodes.push(node(3, "copy~"));
        cables.push(wire(3, 2, 0));
    }
    audio_core::Patch::new(nodes, cables).expect("a valid patch")
}

/// The sample types, rendered as their own floats.
trait Rendered: Raw<Float: audio_core::host::Delivered<Self>> {}
impl Rendered for Binary64 {}
impl Rendered for Binary32 {}

/// The bits of `frames` frames of [`sine_patch`] (without `copy~`) at 44.1 kHz, on the
/// engine's plan in blocks of `N` frames.
fn engine_render<S: Rendered, const N: usize>(frames: usize) -> Vec<u64> {
    let rate = audio_core::SampleRate::new(44_100).expect("a valid rate");
    crate::EngineRenderer::<S, S::Float, N>::new(
        crate::EnginePlan::<S, N>::build(
            &sine_patch(false),
            &registry(),
            rate,
            audio_core::ExecutionMode::Offline,
        )
        .expect("a plan of built-in box types, at any engine block"),
    )
    .render(frames)
    .expect("a small render")
    .into_iter()
    .map(|sample| S::from_raw(sample).bits())
    .collect()
}

/// [`engine_render`] at 1 frame and at 441 (an export size outside `ENGINE_BLOCKS`, 10 ms
/// at 44.1 kHz) against 64, the default: the same bits (decision 2).
fn runs_the_built_in_box_types_at_any_engine_block<S: Rendered>() {
    // Three blocks of 441 frames and a part: every size crosses block boundaries.
    let frames = 1_400;
    let default = engine_render::<S, 64>(frames);
    assert_eq!(default.len(), frames * 2, "stereo");
    assert_eq!(engine_render::<S, 1>(frames), default, "blocks of 1 frame");
    assert_eq!(
        engine_render::<S, 441>(frames),
        default,
        "blocks of 441 frames"
    );
}

#[test]
fn runs_the_built_in_box_types_at_any_engine_block_in_either_precision() {
    runs_the_built_in_box_types_at_any_engine_block::<Binary64>();
    runs_the_built_in_box_types_at_any_engine_block::<Binary32>();
}

/// A box type outside the registry, held at 441 frames, which no build holds through its
/// virtual table: refused by the plan, naming it (`CoreError::Unbuilt`).
fn refuses_a_box_type_of_its_virtual_table_outside_the_engine_blocks<S: Raw>() {
    let rate = audio_core::SampleRate::new(44_100).expect("a valid rate");
    assert!(
        BuiltIn::<S, 441>::create(rate, &ParamValues::defaults(&Spec::new(COPY))).is_none(),
        "no instance through the virtual table"
    );
    assert!(
        BuiltIn::<S, 441>::create(rate, &ParamValues::defaults(&Spec::new(crate::OSC))).is_some(),
        "a built-in one"
    );
    let mut registry = registry().to_vec();
    registry.push(Spec::new(COPY));
    assert_eq!(
        crate::EnginePlan::<S, 441>::build(
            &sine_patch(true),
            &registry,
            rate,
            audio_core::ExecutionMode::Offline,
        )
        .map(|_| ()),
        Err(audio_core::CoreError::Unbuilt {
            node: audio_core::NodeId(3),
            kind: "copy~".into(),
            frames: 441,
        }),
        "the box type outside the registry"
    );
    // At 64 frames, a size of `ENGINE_BLOCKS` a test build holds: the same patch builds.
    assert!(
        crate::EnginePlan::<S, 64>::build(
            &sine_patch(true),
            &registry,
            rate,
            audio_core::ExecutionMode::Offline,
        )
        .is_ok(),
        "built at 64 frames"
    );
}

#[test]
fn refuses_a_box_type_of_its_virtual_table_outside_the_engine_blocks_in_either_precision() {
    refuses_a_box_type_of_its_virtual_table_outside_the_engine_blocks::<Binary64>();
    refuses_a_box_type_of_its_virtual_table_outside_the_engine_blocks::<Binary32>();
}

/// A port of `kind`, for the guard's fixtures.
const fn port_of(kind: audio_core::PortKind) -> PortSpec {
    PortSpec {
        name: Cow::Borrowed("p"),
        description: Cow::Borrowed("a port"),
        kind,
    }
}

/// A signal port, for the guard's fixtures.
static SIGNAL_PORT: [PortSpec; 1] = [port_of(audio_core::PortKind::Signal)];

/// An event port, for the guard's fixtures.
static EVENT_PORT: [PortSpec; 1] = [port_of(audio_core::PortKind::Event)];

#[test]
fn holds_the_built_in_event_bodies_premise_for_every_registered_box() {
    // `BuiltIn` runs a built-in box type's own bodies for its event bodies, so every registered
    // box type carries a signal at each port, as the compile-time guard beside `Kind` holds
    // for the built-in box types it names.
    for spec in registry() {
        assert!(
            signal_only(&spec),
            "{}: an event port: BuiltIn::process_events and BuiltIn::run_driven_events must \
             forward its event bodies first",
            spec.name()
        );
    }
    // The guard's own check refuses an event inlet and an event outlet.
    for (inlets, outlets, expected, what) in [
        (&SIGNAL_PORT, &SIGNAL_PORT, true, "signals alone"),
        (&EVENT_PORT, &SIGNAL_PORT, false, "an event inlet"),
        (&SIGNAL_PORT, &EVENT_PORT, false, "an event outlet"),
    ] {
        let spec = ObjectSpec::new::<super::dac::Dac, 0>(
            "probe~",
            "a probe",
            inlets,
            outlets,
            &[],
            AlgorithmVersion::FIRST,
        );
        assert_eq!(signal_only(&spec), expected, "{what}");
    }
}

#[test]
fn every_box_holds_the_event_laws_through_either_instance_type() {
    // The event laws for every registered box, through the engine's instance type and through
    // its factory: wiring, today, since no registered box takes an event, which the control
    // counts; the first box type with an event inlet (#12 step 16) makes it a law.
    let mut event_inlets = 0_usize;
    for spec in registry() {
        event_inlets = event_inlets.saturating_add(
            spec.inlets()
                .iter()
                .filter(|port| port.kind == audio_core::PortKind::Event)
                .count(),
        );
        assert_eq!(
            audio_testkit::check_event_laws::<
                BuiltIn<Binary64>,
                BuiltIn<Binary64, 16>,
                BuiltIn<Binary32>,
                BuiltIn<Binary32, 16>,
                16,
            >(&spec),
            Ok(()),
            "{}: through BuiltIn",
            spec.name()
        );
        assert_eq!(
            audio_testkit::check_event_laws::<
                Box<dyn BoxInstance<Binary64>>,
                Box<dyn BoxInstance<Binary64, 16>>,
                Box<dyn BoxInstance<Binary32>>,
                Box<dyn BoxInstance<Binary32, 16>>,
                16,
            >(&spec),
            Ok(()),
            "{}: through its factory",
            spec.name()
        );
    }
    assert_eq!(event_inlets, 0, "no registered box takes an event yet");
}

#[test]
fn writes_the_output_s_state_as_no_bytes_and_reads_it_back() {
    use audio_core::state::{StateError, StateFields};
    // `dac~` changes nothing: its state is a record of no field, version 1, of no bytes,
    // which a byte more makes trailing.
    assert_eq!(
        (super::dac::Silent::VERSION.get(), super::dac::Silent::BYTES),
        (1, 0)
    );
    let silent = super::dac::Silent {};
    assert_eq!(silent.write(&mut []), Ok(()));
    assert_eq!(
        silent.write(&mut [0x5A]),
        Err(StateError::OtherSize { given: 1, exact: 0 })
    );
    assert_eq!(super::dac::Silent::read(&[]).map(|_| ()), Ok(()));
    assert_eq!(
        super::dac::Silent::read(&[0x00]).map(|_| ()),
        Err(StateError::Trailing { extra: 1 })
    );
}
