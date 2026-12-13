//! Tests of the store of an engine's box types: what it loads, refuses and unloads, and what
//! the plans built with it resolve.

extern crate std;

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use super::{LoadError, Store, UnloadError};
use crate::{
    AlgorithmVersion, Binary64, Block, BoxInstance, Connection, CoreError, Create, Driven,
    ExecutionMode, Node, NodeId, Object, ObjectSpec, ParamSpec, Patch, Plan, PortSpec, Sample,
    SampleRate, Spec, Values,
};

/// Outputs nothing: the box type of every spec of these tests.
#[derive(Debug)]
struct Silent;

impl<S: Sample, const N: usize> Object<S, N> for Silent {
    fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        for output in outputs {
            *output = [S::ZERO; N];
        }
    }
}

impl Create<0> for Silent {
    const BOX_MODE: crate::BoxMode = crate::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
    }
}

/// A box type named `name`, built at run time from owned texts, of one outlet.
fn loaded(name: &str) -> Spec {
    Spec::new(ObjectSpec::loaded::<Silent, 0>(
        String::from(name),
        String::from("silence, loaded"),
        vec![],
        vec![PortSpec {
            name: Cow::Owned(String::from("out")),
            description: Cow::Owned(String::from("silence")),
            kind: crate::PortKind::Signal,
        }],
        vec![],
        AlgorithmVersion::FIRST,
    ))
}

/// A registry of two box types, `a~` and `b~`.
fn registry() -> Vec<Spec> {
    vec![
        Spec::new(ObjectSpec::new::<Silent, 0>(
            "a~",
            "silence",
            &[],
            &[],
            &[],
            AlgorithmVersion::FIRST,
        )),
        loaded("b~"),
    ]
}

/// The names of the store's box types, in order.
fn names(store: &Store) -> Vec<&str> {
    store.specs().iter().map(|spec| spec.name()).collect()
}

/// Whether the store's box types are `expected`, each the same `Arc`, in order.
fn holds(store: &Store, expected: &[&Spec]) -> bool {
    store.specs().len() == expected.len()
        && store
            .specs()
            .iter()
            .zip(expected)
            .all(|(held, &spec)| Spec::ptr_eq(held, spec))
}

#[test]
fn holds_its_registry_then_what_it_loads_in_order() {
    let registry = registry();
    let [first, second] = [&registry[0], &registry[1]].map(Spec::clone);
    let mut store = Store::new(registry);
    assert!(holds(&store, &[&first, &second]), "the registry, as given");
    let (third, fourth) = (loaded("c~"), loaded("d~"));
    assert_eq!(
        store
            .load(Spec::clone(&third))
            .map_err(|refused| refused.to_string()),
        Ok(())
    );
    assert_eq!(
        store
            .load(Spec::clone(&fourth))
            .map_err(|refused| refused.to_string()),
        Ok(())
    );
    assert!(
        holds(&store, &[&first, &second, &third, &fourth]),
        "then what it loads, in order"
    );
    assert_eq!(names(&store), ["a~", "b~", "c~", "d~"], "by their names");
}

#[test]
fn refuses_to_load_a_name_its_registry_holds_giving_the_spec_back() {
    let mut store = Store::new(registry());
    for name in ["a~", "b~"] {
        let twin = loaded(name);
        let refused = store.load(Spec::clone(&twin)).expect_err("a built-in name");
        assert_eq!(
            refused.to_string(),
            alloc::format!("cannot load box type \"{name}\": a built-in box type has its name"),
            "said"
        );
        assert!(
            matches!(&refused, LoadError::BuiltIn(spec) if Spec::ptr_eq(spec, &twin)),
            "{name}: the spec given back"
        );
        assert!(Spec::ptr_eq(refused.spec(), &twin), "{name}: its spec");
        assert_eq!(refused.name(), name, "its name");
        assert_eq!(names(&store), ["a~", "b~"], "{name}: nothing loaded");
    }
}

#[test]
fn refuses_to_load_a_name_loaded_before_giving_the_spec_back() {
    let mut store = Store::new(registry());
    let (third, fourth) = (loaded("c~"), loaded("d~"));
    assert_eq!(
        store
            .load(Spec::clone(&third))
            .map_err(|refused| refused.to_string()),
        Ok(())
    );
    assert_eq!(
        store
            .load(Spec::clone(&fourth))
            .map_err(|refused| refused.to_string()),
        Ok(())
    );
    for name in ["c~", "d~"] {
        let twin = loaded(name);
        let refused = store.load(Spec::clone(&twin)).expect_err("a loaded name");
        assert_eq!(
            refused.to_string(),
            alloc::format!(
                "cannot load box type \"{name}\": a box type loaded before has its name"
            ),
            "said"
        );
        assert!(
            matches!(&refused, LoadError::Loaded(spec) if Spec::ptr_eq(spec, &twin)),
            "{name}: the spec given back"
        );
        assert_eq!(refused.name(), name, "its name");
    }
    let [first, second] = [&store.specs()[0], &store.specs()[1]].map(Spec::clone);
    assert!(
        holds(&store, &[&first, &second, &third, &fourth]),
        "the box types loaded first kept"
    );
}

