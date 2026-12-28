//! A box written as its configuration and its state (`spec/engine-design.md`, decision 14,
//! #12 step 28): [`Split`] and [`SplitDriven`], whose bodies take `(&Config, &mut State, …)`
//! and no `self`, and [`Parts`], which owns one of each and is the box the plan calls
//! through [`Object`] and [`Driven`].
//!
//! Why: a body is lent its configuration shared and its state exclusive, so a value a box
//! changes after it is built can only live in its state. The borrow checker holds what the
//! bodies are lent; the configuration's `Sync` bound refuses a value changed through a
//! shared reference by a cell; the library's `forbid(unsafe_code)` keeps a `static mut` from
//! use, and xtask's split boxes gate refuses an atomic, which `Sync` admits, in the library's sources;
//! the state is a record of [`crate::box_state!`], every value of which `save` writes.
//! Every box type the library ships is written so (the same gate); a test's fake box is not,
//! its whole self being its state.

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

use core::fmt;
use core::marker::PhantomData;

use crate::state::StateFields;
use crate::{Arrival, Block, Driven, Driving, Object, Outbox, Sample, Values};

/// A box type written as its configuration and its state: the bodies of [`Object`], each
/// lent the configuration shared and the state exclusive.
pub trait Split<S: Sample, const N: usize> {
    /// What is fixed when the box is built: from its rate, its precision, its engine block
    /// and the values it was built with, never changed after. `Sync`, so that no cell
    /// changes through the shared reference the bodies are lent: a `Cell` or a `RefCell`
    /// does not compile. An atomic, which `Sync` admits, is refused only in the library's
    /// sources, by xtask's split boxes gate (`split_boxes_gate`).
    ///
    /// ```compile_fail,E0277
    /// use audio_core::{Block, Sample, Split};
    ///
    /// audio_core::box_state! {
    ///     /// Nothing.
    ///     #[derive(Debug)]
    ///     struct Nothing: version 1, domain (every value) {}
    /// }
    ///
    /// struct Cached;
    ///
    /// impl<S: Sample, const N: usize> Split<S, N> for Cached {
    ///     type Config = core::cell::Cell<f64>;
    ///     type State = Nothing;
    ///
    ///     fn process(
    ///         config: &core::cell::Cell<f64>,
    ///         _: &mut Nothing,
    ///         _: &[Block<S, N>],
    ///         _: &mut [Block<S, N>],
    ///     ) {
    ///         config.set(config.get() + 1.0);
    ///     }
    /// }
    /// ```
    type Config: Send + Sync + fmt::Debug;
    /// Every value the box changes after it is built (decision 14): a record of
    /// [`crate::box_state!`], so that its encoding holds every field.
    ///
    /// ```compile_fail,E0277
    /// use audio_core::{Block, Sample, Split};
    ///
    /// struct Unrecorded;
    ///
    /// #[derive(Debug)]
    /// struct Level(f64);
    ///
    /// impl<S: Sample, const N: usize> Split<S, N> for Unrecorded {
    ///     type Config = ();
    ///     type State = Level;
    ///
    ///     fn process(_: &(), state: &mut Level, _: &[Block<S, N>], _: &mut [Block<S, N>]) {
    ///         state.0 += 1.0;
    ///     }
    /// }
    /// ```
    type State: StateFields + Send + fmt::Debug;

    /// [`Object::process`], given the box's parts.
    fn process(
        config: &Self::Config,
        state: &mut Self::State,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
    );

    /// [`Object::process_events`], given the box's parts: by default the box's own body, as
    /// [`Object`]'s default.
    fn process_events(
        config: &Self::Config,
        state: &mut Self::State,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        let _: (&[Arrival], &mut Outbox<'_, N>) = (received, outbox);
        Self::process(config, state, inputs, outputs);
    }
}

/// A box type with `K` parameters written as its parts: the bodies of [`Driven`], each lent
/// the configuration shared and the state exclusive.
pub trait SplitDriven<S: Sample, const N: usize, const K: usize>: Split<S, N> {
    /// [`Driven::set`], given the box's parts.
    fn set(config: &Self::Config, state: &mut Self::State, params: Values<K>);

    /// [`Driven::process_driven`], given the box's parts.
    fn process_driven(
        config: &Self::Config,
        state: &mut Self::State,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        params: Driving<'_, N, K>,
    );

    /// [`Driven::process_driven_events`], given the box's parts: by default its driven body.
    fn process_driven_events(
        config: &Self::Config,
        state: &mut Self::State,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        params: Driving<'_, N, K>,
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        let _: (&[Arrival], &mut Outbox<'_, N>) = (received, outbox);
        Self::process_driven(config, state, inputs, outputs, params);
    }
}

/// A box built as its parts.
///
/// A box built as its parts: its configuration and its state, lent to [`Split`]'s bodies, the one
/// shared and the other exclusive, which alone change the state; both are read, never changed,
/// through [`Parts::config`] and [`Parts::state`], and neither field is reached from outside:
///
/// ```compile_fail,E0616
/// fn reach<T: audio_core::Split<S, N>, S: audio_core::Sample, const N: usize>(
///     parts: &mut audio_core::Parts<T, S, N>,
/// ) -> &mut T::State {
///     &mut parts.state
/// }
/// ```
///
/// while reading them through their accessors compiles:
///
/// ```
/// fn read<T: audio_core::Split<S, N>, S: audio_core::Sample, const N: usize>(
///     parts: &audio_core::Parts<T, S, N>,
/// ) -> (&T::Config, &T::State) {
///     (parts.config(), parts.state())
/// }
/// ```
pub struct Parts<T: Split<S, N>, S: Sample, const N: usize> {
    /// What the box was built with.
    config: T::Config,
    /// What the box changes.
    state: T::State,
    /// The sample type the parts are for, which only `T`'s bounds name.
    computed: PhantomData<fn() -> S>,
}

impl<T: Split<S, N>, S: Sample, const N: usize> Parts<T, S, N> {
    /// The box of these parts.
    #[must_use]
    pub const fn new(config: T::Config, state: T::State) -> Self {
        Self::of(config, state)
    }

