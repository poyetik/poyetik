//! The event laws: a box renders and sends the same, given the same events, by either of its
//! event bodies (`spec/engine-design.md`, decision 25, "Events in a box's bodies"), as the
//! driven laws hold its steady and driven bodies equal.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use audio_battery::{BLOCKS, param_sets, splitmix64};
use audio_core::host::{ParamBounds as _, Raw};
use audio_core::{
    Arrival, BLOCK_SIZE, Binary32, Binary64, Block, Cause, Declared, Dispatch, DrivenValues,
    Ledger, Outbox, ParamValues, PortKind, Sample, SampleRate, Sent, Spec,
};

use crate::heap_operations_during;
use crate::laws::{LawSample, check_heap, entry, shown, unbuilt, unlawful};
use crate::matrix::sample_rates;

/// The most events a block of the laws gives a box: enough for two at one frame and an
/// answer to each, few enough that a box's declared room stays small.
const MOST_ARRIVALS: u64 = 4;

/// Checks the event laws of `spec`'s box type in engine blocks of [`BLOCK_SIZE`] frames
/// ([`check_event_laws_at`]).
///
/// Its instances are created by `T64` in binary64 and `T32` in binary32, and by `F64` and
/// `F32` in the fine blocks of `R` frames the moving values' reference renders in.
///
/// # Errors
///
/// Returns [`check_event_laws_at`]'s.
pub fn check_event_laws<T64, F64, T32, F32, const R: usize>(spec: &Spec) -> Result<(), String>
where
    T64: Dispatch<Binary64> + 'static,
    F64: Dispatch<Binary64, R> + 'static,
    T32: Dispatch<Binary32> + 'static,
    F32: Dispatch<Binary32, R> + 'static,
{
    check_event_laws_at::<T64, F64, T32, F32, BLOCK_SIZE, R>(spec)
}

/// Checks that a box renders and sends the same by either event body, given the same events.
///
/// In both precisions, at every sample rate of the matrix and from each parameter set of the
/// battery, two instances of `spec`'s box type given the same events in the same
/// blocks, one by its steady event body after its values ([`audio_core::Object::process_events`]),
/// the other by its driven event body with the same values at every frame
/// ([`audio_core::BoxInstance::run_driven_events`]), must write the same bits and send the
/// same events, block after block; no send of either may be refused by its outbox (past the
/// box's declarations, among others); what they write must be finite and hold no subnormal;
/// and a box that may play live must make no heap operation.
///
/// The events of a block reach its event inlets at frames drawn in order, with values drawn
/// from -1 to 1, so that a body ignoring them, reading another frame or answering otherwise
/// differs from the other.
///
/// Then with values that move, as the driven laws move them, so that a body reading a frozen
/// value is refused: each block moves one parameter, in turn, from one end of its range
/// to the other at a frame drawn on the grid of `R` frames, after the block's first fine block
/// when the block holds two. The driven event body takes the values frame by frame; the
/// reference is the steady event body run block of `R` frames by block, given the values of
/// each before it, its events re-framed into each and its sends re-framed back, which must
/// write and send the same. A driven event body reading one value for the block differs. The
/// law counts the blocks with an event on each side of the motion, and fails when the box has
/// event inlets and parameters and none came.
///
/// # Errors
///
/// Returns the first broken law, with its precision, rate, parameters and block; an `R` not
/// dividing `N` is refused.
pub fn check_event_laws_at<T64, F64, T32, F32, const N: usize, const R: usize>(
    spec: &Spec,
) -> Result<(), String>
where
    T64: Dispatch<Binary64, N> + 'static,
    F64: Dispatch<Binary64, R> + 'static,
    T32: Dispatch<Binary32, N> + 'static,
    F32: Dispatch<Binary32, R> + 'static,
{
    divides(N, R)?;
    check_precision::<Binary64, T64, F64, N, R>(spec)
        .map_err(|law| format!("in binary64, {law}"))?;
    check_precision::<Binary32, T32, F32, N, R>(spec).map_err(|law| format!("in binary32, {law}"))
}

/// The event laws in the precision `S`.
///
/// # Errors
///
/// As [`check_event_laws_at`].
fn check_precision<
    S: LawSample,
    T: Dispatch<S, N> + 'static,
    F: Dispatch<S, R> + 'static,
    const N: usize,
    const R: usize,
