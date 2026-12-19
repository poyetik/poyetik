// The fades of the output stage's gain, as the player schedules them on the audio clock. No
// function here reads anything outside its parameters, so that the end-to-end test runs
// these very functions in each browser (their source given to a blank page) on an
// OfflineAudioContext, and measures that the gain never steps.

/**
 * A fade in of the output stage's gain, as the session scheduled it on the audio clock: from
 * silence at time `start` to `level` at time `end` (seconds of the context's clock), linear,
 * then `level` held.
 */
export interface Rise {
  /** When the fade in starts, from silence. */
  readonly start: number;
  /** When it reaches `level`: `start` or later. */
  readonly end: number;
  /** The level it reaches, then holds. */
  readonly level: number;
}

/** The gain of a new session, or of one silenced: silent, from the start of its clock. */
export const SILENT: Rise = { start: 0, end: 0, level: 0 };

/**
 * Fades `gain` in as `rise` says: linearly from silence at `rise.start` (a time the clock
 * has reached) to `rise.level` at `rise.end`, cancelling what was scheduled from
 * `rise.start` on.
 */
export function riseOn(gain: AudioParam, rise: Rise): void {
  gain.cancelScheduledValues(rise.start);
  gain.setValueAtTime(0, rise.start);
  gain.linearRampToValueAtTime(rise.level, rise.end);
}

/**
 * Fades `gain` out, linearly from `from` (its level at `start`, a time the clock has
 * reached, {@link levelAt}) to silence at `end`, cancelling what was scheduled from `start`
 * on.
 */
export function fallOn(gain: AudioParam, start: number, from: number, end: number): void {
  gain.cancelScheduledValues(start);
  gain.setValueAtTime(from, start);
  gain.linearRampToValueAtTime(0, end);
}

/** The level `rise` schedules at `time`, a time the clock reached since `rise.start`. */
export function levelAt(rise: Rise, time: number): number {
  return time >= rise.end ? rise.level : rise.level * ((time - rise.start) / (rise.end - rise.start));
}
