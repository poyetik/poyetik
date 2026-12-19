//! A frame's box events: the worst case a plan computes for its capacity
//! (`spec/engine-design.md`, decision 4, "A frame's capacity of box events").

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

/// What a box declares it sends (decision 25), as the worst case reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Declared {
    /// The most events it sends for each one it receives
    /// ([`crate::Create::EVENTS_PER_EVENT`]).
    pub per_event: u16,
    /// The most events it sends of its own at one frame ([`crate::Create::EVENTS_PER_FRAME`]).
    pub per_frame: u16,
}

impl Declared {
    /// What the box type `spec` declares it sends.
    #[must_use]
    pub const fn of(spec: &crate::ObjectSpec) -> Self {
        Self {
            per_event: spec.events_per_event(),
            per_frame: spec.events_per_frame(),
        }
    }
}

/// What the events of a cable reach at the box it ends on, as the worst case reads them
/// (decision 4, "Events into a parameter").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    /// An event inlet: the box's event bodies receive them, and it answers each as it declares.
    Inlet,
    /// A parameter: they change one of the box's values, which never answers them.
    Parameter,
}

/// The most box events one frame carries across the event cables `cables` between the boxes
/// `declarations`.
///
/// Each cable `(from, to, reach)` names two boxes by their place in execution order and what
/// its events reach.
///
/// One pass in that order: a box sends its own events and, for each box event that reaches one of
/// its event inlets, as many as it declares per event received; each of its event cables carries at
/// most what it sends, counted once, which the box the cable names answers only when they reach an
/// event inlet ([`Reach::Inlet`]), never a parameter. The sum of what every cable carries is the
/// worst case, in saturating arithmetic: the largest count stands for every larger one. A cable
/// that is not forward (to its own box or an earlier one), or that ends on a box the list lacks,
/// still counts what its box sends, which reaches no box that answers later; a cable from a box the
/// list lacks carries nothing, no box sending it. A plan gives neither. Host events are counted
/// only as a plan counts them, as a box before every other (`delivery_of`): their quota is decision
/// 19's.
#[must_use]
pub(crate) fn worst_case(declarations: &[Declared], cables: &[(usize, usize, Reach)]) -> u64 {
    let mut arrivals: alloc::vec::Vec<u64> = declarations.iter().map(|_| 0).collect();
    // Each cable by its source, then its place in `cables`: a sort of pairs, the same code as
    // the plan's other sorts of pairs, rather than one of triples of its own.
    let mut by_source: alloc::vec::Vec<(usize, usize)> = cables
        .iter()
        .enumerate()
        .map(|(index, &(from, _, _))| (from, index))
        .collect();
    by_source.sort_unstable();
    let mut sorted = by_source.iter().peekable();
    let mut total = 0_u64;
    for (place, declared) in declarations.iter().enumerate() {
        let heard = arrivals.get(place).copied().unwrap_or_default();
        let sends = u64::from(declared.per_event)
            .saturating_mul(heard)
            .saturating_add(u64::from(declared.per_frame));
        while let Some(&(_, index)) = sorted.next_if(|&&(from, _)| from <= place) {
            for &(_, to, reach) in Option::into_iter(cables.get(index)) {
                total = total.saturating_add(sends);
                if let (Reach::Inlet, Some(arrived)) = (reach, arrivals.get_mut(to)) {
                    *arrived = arrived.saturating_add(sends);
                }
            }
        }
    }
    total
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
