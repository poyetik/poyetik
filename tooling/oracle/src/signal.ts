/** What a channel of a WAV file contains, measured against its mathematical definition. */

import type { RenderFormat } from "./format.ts";
import type { Wav } from "./wav.ts";

/** The most cables a sine may be summed from ({@link Cables}): the additions' bound, a majorant of every order, grows with the square of their count. */
export const MAX_CABLES = 64;

/** The brand of {@link Cables}, a type only: no value holds it. */
declare const CABLES: unique symbol;

/**
 * How many full-scale sines of one frequency and phase the engine sums into a channel, one
 * per cable: a whole number from 2 to {@link MAX_CABLES}, obtained only through
 * {@link isCables} or {@link cablesOf}, so that no bound is taken for a count outside it.
 */
export type Cables = number & { readonly [CABLES]: true };

/** Whether `value` is a count of {@link Cables}: a whole number from 2 to {@link MAX_CABLES}. */
export function isCables(value: unknown): value is Cables {
  // Whole by `% 1`, not `Number.isInteger`, which refuses a string by itself: the type's test
  // alone then keeps "4" out, which `>=`, `<=` and `%` read as 4.
  return typeof value === "number" && value >= 2 && value <= MAX_CABLES && value % 1 === 0;
}

/**
 * `count` as {@link Cables}.
 * @throws {RangeError} When `count` is not a whole number from 2 to {@link MAX_CABLES}.
 */
export function cablesOf(count: number): Cables {
  if (!isCables(count)) {
    throw new RangeError(`a sine is summed from a whole number of cables from 2 to ${String(MAX_CABLES)}: got ${String(count)}`);
  }
  return count;
}

/** A sine wave of one oscillator: `amplitude × sin(2π × frequency × t + phase)`. */
export interface SingleSine {
  /** In hertz. */
  readonly frequency: number;
  /** Peak value, in sample units (1 is full scale). */
  readonly amplitude: number;
  /** In radians, at the first sample. */
  readonly phase: number;
  /** None: a single sine is not summed. */
  readonly cables?: never;
}

/**
 * A sine summed from `cables` full-scale sines of one frequency and phase, one per cable:
 * its amplitude is their count ({@link amplitudeOf}), never given beside it, and its error
 * the sum's ({@link summedSineErrorBound}).
 */
export interface SummedSine {
  /** In hertz. */
  readonly frequency: number;
  /** In radians, at the first sample. */
  readonly phase: number;
  /** How many full-scale sines the engine sums into it. */
  readonly cables: Cables;
  /** None: derived from `cables`. */
  readonly amplitude?: never;
}

/** A sine wave: one oscillator's, or a sum of full-scale ones from cables. */
export type Sine = SingleSine | SummedSine;

/** What a sine's level and its error bound read: its amplitude, or the cables it is summed from. */
export type SineLevel = Pick<SingleSine, "amplitude" | "cables"> | Pick<SummedSine, "amplitude" | "cables">;

/** The peak value of `sine`, in sample units: its amplitude, or its cables' count. */
export function amplitudeOf(sine: SineLevel): number {
  if (sine.cables !== undefined) {
    return sine.cables;
  }
  return sine.amplitude;
}

/** The samples of one channel, as numbers (binary32 samples exactly, as binary64 ones). */
export function channel(wav: Wav, index: number): number[] {
  const view = new DataView(wav.data.buffer, wav.data.byteOffset, wav.data.byteLength);
  const at = (frame: number): number => frame * wav.channels + index;
  return Array.from({ length: wav.frames }, (_empty, frame) => (wav.bits === 64 ? view.getFloat64(at(frame) * 8, true) : view.getFloat32(at(frame) * 4, true)));
}

/**
 * The ideal value of `sine` at sample `index`, in double precision.
 *
 * The phase is reduced exactly before the sine: `(frequency × index) mod rate`. Both
 * operations are exact in binary64 when the frequency is a binary32 value (24
 * significant bits, as parameters are) and `index` is below 2^29 (see
 * {@link MAX_EXACT_FRAMES}): the reference loses no precision however long the case.
 */
