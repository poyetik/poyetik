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

/** Shown as the peak of a signal whose every sample is zero: no level in decibels. */
export const SILENT_PEAK = "-∞ dBFS";

/**
 * The peak level of the signal, in decibels relative to full scale (a sample of 1), to a
 * tenth of a decibel, ties up; {@link SILENT_PEAK} when every sample is zero. A level that
 * rounds to zero is shown "0.0", never "-0.0".
 */
export function formatPeak(signal: Signal | undefined): string {
  if (signal === undefined || signal.samples.length === 0) {
    return NONE;
  }
  const level = peak(signal.samples);
  if (level === 0) {
    return SILENT_PEAK;
  }
  // Rounded to the nearest tenth, ties up; a level just under full scale rounds to -0,
  // which `toFixed` writes without its sign.
  return `${(Math.round(20 * Math.log10(level) * 10) / 10).toFixed(1)} dBFS`;
}

/** The sample rate of the signal. */
export function formatRate(signal: Signal | undefined): string {
  return signal === undefined ? NONE : `${String(signal.rate)} Hz`;
}