>(
    spec: &Spec,
) -> Result<(), String> {
    let sets = param_sets(spec);
    let mut both_sides = 0_usize;
    let mut heard = 0_usize;
    for (place, rate) in sample_rates().into_iter().enumerate() {
        for (case, start) in sets.iter().enumerate() {
            let mut state = u64::try_from(place.wrapping_mul(sets.len()).wrapping_add(case))
                .unwrap_or(u64::MAX);
            heard = heard.saturating_add(
                check_case::<S, T, N>(spec, rate, &sets, case, &mut state).map_err(|law| {
                    format!("at {} Hz, from {:?}, {law}", rate.hz(), shown(start))
                })?,
            );
        }
        let first = sets.first().ok_or("no parameter set")?;
        check_special::<S, T, N>(spec, rate, first)
            .map_err(|law| format!("at {} Hz, special values, {law}", rate.hz()))?;
        let mut state = u64::try_from(place).unwrap_or(u64::MAX);
        both_sides = both_sides.saturating_add(
            check_moving::<S, T, F, N, R>(spec, rate, &mut state)
                .map_err(|law| format!("at {} Hz, moving, {law}", rate.hz()))?,
        );
    }
    // The values move within a block, among events: a parameter, an event inlet, and a block
    // of two fine blocks or more.
    reached(moves_among_events(spec, (N, R)), both_sides)?;
    not_deaf(!event_inlets(spec).is_empty(), heard)
}

/// Whether a fine block of `fine` frames divides an engine block of `frames`, refused as the
/// laws say it when it does not: a run-time test of the instantiation's constants, so that
/// both ways are taken by the tests whatever the instantiation.
///
/// # Errors
///
/// When it does not divide it.
fn divides(frames: usize, fine: usize) -> Result<(), String> {
    if frames.checked_rem(fine) == Some(0) {
        Ok(())
    } else {
        Err(format!(
            "a fine block of {fine} frames does not divide {frames}"
        ))
    }
}

/// Whether the values of `spec` move within an engine block among events, in engine blocks
/// of `frames` and fine blocks of `fine`: a parameter, an event inlet, and a block of two
/// fine blocks or more.
fn moves_among_events(spec: &Spec, (frames, fine): (usize, usize)) -> bool {
    frames > fine && !spec.params().is_empty() && !event_inlets(spec).is_empty()
}

/// The frame the values move at in a block of `fine` fine blocks of `frames` each, from the
/// draw `draw`: on the grid of the fine blocks, after the first, when the block holds two or
/// more; at its start otherwise.
fn moved_at(draw: u64, (fine, frames): (usize, usize)) -> usize {
    if fine > 1 {
        frames.saturating_mul(1_usize.saturating_add(below(draw, fine.saturating_sub(1))))
    } else {
        0
    }
}

/// Whether an instance took its values (`took`) and its driven body ran (`ran`).
const fn took_and_ran(took: bool, ran: bool) -> bool {
    took && ran
}

/// Whether a block given events wrote or sent otherwise than given none: `given` and `silent`,
/// each what it wrote, by its bits, and what it sent.
fn changed(given: (&[u64], &[Kept]), silent: (&[u64], &[Kept])) -> bool {
    given.0 != silent.0 || given.1 != silent.1
}

/// The law that a box hears its events: one with an event inlet (`listens`) writes or sends
/// otherwise, given its events, than given none, in at least one block of the battery
/// (`heard` of them), so that events reaching it are not lost silently.
///
/// # Errors
///
/// When none did.
fn not_deaf(listens: bool, heard: usize) -> Result<(), String> {
    if listens && heard == 0 {
        Err(String::from(
            "the event bodies ignore their events: given them, they write and send as given none",
        ))
    } else {
        Ok(())
    }
}

/// The moving case's control: when the values move within a block (`moves`), at least one
/// block had an event on each side of its motion (`both_sides` of them), so that the case
/// cannot pass by never reaching its regime.
///
/// # Errors
///
/// When none did.
fn reached(moves: bool, both_sides: usize) -> Result<(), String> {
    if moves && both_sides == 0 {
        Err(String::from(
            "the moving values met no block with an event on each side of their motion",
        ))
    } else {
        Ok(())
    }
}

