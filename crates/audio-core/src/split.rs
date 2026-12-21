//! A box written as its configuration and its state (`spec/engine-design.md`, decision 14,
//! #12 step 28): [`Split`] and [`SplitDriven`], whose bodies take `(&Config, &mut State, …)`
//! and no `self`, and [`Parts`], which owns one of each and is the box the engine calls
//! through [`Object`] and [`Driven`].
//!
//! Why: a body is lent its configuration shared and its state exclusive, so a value a box
//! changes after it is built can only live in its state, which the borrow checker holds,
//! not a review. Every box type the library ships is written so (xtask's gate of the box
//! crates); a test's fake box is not, its whole self being its state.

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

use core::fmt;
use core::marker::PhantomData;

use crate::{Arrival, Block, Driven, Driving, Object, Outbox, Sample, Values};

/// A box type written as its configuration and its state: the bodies of [`Object`], each
/// lent the configuration shared and the state exclusive.
pub trait Split<S: Sample, const N: usize> {
    /// What is fixed when the box is built: from its rate, its precision, its engine block
    /// and the values it was built with, never changed after.
    type Config: Send + fmt::Debug;
    /// Every value the box changes after it is built (decision 14).
    type State: Send + fmt::Debug;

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

/// A box built as its parts: its configuration and its state, which only [`Split`]'s bodies
/// read, the one shared and the other exclusive.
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
/// with more parameters than these counts does not compile until its count is added here.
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

#[cfg(test)]
#[path = "split_tests.rs"]
mod tests;
