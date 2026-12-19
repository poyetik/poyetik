/** Measurements shown as text: readable by people, end-to-end tests and Claude in Chrome. */

import { frequency, peak } from "./scope.ts";
import type { Signal } from "./player.ts";

/** Shown when there is nothing to measure. */
export const NONE = "—";

/**
 * The frequency of the signal, to a tenth of a hertz: within 0.1 Hz of the truth in the
 * domain of `frequency` (its estimate is within 0.05 Hz, and the rounding adds at most
 * 0.05 Hz); "—" outside that domain.
 */
export function formatFrequency(signal: Signal | undefined): string {
  const value = signal === undefined ? undefined : frequency(signal.samples, signal.rate);
  return value === undefined ? NONE : `${value.toFixed(1)} Hz`;
}

/** Shown for a value that is no number (a sample or a rate), never written as one. */
export const NOT_A_NUMBER = "not a number";

/** Shown as the peak of a signal with an infinite sample. */
export const INFINITE_PEAK = "+∞ dBFS";

/** Shown as the peak of a signal whose every sample is zero: no level in decibels. */
export const SILENT_PEAK = "-∞ dBFS";

/**
 * The peak level of the signal, in decibels relative to full scale (a sample of 1), to a
 * tenth of a decibel; {@link SILENT_PEAK} when every sample is zero, {@link INFINITE_PEAK}
 * when one is infinite, {@link NOT_A_NUMBER} when one is no number. A level that rounds to
 * zero is shown "0.0", never "-0.0". The tenths ({@link peakTenths}) are rounded once, after
 * the roundings of `Math.log10` and of two products, so a level within a few units in the last
 * place of a tie could show either tenth, and another engine's `Math.log10`, which ECMAScript
 * does not require to be correctly rounded, could differ there; no binary32 level of the
 * 513 around each tie from -60 to 0 dB reaches an exact tie, each showing the tenth of its side
 * (held by `readout.test.ts`; the other levels are not searched).
 */
export function formatPeak(signal: Signal | undefined): string {
  if (signal === undefined || signal.samples.length === 0) {
    return NONE;
  }
  const level = peak(signal.samples);
  if (Number.isNaN(level)) {
    return NOT_A_NUMBER;
  }
  if (level === 0) {
    return SILENT_PEAK;
  }
  if (level === Number.POSITIVE_INFINITY) {
    return INFINITE_PEAK;
  }
  // Rounded to the nearest tenth; a level just under full scale rounds to -0, which
  // `toFixed` writes without its sign.
  return `${(Math.round(peakTenths(level)) / 10).toFixed(1)} dBFS`;
}

/**
 * The tenths of a decibel of a positive `level` relative to full scale, unrounded, as
 * {@link formatPeak} rounds them: `20 * Math.log10(level)`, then times 10, in that order.
 */
export function peakTenths(level: number): number {
  return 20 * Math.log10(level) * 10;
}

/** How an infinite rate is written. */
const INFINITE_RATES: ReadonlyMap<number, string> = new Map([
  [Number.POSITIVE_INFINITY, "∞"],
  [Number.NEGATIVE_INFINITY, "-∞"],
]);

/** The sample rate of the signal: {@link NOT_A_NUMBER} when it is no number, "∞" for an infinite one. */
export function formatRate(signal: Signal | undefined): string {
  if (signal === undefined) {
    return NONE;
  }
  const { rate } = signal;
  if (Number.isNaN(rate)) {
    return NOT_A_NUMBER;
  }
  const infinite = INFINITE_RATES.get(rate);
  return `${infinite ?? String(rate)} Hz`;
}
