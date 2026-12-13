//! `dac~`: the audio output.

use alloc::borrow::Cow;

use audio_core::{
    AlgorithmVersion, Block, Capability, Create, Driven, Object, ObjectSpec, ParamSpec, PortSpec,
    Sample, SampleRate, Values,
};

/// Audio output: the engine sums the inlets of this box into its output channels.
/// The box itself does nothing, in either precision.
#[derive(Debug)]
pub(crate) struct Dac;

impl<S: Sample, const N: usize> Object<S, N> for Dac {
    fn process(&mut self, _inputs: &[Block<S, N>], _outputs: &mut [Block<S, N>]) {}
}

impl Create<0> for Dac {
    const BOX_MODE: audio_core::BoxMode = audio_core::BoxMode::LiveCapable;
    const PARAMS: &'static [ParamSpec; 0] = &[];

    fn create<S: Sample, const N: usize>(
        _rate: SampleRate,
        _: Values<0>,
    ) -> impl Driven<S, N, 0> + 'static {
        Self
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