export function ideal(sine: Sine, rate: number, index: number): number {
  return amplitudeOf(sine) * Math.sin((2 * Math.PI * ((sine.frequency * index) % rate)) / rate + sine.phase);
}

/**
 * The longest case whose reference is exact: a frequency (binary32, 24 significant bits)
 * times an index below 2^29 (29 bits) fits the 53 significant bits of binary64, so the
 * product is exact. Its size is never the limit: one bit more of index makes products
 * round, while they stay far below 2^53.
 */
export const MAX_EXACT_FRAMES = 2 ** 29;

/**
 * The largest distance between `samples` and the ideal `sine` computed in double
 * precision; infinite when a sample is not finite.
 */
export function sineError(samples: readonly number[], rate: number, sine: Sine): number {
  return samples.reduce((worst, sample, index) => {
    return Math.max(worst, Number.isFinite(sample) ? Math.abs(sample - ideal(sine, rate, index)) : Number.POSITIVE_INFINITY);
  }, 0);
}

/**
 * The accumulation and evaluation term of a sine over `frames` frames, relative to its
 * amplitude, which every sine bound shares: the phase accumulated in binary64,
 * `2π·N·2^-52`, and the evaluation of the sine, `2^-48` ({@link sineErrorBound}'s derivation).
 */
function accumulationTerm(frames: number): number {
  return 2 * Math.PI * frames * 2 ** -52 + 2 ** -48;
}

/**
 * The evaluation of a sine box's sine in binary32, relative to its amplitude, which every
 * sine bound shares: the angle in binary32, `2^-22`, the rounding of `sinf`'s result,
 * `2^-25`, and `sinf` itself, `2^-33` ({@link sineErrorBound}'s derivation); three powers of
 * two within 11 bits, so their sum is exact in any order.
 */
const BINARY32_EVALUATION = 2 ** -22 + 2 ** -25 + 2 ** -33;

