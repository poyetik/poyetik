//! Poyetik boxes.
//!
//! Each box type lives in its own module and depends only on the `audio-core`
//! contract, written once for both precisions: generic over `audio_core::Sample`, its
//! arithmetic through the engine's math layer (this crate does not depend on `libm`). [`registry`]
//! lists every box type; being in the registry is enough for a box to be checked against the
//! generic laws of `audio-testkit`. [`BuiltIn`] is how the engine's plans hold them, so that a
//! built-in box is called with no indirect call.
//!
//! Like the core, this crate is `no_std` and forbids `unsafe`; outside its tests it also
//! forbids float arithmetic (Clippy's `float_arithmetic`): a box computes with the sample
//! types, whose operators are the math layer's, and the compiler refuses any lifting. It
//! builds for every target; its unit tests build on `x86_64` and aarch64 hosts only, since
//! the oscillator's are measured under each host's flush mode through `fpenv`, which
//! supports those two (#24 step 159 is to run them on wasm32 and a 32-bit target).

#![no_std]
#![forbid(unsafe_code)]
#![cfg_attr(not(test), forbid(clippy::float_arithmetic))]
#![doc(test(attr(forbid(unsafe_code))))]
// A public enum that may gain a variant is `#[non_exhaustive]`, so that adding one breaks no
// caller; one that is closed by its decision says why where it is declared.
#![deny(clippy::exhaustive_enums)]
#![deny(clippy::exhaustive_structs)]

extern crate alloc;

mod dac;
mod osc;

use alloc::boxed::Box;

use audio_core::{
    Arrival, BLOCK_SIZE, Block, BoxInstance, Dispatch, DrivenValues, Endless, Object, Outbox,
    ParamValues, Plan, Renderer, Sample, SampleRate, Spec, Typed,
};

pub use dac::DAC;
pub use osc::OSC;

/// Every box type of the engine, each spec made a box type of its own ([`Spec`]).
///
/// Each call makes new box types: two calls' `osc~` are two box types, whose values each
/// refuses from the other (`audio_core::Typed`). An engine builds it once and keeps it, giving
/// it to each plan it builds, so that the values it makes for one of its plans are those of
/// that plan's box types.
#[must_use]
pub fn registry() -> [Spec; 2] {
    [Spec::new(OSC), Spec::new(DAC)]
}

/// The engine's plan computing in `S`, its box instances held as [`BuiltIn`].
///
/// A built-in box type is then called directly (`spec/engine-design.md`, decision 33): the
/// plan of every host of the engine, where `audio_core::Plan` names the instance type
/// itself.
pub type EnginePlan<S, const N: usize = BLOCK_SIZE> = Plan<S, BuiltIn<S, N>, N>;

/// The engine's offline renderer computing in `S` and giving `D`, of an [`EnginePlan`], of a
/// known length or not as `L` says (`audio_core::Length`: `Endless` by default, `Lasting`).
pub type EngineRenderer<S, D, const N: usize = BLOCK_SIZE, L = Endless> =
    Renderer<S, BuiltIn<S, N>, D, N, L>;

/// An instance of a box type of [`registry`], called directly, or of any other box type
/// (one loaded at run time), called through its virtual table.
///
/// It is the instance type of the engine's plans ([`EnginePlan`], [`EngineRenderer`]),
/// which call a built-in box with no indirect call (`spec/engine-design.md`, decision 33).
/// It creates a built-in box type at any engine block (decision 2), and any other only at
/// the engine blocks the build holds for its virtual table (`audio_core::ENGINE_BLOCKS`,
/// `audio_core::NAMED_ENGINE_BLOCK`), none at another, which the plan refuses
/// (`audio_core::CoreError::Unbuilt`).
///
/// A box whose state is larger than a pointer is kept on the heap, as the virtual table's
/// instances are: the form measured faster per block, while held inline it loads plans
/// faster but costs `osc~` more per block in binary32, the real-time path coming first
/// (`spec/benchmarks.md`, "Measured design choices", where the trade is dated; it is
/// measured again whenever this type or the plan's per-block code changes).
///
/// No instance exists at an engine block outside 1 to `audio_core::MAX_ENGINE_BLOCK`
/// frames (decision 2): its constructor does not compile there, 0 and one more alike, since
/// it holds the constructor of a box type outside the registry, the virtual table's, which
/// asserts its engine block.
///
/// ```compile_fail,E0080
/// use audio_boxes::BuiltIn;
/// use audio_core::{Binary64, Dispatch};
/// let create: fn(_, &_) -> Option<_> = <BuiltIn<Binary64, 0> as Dispatch<Binary64, 0>>::create;
/// let _ = std::hint::black_box(create);
/// ```
///
/// ```compile_fail,E0080
/// use audio_boxes::BuiltIn;
/// use audio_core::{Binary64, Dispatch};
/// let create: fn(_, &_) -> Option<_> = <BuiltIn<Binary64, 1_048_577> as Dispatch<Binary64, 1_048_577>>::create;
/// let _ = std::hint::black_box(create);
/// ```
#[derive(Debug)]
pub struct BuiltIn<S: Sample, const N: usize = BLOCK_SIZE>(Kind<S, N>);