/// The special-values pass at `rate`, from `values`: each value of
/// [`audio_battery::matrix::SPECIAL_INPUTS_BINARY64`] (signed zeros, the smallest subnormals
/// and normals, full scale) given once as an event, spread over a block and over the event
/// inlets, which both bodies must write and send alike by their bits. An event's value reaches
/// an event inlet raw, neither flushed nor clamped (`spec/engine-design.md`, decision 4), so a
/// body that changes a zero's sign or flushes a subnormal it echoes differs from the other.
///
/// # Errors
///
/// As [`check_event_laws_at`].
fn check_special<S: LawSample, T: Dispatch<S, N> + 'static, const N: usize>(
    spec: &Spec,
    rate: SampleRate,
    values: &ParamValues,
) -> Result<(), String> {
    let inlets = event_inlets(spec);
    if inlets.is_empty() {
        return Ok(());
    }
    let specials = audio_battery::matrix::SPECIAL_INPUTS_BINARY64;
    let count = specials.len();
    let arrivals: Vec<Arrival> = specials
        .iter()
        .enumerate()
        .filter_map(|(place, &value)| {
            let frame = place.saturating_mul(N).checked_div(count)?;
            let inlet = *inlets.get(place.checked_rem(inlets.len())?)?;
            Some(Arrival::at(narrow(frame), inlet, Binary64::from_raw(value)))
        })
        .collect();
    let mut steady = built::<S, T, N>(rate, values)?;
    let mut driven = built::<S, T, N>(rate, values)?;
    let input: Vec<Block<S, N>> = (0..spec.signal_inlets()).map(|_| [S::ZERO; N]).collect();
    let driving = constant::<N>(values);
    let mut sides = [
        Side::for_block(spec, &arrivals),
        Side::for_block(spec, &arrivals),
    ];
    let [by_steady, by_driven] = &mut sides;
    took(steady.receive(values), None)?;
    let steady_body = |outputs: &mut [Block<S, N>], outbox: &mut Outbox<'_, N>| {
        steady.process_events(&input, outputs, &arrivals, outbox);
    };
    by_steady.run(spec, &arrivals, steady_body)?;
    let driven_body = |outputs: &mut [Block<S, N>], outbox: &mut Outbox<'_, N>| {
        driven.run_driven_events(&input, outputs, &driving, &arrivals, outbox)
    };
    let ran = by_driven.run(spec, &arrivals, driven_body)?;
    took(ran, None)?;
    compare(&sides)
}

/// The values of `spec`'s box type with its parameter `param` at one end of its range, the
/// upper one when `upper`, the others at their defaults: values every range accepts, taken
/// as [`ParamValues::within`] takes them, with no refusal to handle.
fn at_end(spec: &Spec, param: usize, upper: bool) -> ParamValues {
    let mut index = 0_usize;
    ParamValues::within(spec, |range| {
        let value = match (index == param, upper) {
            (true, true) => range.maximum(),
            (true, false) => range.minimum(),
            (false, _) => range.default_value(),
        };
        index = index.saturating_add(1);
        value
    })
}

/// The moving case at `rate`, [`BLOCKS`] blocks; how many had an event on each side of their
/// motion.
///
/// # Errors
///
/// As [`check_event_laws_at`].
fn check_moving<
    S: LawSample,
    T: Dispatch<S, N> + 'static,
    F: Dispatch<S, R> + 'static,
    const N: usize,
    const R: usize,