/**
 * The largest distance a correct sine box may have from the ideal sine, over `frames`
 * samples of a render of `format`: what the engine promises for every sine it produces
 * (`spec/measurements.md`, "Thresholds of `osc~`", and the `sine_error_bounds` of
 * `spec/measurement-vectors.json`). Derived, term by term, for an amplitude a, with
 * e = ⌈log2 |a|⌉:
 *
 * - computing and giving the sine, by format:
 *   - binary64: the sine computed in binary64, half an ulp below |a|'s power of two,
 *     2^(e − 54); values below 2^-1022 in magnitude are flushed to zero, an error up to
 *     2^-1022, which the exponent's floor of −968 keeps;
 *   - binary64 given as binary32: the binary64 sine rounded to binary32, half an ulp,
 *     2^(e − 25); a value that rounds below 2^-126 in magnitude is a binary32 subnormal,
 *     which delivery flushes to zero (`spec/engine-design.md`, decision 11), an error below
 *     2^-126, which the exponent's floor of −101 keeps;
 *   - binary32: the angle 2π · phase, below 8, rounded to binary32 within 2^-22, which moves
 *     the sine by as much; `sinf` within 2^-33 of the sine of that angle before its result
 *     is rounded to binary32, half an ulp of the sine, 2^-25; these scale with |a|; then a
 *     gain of |a| rounds the product to binary32 again, half an ulp, 2^(e − 25), a gain
 *     exact in binary32 (`parseExpectations` refuses any other amplitude: a gain that itself
 *     rounds to binary32 adds 2^(e − 25) more, for the first box with such a gain to derive
 *     and add); values below 2^-126 in magnitude are flushed to zero, an error up to
 *     2^-126, which the exponent's floor of −101 keeps;
 * - phase accumulation in binary64, in every format, at c = frequency / rate cycles per
 *   sample: the increment is c rounded, less its whole cycles (an exact subtraction), and
 *   the phase below one cycle adds it once per sample. By regime of c:
 *   - below 1: c rounds by at most 2^-54 (half an ulp below 1), and each addition, of a
 *     sum below 2, by at most 2^-53;
 *   - from 1 to 4: c rounds by at most half its ulp, 2^-52 from 2 on, but the increment
 *     and every phase are then multiples of that ulp, which sums below 2 hold exactly:
 *     the additions are exact;
 *   so at most 2^-52 cycle per sample, 2π · frames · 2^-52 radians, times |a|. From 4
 *   cycles on, c rounds by up to 2^-51 and this term no longer holds: `parseExpectations`
 *   requires a frequency in [0, 4 × rate);
 * - evaluation of the sine and of this reference, which `parseExpectations` keeps below 4π
 *   (a reduced phase plus a start phase in [0, 2π)), term by term for |a| = 1 (each scales
 *   with |a|; a change of an angle moves the sine by at most as much):
 *   - this reference: 2π rounded to binary64, 2.449e-16 times a phase fraction below 1; the
 *     product by the reduced phase, within 2^-53 of a value below 2π · rate, so 2^-53 · 2π
 *     (6.98e-16) once divided by the rate; the division, half an ulp below 8, 2^-51
 *     (4.44e-16); the start phase added, half an ulp below 16, 2^-50 (8.88e-16);
 *     `Math.sin`, within an ulp below 1 (V8's port of fdlibm), 2^-53 (1.11e-16); the gain,
 *     half an ulp relative, 2^-53 (1.11e-16): 2.497e-15 in all;
 *   - the box: 2π rounded to binary64 (2.449e-16, times a phase below 1) and the product by
 *     the phase, half an ulp below 8, 2^-51; then, binary64: the sine beyond the half ulp
 *     already counted, 2^-54 (5.55e-17); given as binary32: a whole ulp of the binary64
 *     sine, 2^-53, since only the rounding to binary32 is counted above; binary32: nothing
 *     more, the rounding of the angle and `sinf` being counted above;
 *   so 3.24e-15 in binary64, 3.30e-15 given as binary32 and 3.19e-15 in binary32, within
 *   |a| · 2^-48 (3.55e-15) by at least 7 % (`signal.test.ts` sums them). A start phase up
 *   to 4π, or any term doubled, would break it.
 *
 * Its preconditions, each held where the input is read: a start phase in [0, 2π) (`phase`
 * in `inputs.ts`), a frequency in [0, 4 × rate) and a duration up to
 * {@link MAX_EXACT_FRAMES} (`parseExpectations`), and an amplitude exact in binary32 for a
 * binary32 render (above); and a box that starts at phase 0, as every sine box does
 * (`Osc` in `crates/audio-boxes/src/osc.rs`): the box's terms count no start phase of its
 * own, so a box that takes one adds that phase's rounding, for the first such box to
 * derive and add. `signal.test.ts` holds the reference's terms at the largest argument
 * of an integer frequency, a start phase and a reduced phase both just below 2π, against
 * the sine computed in double-double and pinned to values computed apart.
 *
 * Given as binary32, a box computing its phase in binary32 exceeds it (measured over one
 * second at 48 kHz). So does a gain error of 5e-7, over cases up to about 3e8 frames (1.7
 * hours at 48 kHz): the accumulation term grows with the case, and the bound reaches 5e-7
 * at about 3.37e8 frames, 7.8e-7 at {@link MAX_EXACT_FRAMES}.
 */
export function sineErrorBound(amplitude: number, frames: number, format: RenderFormat): number {
  const magnitude = Math.abs(amplitude);
  if (magnitude === 0) {
    // Silence is exact: it allows no error.
    return 0;
  }
  const exponent = Math.ceil(Math.log2(magnitude));
  const accumulated = accumulationTerm(frames);
  switch (format) {
    case "binary64":
      return 2 ** (Math.max(exponent, -968) - 54) + magnitude * accumulated;
    case "binary64-as-binary32":
      return 2 ** (Math.max(exponent, -101) - 25) + magnitude * accumulated;
    case "binary32":
      return 2 ** (Math.max(exponent, -101) - 25) + magnitude * (BINARY32_EVALUATION + accumulated);
  }
}