/// Whether every port of `spec` carries a signal: the premise of [`BuiltIn`]'s event bodies,
/// which run a built-in box type's own bodies.
const fn signal_only(spec: &audio_core::ObjectSpec) -> bool {
    signals_only(spec.inlets()) && signals_only(spec.outlets())
}

/// Whether every port of `ports` carries a signal.
const fn signals_only(mut ports: &[audio_core::PortSpec]) -> bool {
    while let [port, rest @ ..] = ports {
        if !matches!(port.kind, audio_core::PortKind::Signal) {
            return false;
        }
        ports = rest;
    }
    true
}

/// The built-in box types' specs, read by the premise below: a static, never dropped, where
/// a constant's temporary would need a destructor at compile time.
static BUILT_IN: [audio_core::ObjectSpec; 2] = [OSC, DAC];

// The premise of `BuiltIn`'s event bodies, held where the compiler sees it: no built-in box
// type has an event port, or it would lose its events through them. A `const _` is always
// evaluated.
const _: () = {
    let [osc, dac] = &BUILT_IN;
    assert!(
        signal_only(osc) && signal_only(dac),
        "a built-in box type with an event port: BuiltIn::process_events and \
         BuiltIn::run_driven_events must forward its event bodies first"
    );
};

/// Which box type an instance is of.
#[derive(Debug)]
enum Kind<S: Sample, const N: usize> {
    /// `osc~`.
    Osc(Box<Typed<audio_core::Parts<osc::Osc, S, N>, 1>>),
    /// `dac~`, which holds no state.
    Dac(Typed<audio_core::Parts<dac::Dac, S, N>, 0>),
    /// A box type outside the registry.
    Other(Box<dyn BoxInstance<S, N>>),
}

impl<S: Sample, const N: usize> Object<S, N> for BuiltIn<S, N> {
    fn process(&mut self, inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        match &mut self.0 {
            Kind::Osc(instance) => instance.process(inputs, outputs),
            Kind::Dac(instance) => instance.process(inputs, outputs),
            Kind::Other(instance) => instance.process(inputs, outputs),
        }
    }

    fn process_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        // The registry's box types have no event port (held at compile time beside `Kind`), so
        // their event bodies are their defaults, their own bodies: run as such, so that the module
        // holds no second copy of them for a body a plan never runs for them. A new built-in box
        // type chooses here; one with an event port forwards its event bodies (#12 step 16), or the
        // bypass is measured again (`spec/benchmarks.md`).
        match self.0 {
            Kind::Other(ref mut instance) => {
                instance.process_events(inputs, outputs, received, outbox);
            }
            Kind::Osc(_) | Kind::Dac(_) => self.process(inputs, outputs),
        }
    }
}

impl<S: Sample, const N: usize> BoxInstance<S, N> for BuiltIn<S, N> {
    fn receive(&mut self, values: &ParamValues) -> bool {
        match &mut self.0 {
            Kind::Osc(instance) => BoxInstance::<S, N>::receive(instance, values),
            Kind::Dac(instance) => BoxInstance::<S, N>::receive(instance, values),
            Kind::Other(instance) => instance.receive(values),
        }
    }

    fn run_driven(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &DrivenValues<N>,
    ) -> bool {
        match &mut self.0 {
            Kind::Osc(instance) => instance.run_driven(inputs, outputs, values),
            Kind::Dac(instance) => instance.run_driven(inputs, outputs, values),
            Kind::Other(instance) => instance.run_driven(inputs, outputs, values),
        }
    }

    fn run_driven_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        values: &DrivenValues<N>,
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) -> bool {
        // As `process_events`: the registry's box types run their driven body.
        match self.0 {
            Kind::Other(ref mut instance) => {
                instance.run_driven_events(inputs, outputs, values, received, outbox)
            }
            Kind::Osc(_) | Kind::Dac(_) => self.run_driven(inputs, outputs, values),
        }
    }
}

impl<S: Sample, const N: usize> Dispatch<S, N> for BuiltIn<S, N> {
    /// The box type is told by the name of the spec the values carry, which is sound under
    /// the invariant that no other box type of an engine has a built-in's name, which the
    /// engine's store enforces: made with [`registry`], it refuses to load a box type of a
    /// built-in's name (`audio_core::Store::load`, `audio_core::LoadError::BuiltIn`). A spec
    /// named `osc~` or `dac~` is then [`OSC`] or [`DAC`], a spec being built only from its box
    /// type's own parameters and instances (`audio_core::ObjectSpec::new`,
    /// `audio_core::ObjectSpec::loaded`) and the types of the built-in boxes being private to
    /// this crate. Any other name is another box type, created through its factory. The instance keeps the values' own spec, so it refuses
    /// the values of any other box type, a built-in of another registry included
    /// (`audio_core::Typed`).
    #[inline]
    fn create(rate: SampleRate, values: &ParamValues) -> Option<Self> {
        let spec = values.spec();
        if spec.name() == OSC.name() {
            let params = values.params().array();
            params.map(|params| {
                Self(Kind::Osc(Box::new(Typed::new(
                    spec,
                    osc::Osc::of(rate, params),
                ))))
            })
        } else if spec.name() == DAC.name() {
            Some(Self(Kind::Dac(Typed::new(spec, dac::Dac::parts()))))
        } else {
            <Box<dyn BoxInstance<S, N>> as Dispatch<S, N>>::create(rate, values)
                .map(|instance| Self(Kind::Other(instance)))
        }
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