>(
    spec: &Spec,
    rate: SampleRate,
    state: &mut u64,
) -> Result<usize, String> {
    let count = spec.params().len();
    if count == 0 {
        return Ok(0);
    }
    let fine = N.checked_div(R).unwrap_or(1).max(1);
    let first = at_end(spec, 0, false);
    let mut driven = built::<S, T, N>(rate, &first)?;
    let mut steady = built::<S, F, R>(rate, &first)?;
    let inlets = event_inlets(spec);
    let mut before = first;
    let mut both_sides = 0_usize;
    for block in 0..BLOCKS {
        let param = block.checked_rem(count).unwrap_or(0);
        let after = at_end(spec, param, block.is_multiple_of(2));
        // On the grid of `R`, after the first fine block when the block holds two.
        let moved = moved_at(splitmix64(state), (fine, R));
        let arrivals = arrivals::<N>(&inlets, state);
        let input = input::<S, N>(spec.signal_inlets(), state);
        if straddles(
            arrivals.iter().map(|arrival| arrival.offset()),
            narrow(moved),
        ) {
            both_sides = both_sides.saturating_add(1);
        }
        let at = format!(
            "block {block}, moving parameter {param} at frame {moved}, from {:?} to {:?}",
            shown(&before),
            shown(&after)
        );
        let driving = moving::<N>((&before, &after), moved);
        let mut by_driven = Side::<S, N>::for_block(spec, &arrivals);
        let driven_body = |outputs: &mut [Block<S, N>], outbox: &mut Outbox<'_, N>| {
            driven.run_driven_events(&input, outputs, &driving, &arrivals, outbox)
        };
        let ran = by_driven.run(spec, &arrivals, driven_body)?;
        took(ran, Some(&at))?;
        let by_steady = fine_steady::<S, F, N, R>(
            spec,
            &mut steady,
            (&input, &arrivals),
            (&before, &after, moved),
        )
        .map_err(placed(&at))?;
        compare(&[by_steady, by_driven]).map_err(placed(&at))?;
        before = after;
    }
    Ok(both_sides)
}

/// Whether events arrive on each side of the frame `moved`: one at an offset before it and one
/// at it or after, the regime the moving case's control counts (`reached`).
fn straddles<I: Iterator<Item = u32> + Clone>(offsets: I, moved: u32) -> bool {
    offsets.clone().any(|offset| offset < moved)
        && offsets.into_iter().any(|offset| offset >= moved)
}

/// `before` at the frames of a block of `N` before `moved`, `after` from it, as the driven
/// body takes them: values of the box type, taken as [`DrivenValues::within`] takes them,
/// with no refusal to handle.
fn moving<const N: usize>(
    (before, after): (&ParamValues, &ParamValues),
    moved: usize,
) -> DrivenValues<N> {
    let (from, to) = (before.params(), after.params());
    DrivenValues::within(before.spec(), |place, _, frame| {
        let values = if frame < moved { &from } else { &to };
        values.get(place).map_or(f64::NAN, |value| value.raw())
    })
}

/// The reference of the moving case: `steady` run by its steady event body, block of `R`
/// frames by block, given `before` for those before `moved` and `after` from it, each block
/// given its part of `input` and of `arrivals`, re-framed to it; what it wrote and sent,
/// re-framed back into the block of `N`.
///
/// # Errors
///
/// The instance refusing its own values, or the outbox refusing a fine block's arrivals.
fn fine_steady<S: LawSample, F: Dispatch<S, R>, const N: usize, const R: usize>(
    spec: &Spec,
    steady: &mut F,
    (input, arrivals): (&[Block<S, N>], &[Arrival]),
    (before, after, moved): (&ParamValues, &ParamValues, usize),
) -> Result<Side<S, N>, String> {
    let mut whole = Side::<S, N>::for_block(spec, arrivals);
    let mut base = 0_usize;
    for start in (0..N).step_by(R.max(1)) {
        let values = if start < moved { before } else { after };
        took(steady.receive(values), None)?;
        let end = start.saturating_add(R);
        let part: Vec<Arrival> = arrivals
            .iter()
            .filter(|arrival| (start..end).contains(&widen(arrival.offset())))
            .map(|arrival| {
                Arrival::at(
                    arrival.offset().saturating_sub(narrow(start)),
                    arrival.inlet(),
                    arrival.value(),
                )
            })
            .collect();
        let fine_input: Vec<Block<S, R>> = input
            .iter()
            .map(|block| {
                core::array::from_fn(|frame| {
                    block
                        .get(start.saturating_add(frame))
                        .copied()
                        .unwrap_or(S::ZERO)
                })
            })
            .collect();
        let mut side = Side::<S, R>::for_block(spec, &part);
        let body = |outputs: &mut [Block<S, R>], outbox: &mut Outbox<'_, R>| {
            steady.process_events(&fine_input, outputs, &part, outbox);
        };
        side.run(spec, &part, body)?;
        for (block, fine) in whole.outputs.iter_mut().zip(&side.outputs) {
            for (place, sample) in block.iter_mut().skip(start).zip(fine) {
                *place = *sample;
            }
        }
        whole
            .sent
            .extend(side.sent.iter().map(|&(offset, outlet, bits, cause)| {
                // A cause's place among the block's arrivals: its place among its fine
                // block's, after the earlier fine blocks'.
                let cause = if let Cause::Received(index) = cause {
                    Cause::Received(index.saturating_add(narrow(base)))
                } else {
                    cause
                };
                (offset.saturating_add(narrow(start)), outlet, bits, cause)
            }));
        whole.refused = whole.refused.or(side.refused);
        base = base.saturating_add(part.len());
    }
    Ok(whole)
}