    /// [`Parts::new`]'s body, a name cargo-mutants mutates (CLAUDE.md, `delegating_new_gate`).
    const fn of(config: T::Config, state: T::State) -> Self {
        Self {
            config,
            state,
            computed: PhantomData,
        }
    }

    /// The box's configuration.
    #[must_use]
    pub const fn config(&self) -> &T::Config {
        &self.config
    }

    /// The box's state, read only.
    #[must_use]
    pub const fn state(&self) -> &T::State {
        &self.state
    }
}

impl<T: Split<S, N>, S: Sample, const N: usize> fmt::Debug for Parts<T, S, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Parts")
            .field("config", &self.config)
            .field("state", &self.state)
            .finish()
    }
}

impl<T: Split<S, N>, S: Sample, const N: usize> Object<S, N> for Parts<T, S, N> {
    #[inline]
    fn process(&mut self, inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
        T::process(&self.config, &mut self.state, inputs, outputs);
    }

    #[inline]
    fn process_events(
        &mut self,
        inputs: &[Block<S, N>],
        outputs: &mut [Block<S, N>],
        received: &[Arrival],
        outbox: &mut Outbox<'_, N>,
    ) {
        T::process_events(
            &self.config,
            &mut self.state,
            inputs,
            outputs,
            received,
            outbox,
        );
    }
}

/// [`Driven`] for the parts of a box with `K` parameters, one impl per count: a generic one
/// would overlap [`Driven`]'s own impl for every [`Object`] without parameters. A box type
/// with more parameters than these counts, [`MAX_SPLIT_PARAMETERS`] the largest, does not
/// compile until its count is added here. Its body only forwards each call to the box's
/// bodies; cargo-mutants mutates no macro body, so it is held by tests that run each body
/// through it (`proof-bypasses.txt`).
macro_rules! driven_parts {
    ($($k:literal),+) => {$(
        impl<T: SplitDriven<S, N, $k>, S: Sample, const N: usize> Driven<S, N, $k>
            for Parts<T, S, N>
        {
            #[inline]
            fn set(&mut self, params: Values<$k>) {
                T::set(&self.config, &mut self.state, params);
            }

            #[inline]
            fn process_driven(
                &mut self,
                inputs: &[Block<S, N>],
                outputs: &mut [Block<S, N>],
                params: Driving<'_, N, $k>,
            ) {
                T::process_driven(&self.config, &mut self.state, inputs, outputs, params);
            }

            #[inline]
            fn process_driven_events(
                &mut self,
                inputs: &[Block<S, N>],
                outputs: &mut [Block<S, N>],
                params: Driving<'_, N, $k>,
                received: &[Arrival],
                outbox: &mut Outbox<'_, N>,
            ) {
                T::process_driven_events(
                    &self.config,
                    &mut self.state,
                    inputs,
                    outputs,
                    params,
                    received,
                    outbox,
                );
            }
        }
    )+};
}

driven_parts!(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16);

/// The most parameters a box written as its parts may have (`spec/engine-design.md`,
/// decision 14).
///
/// The largest count `driven_parts!` implements [`Driven`] for on [`Parts`], raised by adding
/// counts there.
///
/// A box type with one more does not compile:
///
/// ```compile_fail,E0277
/// use audio_core::{Block, Driving, Parts, Sample, Split, SplitDriven, Values, Driven};
///
/// audio_core::box_state! {
///     /// Nothing.
///     #[derive(Debug)]
///     struct Nothing: version 1, domain (every value) {}
/// }
///
/// struct Wide;
///
/// impl<S: Sample, const N: usize> Split<S, N> for Wide {
///     type Config = ();
///     type State = Nothing;
///
///     fn process(_: &(), _: &mut Nothing, _: &[Block<S, N>], _: &mut [Block<S, N>]) {}
/// }
///
/// impl<S: Sample, const N: usize> SplitDriven<S, N, 17> for Wide {
///     fn set(_: &(), _: &mut Nothing, _: Values<17>) {}
///
///     fn process_driven(
///         _: &(),
///         _: &mut Nothing,
///         _: &[Block<S, N>],
///         _: &mut [Block<S, N>],
///         _: Driving<'_, N, 17>,
///     ) {
///     }
/// }
///
/// fn driven<S: Sample, const N: usize>(parts: Parts<Wide, S, N>) -> impl Driven<S, N, 17> {
///     parts
/// }
/// ```
pub const MAX_SPLIT_PARAMETERS: usize = 16;

#[cfg(test)]
#[path = "split_tests.rs"]
mod tests;
