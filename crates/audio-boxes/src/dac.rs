//! `dac~`: the audio output.

use alloc::borrow::Cow;

use audio_core::{
    AlgorithmVersion, Block, Capability, Create, Driven, ObjectSpec, ParamSpec, Parts, PortSpec,
    Sample, SampleRate, Split, Values,
};

/// Audio output: the engine sums the inlets of this box into its output channels.
/// The box itself does nothing, in either precision: written as its parts ([`Split`]), it
/// has no configuration, and its state is a record of no field ([`Silent`]).
#[derive(Debug)]
pub(crate) struct Dac;

audio_core::box_state! {
    /// `dac~`'s state: none, a record of no field, of no bytes.
    #[derive(Debug)]
    pub(crate) struct Silent: version 1, domain (every value) {}
}

impl<S: Sample, const N: usize> Split<S, N> for Dac {
    type Config = ();
    type State = Silent;

    fn process((): &(), _: &mut Silent, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
}

impl Dac {
    /// The output box, as [`Create::create`] and [`crate::BuiltIn`] build it.
    pub(crate) const fn parts<S: Sample, const N: usize>() -> Parts<Self, S, N> {
        Parts::new((), Silent {})
    }
}

impl Create<0> for Dac {
    const BOX_MODE: audio_core::BoxMode = audio_core::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self::parts::<S, N>()
    }
}

/// The `dac~` box type.
pub const DAC: ObjectSpec = ObjectSpec::new::<Dac, 0>(
    "dac~",
    "Audio output: left and right channels sent to the speakers or the host.",
    &[
        PortSpec {
            name: Cow::Borrowed("left"),
            description: Cow::Borrowed("Left channel"),
            kind: audio_core::PortKind::Signal,
        },
        PortSpec {
            name: Cow::Borrowed("right"),
            description: Cow::Borrowed("Right channel"),
            kind: audio_core::PortKind::Signal,
        },
    ],
    &[],
    &[Capability::AudioOutput],
    AlgorithmVersion::FIRST,
);