/// One case: [`BLOCKS`] blocks, each of the parameter set after the last's, from set `case`;
/// how many blocks the box wrote or sent otherwise given its events than given none.
///
/// # Errors
///
/// As [`check_event_laws_at`].
fn check_case<S: LawSample, T: Dispatch<S, N> + 'static, const N: usize>(
    spec: &Spec,
    rate: SampleRate,
    sets: &[ParamValues],
    case: usize,
    state: &mut u64,
) -> Result<usize, String> {
    let first = sets.get(case).ok_or("no parameter set")?;
    let mut steady = built::<S, T, N>(rate, first)?;
    let mut driven = built::<S, T, N>(rate, first)?;
    let mut quiet = built::<S, T, N>(rate, first)?;
    let mut heard = 0_usize;
    let inlets = event_inlets(spec);
    for block in 0..BLOCKS {
        let values = sets
            .get(
                case.wrapping_add(block)
                    .checked_rem(sets.len())
                    .unwrap_or(0),
            )
            .ok_or("no parameter set")?;
        let arrivals = arrivals::<N>(&inlets, state);
        let input = input::<S, N>(spec.signal_inlets(), state);
        let driving = constant::<N>(values);
        let mut sides = [
            Side::for_block(spec, &arrivals),
            Side::for_block(spec, &arrivals),
        ];
        let [by_steady, by_driven] = &mut sides;
        let measured = || {
            let took = steady.receive(values);
            let by_steady = by_steady.run(spec, &arrivals, |outputs, outbox| {
                steady.process_events(&input, outputs, &arrivals, outbox);
            });
            let ran = by_driven.run(spec, &arrivals, |outputs, outbox| {
                driven.run_driven_events(&input, outputs, &driving, &arrivals, outbox)
            });
            by_steady.and(ran).map(|ran| took_and_ran(took, ran))
        };
        let (took, operations) = heap_operations_during(measured)?;
        let took = took?;
        let at = format!("block {block}, with {:?}", shown(values));
        self::took(took, Some(&at))?;
        check_heap(operations, spec.mode()).map_err(placed(&at))?;
        compare(&sides).map_err(placed(&at))?;
        // The same block given no event: what the events changed.
        let mut silent = Side::<S, N>::for_block(spec, &[]);
        self::took(quiet.receive(values), Some(&at))?;
        let silent_body = |outputs: &mut [Block<S, N>], outbox: &mut Outbox<'_, N>| {
            quiet.process_events(&input, outputs, &[], outbox);
        };
        silent.run(spec, &[], silent_body)?;
        let [given, _] = &sides;
        if changed(
            (&written(given), &given.sent),
            (&written(&silent), &silent.sent),
        ) {
            heard = heard.saturating_add(1);
        }
    }
    Ok(heard)
}

/// What `side` wrote, by its bits.
fn written<S: LawSample, const N: usize>(side: &Side<S, N>) -> Vec<u64> {
    side.outputs
        .iter()
        .flatten()
        .map(|sample| sample.bits())
        .collect()
}

/// The event inlets of `spec` an event can reach, in order: those a `u16` numbers, as every
/// event does.
fn event_inlets(spec: &Spec) -> Vec<u16> {
    spec.inlets()
        .iter()
        .enumerate()
        .filter(|(_, port)| port.kind == PortKind::Event)
        .filter_map(|(inlet, _)| u16::try_from(inlet).ok())
        .collect()
}

