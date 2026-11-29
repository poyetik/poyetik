//! The box types an engine holds: its registry's, and those it loads at run time.

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;

use crate::Spec;

/// The box types of an engine: the registry it is made with, then the box types loaded since,
/// each name held by one box type at most.
///
/// Owned by the engine, which gives [`Store::specs`] to each plan it builds
/// ([`crate::Plan::build`]): a plan resolves a box's name among the registry's box types, then
/// the loaded ones. Loading refuses a name a box type of the store already has
/// ([`Store::load`]), the registry's above all, so that a name in a plan of the store's names
/// one box type: a box type told by its name (`audio_boxes::BuiltIn`) is the registry's.
///
/// Unloading a box type ([`Store::unload`]) takes its name away from the plans built after it,
/// and from nothing else: the store drops its `Arc` only, so every instance and every value
/// made of it keeps its own and renders on, the spec released with the last of them.
#[derive(Debug)]
pub struct Store {
    /// The registry's box types, then the loaded ones, in the order they were loaded.
    specs: Vec<Spec>,
    /// How many of [`Store::specs`] are the registry's, which come first.
    registry: usize,
}

impl Store {
    /// The store of an engine whose box types are `registry`'s, none loaded yet.
    ///
    /// Its names are taken as they are: that a registry's names are unique is a law of the
    /// registry (`audio_testkit::check_registry`).
    #[must_use]
    pub const fn new(registry: Vec<Spec>) -> Self {
        Self::made(registry)
    }

    /// [`Store::new`]'s body, a function of its own so that mutation testing reaches it:
    /// cargo-mutants never mutates a function named `new`.
    const fn made(registry: Vec<Spec>) -> Self {
        Self {
            registry: registry.len(),
            specs: registry,
        }
    }

    /// Every box type of the store, the registry's then the loaded ones, as a plan resolves
    /// names among them ([`crate::Plan::build`]).
    #[must_use]
    pub fn specs(&self) -> &[Spec] {
        &self.specs
    }

    /// Loads the box type `spec`, which the plans built after it resolve by its name.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::BuiltIn`] when a box type of the registry has its name, and
    /// [`LoadError::Loaded`] when a box type loaded before it has, each giving `spec` back.
    pub fn load(&mut self, spec: Spec) -> Result<(), LoadError> {
        match self.find(spec.name()) {
            Some((place, _)) if place < self.registry => Err(LoadError::BuiltIn(spec)),
            Some(_) => Err(LoadError::Loaded(spec)),
            None => {
                self.specs.push(spec);
                Ok(())
            }
        }
    }

    /// Unloads the box type `name`, loaded before: the plans built after it no longer resolve
    /// the name, while the instances made of it keep its spec and render on, the spec released
    /// with the last of them ([`Store`]).
    ///
    /// # Errors
    ///
    /// Returns [`UnloadError::BuiltIn`] when `name` is a box type of the registry, which
    /// stays, and [`UnloadError::Unknown`] when no box type of the store has it.
    pub fn unload(&mut self, name: &str) -> Result<(), UnloadError> {
        match self.find(name) {
            Some((place, spec)) if place < self.registry => {
                Err(UnloadError::BuiltIn(Arc::clone(spec)))
            }
            Some((place, _)) => {
                drop(self.specs.remove(place));
                Ok(())
            }
            None => Err(UnloadError::Unknown(String::from(name))),
        }
    }

    /// The box type of the store named `name`, if one is, with its place among
    /// [`Store::specs`].
    fn find(&self, name: &str) -> Option<(usize, &Spec)> {
        self.specs
            .iter()
            .enumerate()
            .find(|(_, spec)| spec.name() == name)
    }
}

/// Why a box type is not loaded ([`Store::load`]): its name is another box type's of the
/// store, so that a name resolves to one box type. Each gives back the box type refused.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum LoadError {
    /// A box type of the registry has its name.
    BuiltIn(Spec),
    /// A box type loaded before it has its name.
    Loaded(Spec),
}

impl LoadError {
    /// The box type refused, as it was given.
    #[must_use]
    pub const fn spec(&self) -> &Spec {
        match self {
            Self::BuiltIn(spec) | Self::Loaded(spec) => spec,
        }
    }

    /// The name of the box type refused.
    #[must_use]
    pub fn name(&self) -> &str {
        self.spec().name()
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.name();
        match self {
            Self::BuiltIn(_) => write!(
                f,
                "cannot load box type \"{name}\": a built-in box type has its name"
            ),
            Self::Loaded(_) => write!(
                f,
                "cannot load box type \"{name}\": a box type loaded before has its name"
            ),
        }
    }
}

/// An error of its own, with no cause: a host passes it on as any other.
impl core::error::Error for LoadError {}

/// Why a box type is not unloaded ([`Store::unload`]).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum UnloadError {
    /// The name is a box type of the registry's, which stays as long as the store.
    BuiltIn(Spec),
    /// No box type of the store has the name, as it was given.
    Unknown(String),
}

impl UnloadError {
    /// The name given to unload.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::BuiltIn(spec) => spec.name(),
            Self::Unknown(name) => name,
        }
    }
}

impl fmt::Display for UnloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.name();
        match self {
            Self::BuiltIn(_) => write!(f, "cannot unload box type \"{name}\": it is built in"),
            Self::Unknown(_) => write!(
                f,
                "cannot unload box type \"{name}\": no box type of that name is loaded"
            ),
        }
    }
}

/// An error of its own, with no cause: a host passes it on as any other.
impl core::error::Error for UnloadError {}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