/**
 * The largest distance from the ideal sine of a sum of `cables` full-scale sines of one
 * frequency and phase, each from its own sine box, summed in the engine's order (term `k` to lane
 * `k mod 16`, the lanes then combined by a fixed pairwise tree, `spec/engine-design.md`,
 * decision 28), over `frames` samples of a render of `format`. The bound holds for every order
 * of two-input additions, that one among them. Derived, with `k = cables ≥ 2`, `u_c` the unit
 * roundoff of the precision the render computes in (2^-53 in binary64, also when given as
 * binary32; 2^-24 in binary32), and `acc` the accumulation and evaluation term of
 * {@link sineErrorBound}:
 *
 * - each cable: a sine box at full scale, no gain: binary64, 2^-54 + `acc`; binary32, the
 *   angle, `sinf` and its rounding, 2^-22 + 2^-33 + 2^-25 + `acc` (the gain's rounding of
 *   {@link sineErrorBound} does not apply); `k` of them, each counted whole;
 * - the additions: any order is a tree of `k − 1` additions over the `k` cables (decision 28's
 *   additions of -0 that start its lanes are exact, and add nothing). An addition summing
 *   `m` cables is at most `m·(1 + e)` in magnitude (`e` a cable's error): each cable is at most
 *   `1 + e`, and rounding is monotone with `m ≤ 64` representable, so a rounded partial sum
 *   never exceeds the bound of its exact one; it rounds by at most `u_c` of it. The additions'
 *   counts `m` sum to the cables' depths, which the chain makes largest, `2 + 3 + … + k`; and
 *   every tree has an addition of two cables, which are equal, so that addition is an exact
 *   doubling: `u_c·(1 + e)·(3 + 4 + … + k)` in all, for decision 28's tree as for any other;
 * - given as binary32: the sum rounded to binary32 at delivery. The sum never exceeds `k` in
 *   magnitude, and only `k` itself, exact, reaches `2^⌈log2 k⌉`, so it rounds within half an ulp
 *   of the binade below that power, `2^(⌈log2 k⌉ − 25)`;
 * - a value flushed to zero below the smallest normal of its format errs by less than that
 *   normal (2^-1022 in binary64, 2^-126 in binary32), within each absolute term above (each
 *   cable's, at least 2^-54, and the delivery's): no term of its own.
 *
 * `signal.test.ts`, "rounds the sum of cables in decision 28's order within its term", sums
 * binary32 samples in [−1, 1], the edges included, through a literal model of decision 28's
 * order and holds every sum's distance from `k` times the sample within the additions' term;
 * the engine's own order is held to the rule by `ordered_sum`'s tests in `audio-core`.
 */
export function summedSineErrorBound(cables: Cables, frames: number, format: RenderFormat): number {
  const accumulated = accumulationTerm(frames);
  const cable = format === "binary32" ? BINARY32_EVALUATION + accumulated : 2 ** -54 + accumulated;
  const unit = format === "binary32" ? 2 ** -24 : 2 ** -53;
  // 3 + 4 + … + k: the sums of k(k + 1)/2 less 1 + 2.
  const partials = (cables * (cables + 1)) / 2 - 3;
  const delivered = format === "binary64-as-binary32" ? 2 ** (Math.ceil(Math.log2(cables)) - 25) : 0;
  return cables * cable + unit * (1 + cable) * partials + delivered;
}

/**
 * The largest distance from the ideal of `sine` over `frames` samples of a render of `format`:
 * {@link sineErrorBound} of its amplitude for a single sine, {@link summedSineErrorBound} of
 * its cables for a sum.
 */
export function inputErrorBound(sine: SineLevel, frames: number, format: RenderFormat): number {
  return sine.cables === undefined ? sineErrorBound(sine.amplitude, frames, format) : summedSineErrorBound(sine.cables, frames, format);
}