/// Up to [`MOST_ARRIVALS`] events on `inlets`, at frames of a block of `N` drawn in order,
/// with values from -1 to 1; none when there is no event inlet.
fn arrivals<const N: usize>(inlets: &[u16], state: &mut u64) -> Vec<Arrival> {
    let count = splitmix64(state)
        .checked_rem(MOST_ARRIVALS.saturating_add(1))
        .unwrap_or(0);
    let mut arrivals: Vec<Arrival> = (0..count)
        .filter_map(|_| {
            let frame = below(splitmix64(state), N);
            let inlet = *inlets.get(below(splitmix64(state), inlets.len()))?;
            Some(Arrival::at(narrow(frame), inlet, drawn(state)))
        })
        .collect();
    arrivals.sort_by_key(|arrival| arrival.offset());
    arrivals
}

/// The draw `draw` reduced below `bound`, 0 for a bound of 0: reduced in `u64` before it is a
/// `usize`, so that it is the same at every pointer width.
fn below(draw: u64, bound: usize) -> usize {
    u64::try_from(bound)
        .ok()
        .and_then(|bound| draw.checked_rem(bound))
        .and_then(|reduced| usize::try_from(reduced).ok())
        .unwrap_or(0)
}

/// A value from -1 to 1, drawn from `state` on a grid of 2^-31.
fn drawn(state: &mut u64) -> Binary64 {
    let [first, second, third, fourth, ..] = splitmix64(state).to_be_bytes();
    let signed = i32::from_be_bytes([first, second, third, fourth]);
    Binary64::from_raw(f64::from(signed) / 2_147_483_648.0_f64)
}

/// One block per inlet of samples from -1 to 1.
fn input<S: Sample, const N: usize>(inlets: usize, state: &mut u64) -> Vec<Block<S, N>> {
    (0..inlets)
        .map(|_| core::array::from_fn(|_| S::from_binary64(drawn(state))))
        .collect()
}

/// `values` at every frame of a block, as the driven body takes them: values of the box
/// type, taken as [`DrivenValues::within`] takes them, with no refusal to handle.
fn constant<const N: usize>(values: &ParamValues) -> DrivenValues<N> {
    let params = values.params();
    DrivenValues::within(values.spec(), |place, _, _| {
        params.get(place).map_or(f64::NAN, |value| value.raw())
    })
}

/// An instance of `T` at `rate`, of `values`, in engine blocks of `N` frames.
///
/// # Errors
///
/// [`unbuilt`]'s refusal when `T` creates none: one refusal for every place the laws create
/// an instance, proven once whatever the instance type.
fn built<S: Sample, T: Dispatch<S, N>, const N: usize>(
    rate: SampleRate,
    values: &ParamValues,
) -> Result<T, String> {
    T::create(rate, values).ok_or_else(|| unbuilt(N))
}

/// Whether an instance took the values it was given (`took`), refused with `at`, the place it
/// refused them at, when there is one: the one refusal of every place the laws give an
/// instance its values, proven once whatever the instance type.
///
/// # Errors
///
/// When it did not take them.
fn took(took: bool, at: Option<&str>) -> Result<(), String> {
    match (took, at) {
        (true, _) => Ok(()),
        (false, Some(at)) => Err(format!("the instance refused its own values, {at}")),
        (false, None) => Err(String::from("the instance refused its own values")),
    }
}

/// A law broken at `at`, said with its place.
fn placed(at: &str) -> impl Fn(String) -> String + '_ {
    move |law| format!("{law}, {at}")
}

/// A send a body kept, as (frame, outlet, value bits, cause).
type Kept = (u32, u16, u64, Cause);

/// What one body wrote and sent in a block.
struct Side<S: Sample, const N: usize> {
    /// Its outputs, set to a NaN before it, which a sample left unwritten keeps.
    outputs: Vec<Block<S, N>>,
    /// The room of its sends, as the plan sizes it from the box's declarations.
    room: Vec<Sent>,
    /// The counts of its answers, one per arrival.
    counts: Vec<u16>,
    /// The sends it kept, as (frame, outlet, value bits, cause).
    sent: Vec<Kept>,
    /// Its first refused send.
    refused: Option<audio_core::Breach>,
}