#[test]
fn unloads_a_loaded_name_only_and_frees_it_for_another() {
    let mut store = Store::new(registry());
    let [first, second] = [&store.specs()[0], &store.specs()[1]].map(Spec::clone);
    let (third, fourth, last) = (loaded("c~"), loaded("d~"), loaded("e~"));
    for spec in [&third, &fourth, &last] {
        assert_eq!(
            store
                .load(Spec::clone(spec))
                .map_err(|refused| refused.to_string()),
            Ok(())
        );
    }
    assert_eq!(
        store.unload("d~").map_err(|refused| refused.to_string()),
        Ok(()),
        "d~"
    );
    assert!(
        holds(&store, &[&first, &second, &third, &last]),
        "the others kept, in order"
    );
    assert_eq!(
        store.unload("c~").map_err(|refused| refused.to_string()),
        Ok(()),
        "c~"
    );
    assert!(
        holds(&store, &[&first, &second, &last]),
        "the first loaded unloaded"
    );
    for name in ["c~", "d~", "x~", ""] {
        let refused = store.unload(name).expect_err("not loaded");
        assert_eq!(
            refused.to_string(),
            alloc::format!("cannot unload box type \"{name}\": no box type of that name is loaded"),
            "said"
        );
        assert!(
            matches!(&refused, UnloadError::Unknown(given) if given == name),
            "{name}: the name given"
        );
        assert_eq!(refused.name(), name, "its name");
    }
    for (name, spec) in [("a~", &first), ("b~", &second)] {
        let refused = store.unload(name).expect_err("built in");
        assert_eq!(
            refused.to_string(),
            alloc::format!("cannot unload box type \"{name}\": it is built in"),
            "said"
        );
        assert!(
            matches!(&refused, UnloadError::BuiltIn(held) if Spec::ptr_eq(held, spec)),
            "{name}: the registry's spec"
        );
        assert_eq!(refused.name(), name, "its name");
    }
    assert!(
        holds(&store, &[&first, &second, &last]),
        "nothing unloaded by a refusal"
    );
    let again = loaded("d~");
    assert_eq!(
        store
            .load(Spec::clone(&again))
            .map_err(|refused| refused.to_string()),
        Ok(()),
        "a name unloaded is free"
    );
    assert!(
        holds(&store, &[&first, &second, &last, &again]),
        "loaded last"
    );
}

/// The patch of one box of the box type `kind`.
fn one(kind: &str) -> Patch {
    Patch::new(
        vec![Node {
            id: NodeId(7),
            kind: String::from(kind),
            params: alloc::collections::BTreeMap::new(),
        }],
        Vec::<Connection>::new(),
    )
    .expect("a valid patch")
}

/// The plan of `patch` with the box types of `store`, through their virtual tables.
fn plan(
    patch: &Patch,
    store: &Store,
) -> Result<Plan<Binary64, Box<dyn BoxInstance<Binary64>>>, CoreError> {
    Plan::build(
        patch,
        store.specs(),
        SampleRate::new(48_000)?,
        ExecutionMode::Live,
    )
}

/// Unloading takes the name away from the plans built after it, and from no plan built
/// before: the spec lives on in the plan's box, released with it.
#[test]
fn refuses_new_plans_of_a_name_unloaded_and_keeps_the_live_ones() {
    let mut store = Store::new(registry());
    let spec = loaded("c~");
    assert_eq!(
        store
            .load(Spec::clone(&spec))
            .map_err(|refused| refused.to_string()),
        Ok(())
    );
    let patch = one("c~");
    let live = plan(&patch, &store).map_err(|refused| refused.to_string());
    assert_eq!(
        live.as_ref()
            .map(|built| built.execution_order().collect::<Vec<_>>())
            .map_err(String::clone),
        Ok(vec![NodeId(7)]),
        "resolved while loaded"
    );
    let held = Spec::strong_count(&spec);
    assert_eq!(
        store.unload("c~").map_err(|refused| refused.to_string()),
        Ok(())
    );
    assert_eq!(
        plan(&patch, &store)
            .map(|_| ())
            .map_err(|refused| refused.to_string()),
        Err(String::from("box 7: unknown box type \"c~\"")),
        "a new plan refused"
    );
    assert_eq!(
        Spec::strong_count(&spec),
        held - 1,
        "the store's Arc dropped, the plan's kept"
    );
    drop(live);
    assert_eq!(
        Spec::strong_count(&spec),
        1,
        "released with the plan, but this test's"
    );
    assert_eq!(
        plan(&one("a~"), &store)
            .map(|built| built.execution_order().collect::<Vec<_>>())
            .map_err(|refused| refused.to_string()),
        Ok(vec![NodeId(7)]),
        "the registry's resolved still"
    );
}

#[test]
fn are_errors_of_their_own() {
    let errors: [Box<dyn core::error::Error>; 2] = [
        Box::new(LoadError::Loaded(loaded("c~"))),
        Box::new(UnloadError::Unknown(String::from("c~"))),
    ];
    for error in &errors {
        assert!(error.source().is_none(), "{error}: no cause of its own");
    }
    assert_eq!(
        errors.map(|error| error.to_string()),
        [
            "cannot load box type \"c~\": a box type loaded before has its name",
            "cannot unload box type \"c~\": no box type of that name is loaded",
        ],
        "said as they display"
    );
}
