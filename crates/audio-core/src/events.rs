//! A frame's box events: the worst case a plan computes for its capacity
//! (`spec/engine-design.md`, decision 4, "A frame's capacity of box events").

#![cfg_attr(not(test), forbid(clippy::arithmetic_side_effects))]

/// What a box declares it sends (decision 25), as the worst case reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Emitter {
    /// The most events it sends for each one it receives
    /// ([`crate::Create::EVENTS_PER_EVENT`]).
    pub per_event: u16,
    /// The most events it sends of its own at one frame ([`crate::Create::EVENTS_PER_FRAME`]).
    pub per_frame: u16,
}

impl Emitter {
    /// What the box type `spec` declares it sends.
    #[must_use]
    pub const fn of(spec: &crate::ObjectSpec) -> Self {
        Self {
            per_event: spec.events_per_event(),
            per_frame: spec.events_per_frame(),
        }
    }
}

/// The most box events one frame carries across the event cables `cables` between the boxes
/// `emitters`, each cable `(from, to)` naming two boxes by their place in execution order.
///
/// One pass in that order: a box sends its own events and, for each box event that reaches
/// it, as many as it declares per event received; each of its event cables carries at most
/// what it sends, all of it reaching the box the cable names. The sum of what every cable
/// carries is the worst case, in saturating arithmetic: the largest count stands for every
/// larger one. A cable that is not forward (to its own box or an earlier one), or that names a
/// box the list lacks, which a plan never gives, still counts what it carries, which reaches
/// no box that answers later. Host events are not counted: their quota is decision 19's.
#[must_use]
pub fn worst_case(emitters: &[Emitter], cables: &[(usize, usize)]) -> u64 {
    let mut arrivals: alloc::vec::Vec<u64> = emitters.iter().map(|_| 0).collect();
    let mut by_source: alloc::vec::Vec<(usize, usize)> = cables.to_vec();
    by_source.sort_unstable();
    let mut sorted = by_source.iter().peekable();
    let mut total = 0_u64;
    for (place, emitter) in emitters.iter().enumerate() {
        let heard = arrivals.get(place).copied().unwrap_or_default();
        let sends = u64::from(emitter.per_event)
            .saturating_mul(heard)
            .saturating_add(u64::from(emitter.per_frame));
        while let Some(&(_, to)) = sorted.next_if(|&&(from, _)| from <= place) {
            total = total.saturating_add(sends);
            if let Some(arrived) = arrivals.get_mut(to) {
                *arrived = arrived.saturating_add(sends);
            }
        }
    }
    total
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