impl<S: LawSample, const N: usize> Side<S, N> {
    /// A side for `spec`'s box type given `arrivals`, its buffers made before the render.
    fn for_block(spec: &Spec, arrivals: &[Arrival]) -> Self {
        let declared = Declared::of(spec);
        let answers = usize::from(declared.per_event).saturating_mul(arrivals.len());
        let own = usize::from(declared.per_frame).saturating_mul(N);
        Self {
            outputs: vec![[entry::<S>(); N]; spec.signal_outlets()],
            room: vec![Sent::UNWRITTEN; answers.saturating_add(own)],
            counts: vec![0; arrivals.len()],
            sent: Vec::with_capacity(answers.saturating_add(own)),
            refused: None,
        }
    }

    /// Runs `body` with this side's outputs and outbox; what it answers. What the box sent is
    /// read from the ledger this side lent, never from the outbox its body may replace.
    ///
    /// # Errors
    ///
    /// The outbox's refusal, in words, when `arrivals` are more than this side was made for.
    fn run<R>(
        &mut self,
        spec: &Spec,
        arrivals: &[Arrival],
        body: impl FnOnce(&mut [Block<S, N>], &mut Outbox<'_, N>) -> R,
    ) -> Result<R, String> {
        let mut ledger = Ledger::default();
        let mut outbox = lent(
            spec,
            arrivals,
            (&mut self.room, &mut self.counts),
            &mut ledger,
        )?;
        let answer = body(&mut self.outputs, &mut outbox);
        self.sent.extend(
            self.room
                .iter()
                .take(ledger.kept())
                .map(|sent| (sent.offset, sent.outlet, sent.value.bits(), sent.cause)),
        );
        self.refused = ledger.refused();
        Ok(answer)
    }
}

/// The outbox a side lends a body of `spec`'s box type given `arrivals`, writing into `room`
/// and `counts`, what its sends leave in `ledger`: generic over the engine block alone, so that
/// its refusal is proven once for every body a side runs.
///
/// # Errors
///
/// The outbox's refusal, in words, when `counts` holds fewer than one per arrival.
fn lent<'side, const N: usize>(
    spec: &'side Spec,
    arrivals: &'side [Arrival],
    (room, counts): (&'side mut [Sent], &'side mut [u16]),
    ledger: &'side mut Ledger,
) -> Result<Outbox<'side, N>, String> {
    Outbox::given(
        spec.outlets(),
        Declared::of(spec),
        arrivals,
        room,
        counts,
        ledger,
    )
    .map_err(|refused| format!("the law's outbox: {refused}"))
}

/// Checks that both sides wrote lawful samples, the same bits, and sent the same.
///
/// # Errors
///
/// The first difference, or the first unlawful sample.
fn compare<S: LawSample, const N: usize>(sides: &[Side<S, N>; 2]) -> Result<(), String> {
    let [steady, driven] = sides;
    for (side, name) in [(steady, "steady"), (driven, "driven")] {
        if let Some((index, sample, _)) = unlawful(&side.outputs) {
            return Err(format!(
                "the {name} event body writes {:#018x} at sample {index}: unwritten, not finite \
                 or subnormal",
                sample.bits()
            ));
        }
        if let Some(refused) = side.refused {
            return Err(format!(
                "the {name} event body's send was refused: {refused}"
            ));
        }
    }
    let (left, right) = (written(steady), written(driven));
    if let Some(index) = left
        .iter()
        .zip(&right)
        .position(|(one, other)| one != other)
    {
        return Err(format!(
            "the event bodies write other bits at sample {index}: {:#018x} steady, {:#018x} driven",
            left.get(index).copied().unwrap_or(0),
            right.get(index).copied().unwrap_or(0)
        ));
    }
    if steady.sent != driven.sent {
        return Err(format!(
            "the event bodies send otherwise: {:?} steady, {:?} driven",
            steady.sent, driven.sent
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "event_laws_tests.rs"]
mod tests;

/// `count` as an event's frame or place, a `u32`: past its range, its largest value, which a
/// law's blocks and arrivals never reach.
fn narrow(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// An event's frame or place `count` as an index.
fn widen(count: u32) -> usize {
    usize::try_from(count).unwrap_or(usize::MAX)
}
