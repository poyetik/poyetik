/**
 * The channels of a case rendered through the output stage's true-peak limiter
 * (`spec/engine-design.md`, decision 12; `spec/measurements.md`, "The true-peak limiter"),
 * judged independently of the engine: from the detector's interpolator and the limiter's
 * stages, the oracle derives how far the limited sine's amplitude can lie from the ceiling
 * and from which frame it has settled there ({@link limitedPlan}), and checks the render's
 * latency, its fundamental and THD+N against it. What it measures is the fundamental of a
 * sine fit, the amplitude of the limited sine, not a true peak read between the samples of
 * the output.
 *
 * Every detector is judged, each from its own interpolator held apart from the engine: the
 * standard's table as it prints it, and the windowed ones computed from their definition
 * (decision 12: a Kaiser-windowed sinc, each phase at a unit gain at DC).
 */

import { RENDER_FORMATS, type RenderFormat } from "./format.ts";
import type { DETECTORS, ProtectedOutput } from "./inputs.ts";
import { MAX_FRAMES, MeasureError, hasMargin, measure, sineBounds, sineFitConditioning, type Measurements } from "./measure.ts";
import { fold } from "./quality.ts";
import { amplitudeOf, ideal, inputErrorBound, type Sine, type SineLevel } from "./signal.ts";

/** The interpolator of ITU-R BS.1770-4, Annex 2, as the standard prints it: twelve rows of the four phases. */
export const BS1770: readonly (readonly [number, number, number, number])[] = [
  [0.001708984375, -0.0291748046875, -0.0189208984375, -0.00830078125],
  [0.010986328125, 0.029296875, 0.0330810546875, 0.014892578125],
  [-0.0196533203125, -0.0517578125, -0.0582275390625, -0.026611328125],
  [0.033203125, 0.089111328125, 0.1015625, 0.047607421875],
  [-0.0594482421875, -0.16650390625, -0.2003173828125, -0.102294921875],
  [0.1373291015625, 0.465087890625, 0.77978515625, 0.97216796875],
  [0.97216796875, 0.77978515625, 0.465087890625, 0.1373291015625],
  [-0.102294921875, -0.2003173828125, -0.16650390625, -0.0594482421875],
  [0.047607421875, 0.1015625, 0.089111328125, 0.033203125],
  [-0.026611328125, -0.0582275390625, -0.0517578125, -0.0196533203125],
  [0.014892578125, 0.0330810546875, 0.0292968750, 0.010986328125],
  [-0.00830078125, -0.0189208984375, -0.0291748046875, 0.001708984375],
];

/** The default ceiling, in dBTP (decision 12, `audio_core::LimiterSettings::DEFAULT`, tied by `engine.test.ts`): every protected case uses the default settings. */
export const CEILING_DBTP = -1;

/** A peak detector of the limiter. */
export type Detector = (typeof DETECTORS)[number];

/**
 * The interpolator of a detector: its phases, each holding its taps, tap `k` multiplying the
 * sample `k` frames before the newest. It estimates the interval between the samples
 * `taps / 2` and `taps / 2 - 1` frames before the newest ({@link delayOf}).
 */
export interface Interpolator {
  /** Whether its coefficients are a table of exact values (BS.1770's, binary32 values), the engine's as the oracle's, not computed: they carry no error of their own. */
  readonly exact: boolean;
  /** Its phases, each of {@link Interpolator.taps} coefficients. */
  readonly phases: readonly (readonly number[])[];
  /** Its taps per phase. */
  readonly taps: number;
}

/**
 * The modified Bessel function of the first kind and order zero, `I0(x)`, by its series
 * `Σ ((x/2)^k / k!)^2`, summed until a term no longer changes the sum.
 */
export function besselI0(x: number): number {
  const half = x / 2;
  let term = 1;
  let sum = 0;
  for (let order = 1; ; order++) {
    const next = sum + term;
    if (next === sum) {
      return sum;
    }
    sum = next;
    term *= (half / order) ** 2;
  }
}

/**
 * The windowed interpolator of decision 12 for oversampling by `phases`: a sinc cut at half
 * the input rate, `sin(π m / phases) / (π m / phases)` at the point `m` frames of the output
 * rate from the centre of its `phases × taps` points, under the Kaiser window of `beta`
 * spanning them, `I0(β √(1 − r²))` (`r` from −1 at the first point to 1 at the last; its
 * scale, `1 / I0(β)`, cancels below), each phase then scaled to a unit gain at DC. Phase `p`
 * takes the points `k × phases + p`, tap `k` its `k`-th.
 *
 * Each coefficient lies within `(taps + 14) · 2^-53` of its exact value, the engine's as the
 * oracle's: each is at most 1, the phase's gain sums `taps` points (`taps` roundings of
 * relative 2^-53 moving every coefficient by at most `taps · 2^-53`), and a point takes a dozen
 * roundings of 2^-53 at most (π, the angle, its sine and quotient, the ratio, its square,
 * the root, the series of `I0` and the products), 14 counting the division by the gain.
 * Measured against 60-digit decimal values: at most 2.4 · 2^-53 (precise) and 9.9 · 2^-53
 * (mastering), on 2026-11-16.
 */
export function kaiser(phases: number, taps: number, beta: number): Interpolator {
  const centre = (phases * taps - 1) / 2;
  const point = (index: number): number => {
    const offset = index - centre;
    const angle = (Math.PI * offset) / phases;
    const ratio = offset / centre;
    return (Math.sin(angle) / angle) * besselI0(beta * Math.sqrt(1 - ratio * ratio));
  };
  return {
    exact: false,
    taps,
    phases: Array.from({ length: phases }, (_phase, phase) => {
      const raw = Array.from({ length: taps }, (_tap, tap) => point(tap * phases + phase));
      const gain = raw.reduce((sum, coefficient) => sum + coefficient, 0);
      return raw.map((coefficient) => coefficient / gain);
    }),
  };
}

/**
 * The interpolator of `detector` (decision 12): BS.1770's table, read phase by phase from its
 * columns, or one of the two windowed ones.
 *
 * Built on each call, never when the module loads: what a module computes as it loads runs
 * before any test, so its mutants are static to Stryker, which then runs every test under the
 * longest timeout; built here, they run only the tests that reach it. A call costs at most
 * 1,024 windowed points, once per limited channel.
 */
export function interpolatorOf(detector: Detector): Interpolator {
  switch (detector) {
    case "standard":
      return {
        exact: true,
        taps: BS1770.length,
        phases: [BS1770.map(([first]) => first), BS1770.map(([, second]) => second), BS1770.map(([, , third]) => third), BS1770.map(([, , , fourth]) => fourth)],
      };
    case "precise":
      return kaiser(4, 32, 2.5);
    case "mastering":
      return kaiser(8, 128, 5);
  }
}

/** Frames a detector looks behind its input: half its taps, the interval it estimates lying between the samples that many frames and one fewer before the newest. */
export function delayOf(interpolator: Interpolator): number {
  return interpolator.taps / 2;
}

/** Points of the scan of the under-read over a half period of the phase. */
export const SCAN = 4000;

/** Frames of `milliseconds` at `rate`, rounded to the nearest (halves up), at least one: the limiter's count. */
export function framesOf(milliseconds: number, rate: number): number {
  return Math.max(1, Math.round((milliseconds * rate) / 1000));
}

/** The latency of `output` at `rate`, in frames: its lookahead and its detector's delay. */
export function latency(output: ProtectedOutput, rate: number): number {
  return framesOf(output.lookahead, rate) + delayOf(interpolatorOf(output.detector));
}

/**
 * The response of `phase` at `omega` radians per frame, as {@link underRead} reads it: its
 * gain, `|Σ c_k·e^(-iωk)|` (`Math.hypot` of the sums of the products in tap order), and its
 * angle (`Math.atan2`), each rounding step counted by {@link responseError}.
 */
export function phaseResponse(phase: readonly number[], omega: number): readonly [number, number] {
  const real = phase.reduce((sum, coefficient, tap) => sum + coefficient * Math.cos(omega * tap), 0);
  const imaginary = phase.reduce((sum, coefficient, tap) => sum - coefficient * Math.sin(omega * tap), 0);
  return [Math.hypot(real, imaginary), Math.atan2(imaginary, real)];
}

/**
 * `{ low, high }`: over a window holding a period of a sine of `omega` radians per frame, the
 * worst-case ratio of the largest estimate of the detector of `interpolator` to the sine's peak (`R`), and
 * the largest gain of its candidates (`G`). Each candidate is a sample of the interval
 * estimated (gain 1) or a phase of the interpolator (its response's gain and phase), moved
 * by `-omega` a frame later; `R` is scanned at {@link SCAN} points of a half period (where
 * `|sin|` repeats), then lowered by the scan's largest error, `G` times half a step.
 */
export function underRead(omega: number, interpolator: Interpolator): { readonly low: number; readonly high: number } {
  const delay = delayOf(interpolator);
  const one: (readonly [number, number])[] = [
    // The interval's ends, `delay` and `delay - 1` frames before the newest sample.
    [1, -delay * omega],
    [1, -(delay - 1) * omega],
    ...interpolator.phases.map((phase) => phaseResponse(phase, omega)),
  ];
  // The phase each frame of one period adds, `ω·frame`: the candidates of a frame are the
  // interval's ends and the phases shifted by it, scanned as they are made, never stored
  // together, so that the memory holds one period's shifts whatever `ω` is.
  const shifts = Array.from({ length: Math.floor((2 * Math.PI) / omega) + 1 }, (_frame, frame) => omega * frame);
  const high = Math.max(...one.map(([gain]) => gain));
  const step = Math.PI / SCAN;
  const scanned = Array.from({ length: SCAN }, (_point, point) => {
    const at = step * point;
    return shifts.reduce(
      (largest, shift) =>
        one.reduce((frame, [gain, phase]) => {
          const shifted = phase - shift;
          // Stryker disable next-line ArithmeticOperator: every phase negated scans u backwards, |sin(-u - ψ)| = |sin(u + ψ)|, on a grid of a half period symmetric about it: the same minimum
          const angle = at + shifted;
          return Math.max(frame, gain * Math.abs(Math.sin(angle)));
        }, largest),
      0,
    );
  });
  return { low: Math.min(...scanned) - (high * step) / 2, high };
}

/** The range of a limited sine's amplitude, the fundamental of its sine fit: `min(A, c/G)` to `min(A, c/R)`. */
export interface Range {
  /** `min(A, c/G)`, the lowest. */
  readonly lowest: number;
  /** `min(A, c/R)`, the highest. */
  readonly highest: number;
}

/** The ceiling of the default settings as an amplitude, `c = 10^(CEILING_DBTP/20)`. */
export function ceiling(): number {
  return 10 ** (CEILING_DBTP / 20);
}

/**
 * The range of a sine of amplitude `amplitude` limited at the default ceiling through a
 * detector that under-reads it by `read` ({@link underRead}): the steady gain lies between
 * `c/(G·A)` and `c/(R·A)` (`spec/measurements.md`, "The true-peak limiter"), and never above
 * 1, the limiter changing no bit below the ceiling.
 */
export function range(read: { readonly low: number; readonly high: number }, amplitude: number): Range {
  const magnitude = Math.abs(amplitude);
  return { lowest: Math.min(magnitude, ceiling() / read.high), highest: Math.min(magnitude, ceiling() / read.low) };
}

/** The release of the default settings, in milliseconds (decision 12, `audio_core::LimiterSettings::DEFAULT`, tied by `engine.test.ts`): every protected case uses it. */
export const RELEASE_MS = 100;

/** The adaptivity of the release of the default settings, from 0 to 1 (`audio_core::LimiterSettings::DEFAULT`, tied by `engine.test.ts`). */
export const ADAPTIVITY = 0.5;

/** How much faster the fast release stage is than the release, at an adaptivity of 1 (`audio_core`'s `FAST_RELEASE_DIVISOR`, tied by `engine.test.ts`). */
export const FAST_RELEASE_DIVISOR = 10;

/** The margin per frame of the maximum lookahead, 64 units of 2^-53: `2^-47` (`spec/measurements.md`, "The true-peak limiter"). */
const MARGIN_PER_FRAME = 2 ** -47;

/**
 * The margin the engine adds to every need above the ceiling, absolute, so that the
 * rounding of its control path never leaves a reduction below the one needed: `E = 64·M·2^-53`,
 * `M` the maximum lookahead in frames, which a case's lookahead is (`spec/measurements.md`,
 * "The true-peak limiter"), exact (a count times a power of two). It lowers the steady gain
 * by as much, the amplitude by `A` times it ({@link allowance}); the corpus's plans take it
 * (`join` in `oracle.ts`).
 */
export function needMargin(output: ProtectedOutput, rate: number): number {
  return framesOf(output.lookahead, rate) * MARGIN_PER_FRAME;
}

/** The unit roundoff of binary64, 2^-53: the relative rounding of one operation of the limiter's control path, which runs in binary64. */
const UNIT = 2 ** -53;

/** The unit roundoff of binary32, 2^-24. */
const BINARY32_UNIT = 2 ** -24;

/** The precision that computes a render of `format`, in which the limiter receives its input and estimates its peaks: binary32 for a binary32 render, binary64 otherwise. */
function computing(format: RenderFormat): "binary64" | "binary32" {
  return format === "binary32" ? "binary32" : "binary64";
}

/** The unit roundoff of the precision that computes a render of `format` ({@link computing}). */
function computingUnit(format: RenderFormat): number {
  return computing(format) === "binary32" ? BINARY32_UNIT : UNIT;
}

/** The lanes of the reduction order (`spec/engine-design.md`, decision 28): term `k` summed into lane `k mod 16`. */
export const LANES = 16;

/** The levels of the reduction order's tree over its {@link LANES} lanes (decision 28): 8, 4, 2 and 1 lanes apart. */
export const TREE_LEVELS = 4;

/**
 * The roundings a term of a sum of `taps` products meets in the reduction order of
 * decision 28, which the engine's peak estimate follows: its own product, the
 * `⌈taps / 16⌉ - 1` additions of its lane, and the {@link TREE_LEVELS} levels of the tree.
 */
export function reductionRoundings(taps: number): number {
  return Math.ceil(taps / LANES) + TREE_LEVELS;
}

/** The fast release time of the default settings, in milliseconds: the release and its {@link FAST_RELEASE_DIVISOR}-th mixed by the adaptivity. */
export function fastRelease(): number {
  return RELEASE_MS * (1 - ADAPTIVITY) + (RELEASE_MS / FAST_RELEASE_DIVISOR) * ADAPTIVITY;
}

/** The share a one-pole of `milliseconds` keeps per frame at `rate`: `exp(-1 / frames)`. */
export function keep(milliseconds: number, rate: number): number {
  return Math.exp(-1000 / (milliseconds * rate));
}

/**
 * The fast stage's keep at `rate`, raised by `4u`, `u = 2^-53`: the slowest it can release.
 * The engine's keep, `exp(-1 / fl(fl(ms·rate) / 1000))` (`keep` in `audio-core`'s math layer,
 * libm's `exp` within an ulp, `u` for a keep in [1/2, 1)), and the oracle's,
 * `Math.exp(-1000 / fl(ms·rate))` (V8's port of fdlibm, within an ulp), differ by at most
 * `2u` and their arguments' roundings, three of the engine's and two of the oracle's, each
 * `u` of `1/τ` and carried by the exponential's slope, at most `5u/τ` (`τ` the time constant
 * in frames, at least 440 at 8 kHz; counted from the code's steps, not separated by any
 * test from the `4u/τ` two roundings each would give, see {@link riseShare}); the engine's
 * product `fast·keep`, rounded to the
 * nearest, adds `u`; its maximum and its flush only lower it. So `3u + 5u/τ < 4u`; the shift
 * is exact, `k + 4u` staying in [1/2, 1). The frames' ceiling is held apart, by
 * `limited_plans`' check of each rounded decision.
 */
export function fastKeep(rate: number): number {
  return keep(fastRelease(), rate) + 4 * UNIT;
}

/**
 * The slow stage's keep at `rate`, lowered by `4u`: the fastest it can rise, while it stays
 * within {@link riseShare} of the onset's need. The keeps within `2u + 5u/τ` of each other
 * ({@link fastKeep}, `τ` at least 800 frames); the engine's approach in its strict build,
 * `step = 1 - keep` exact (Sterbenz), the gap `g = h - s` and its product by the step each
 * rounded (`u` relative, `(1 - k)·g·2.01u` in all), the sum with the stage `s` rounded to
 * the nearest (`u·s'` absolute; the fused build rounds once fewer). The gap to a need of at
 * most `H` then shrinks to at least `(k - 2u - 5u/τ - 2.01u·(1 - k))·g - u·s'`, at least
 * `(k - 4u)·g` while `u·s' ≤ (2u - 5u/τ - 2.01u·(1 - k))·g`, which holds, with `s' ≤ H`,
 * while `s` is within `1 - 1/c` of `H`, `c = 2 - 5/τ - 2.01·(1 - k)`.
 */
export function slowKeep(rate: number): number {
  return keep(RELEASE_MS, rate) - 4 * UNIT;
}

/**
 * The slow stage's keep at `rate`, raised by `4u`: the slowest it can fall. The same steps
 * as its rise ({@link slowKeep}) leave the excess above the need it falls toward at most
 * `(k + 2u + 5u/τ + 2.01u·(1 - k))·g + u·s'`: `4u` holds the relative part, `τ` at least
 * 800 frames, with no precondition; the sum's absolute rounding `u·s'` is the stall,
 * {@link slowStall}.
 */
export function slowFallKeep(rate: number): number {
  return keep(RELEASE_MS, rate) + 4 * UNIT;
}

/**
 * The largest share of the onset's need the slow stage may have risen to at `rate` for its
 * rise to be within {@link slowKeep}: `1 - 1/c`, `c = 2 - 5/τ - 2.01·(1 - k)`, `τ` the
 * release in frames and `k` its keep, about 1/2; the plans reach at most `1 - e^(-168/800)`,
 * about 0.19 (8 kHz, mastering, 5 ms), which `limited.test.ts` holds at every rate,
 * detector and lookahead. That law does not separate the arguments' `5u/τ` from a `4u/τ`
 * that two roundings on each side would give: the share falls as that term grows, and at
 * the tightest case, 0.19 against about 0.498 with either, both hold everywhere; `5u/τ` is
 * kept as the bound the code's steps give.
 */
export function riseShare(rate: number): number {
  const frames = (RELEASE_MS * rate) / 1000;
  return 1 - 1 / (2 - 5 / frames - 2.01 * (1 - keep(RELEASE_MS, rate)));
}

/**
 * The most frames the slow stage may rise for at `rate` and stay within {@link riseShare}:
 * the largest `T` with `1 - k_s^T` at most the share, `k_s` {@link slowKeep}, as a whole
 * count, so that its edge is exact (`limited.test.ts` holds it at every rate of the test
 * matrix, computed apart in decimal arithmetic by the recipe `spec/limited-keep-vectors.json`
 * records).
 */
export function riseFrames(rate: number): number {
  return Math.floor(Math.log(1 - riseShare(rate)) / Math.log(slowKeep(rate)));
}

/**
 * The most the slow stage's one-pole can stall above a falling held need at `rate`: its two
 * roundings a frame, contracted by its keep, `2u·(τ + 1)`, `τ` the release in frames.
 */
export function slowStall(rate: number): number {
  return 2 * UNIT * ((RELEASE_MS * rate) / 1000 + 1);
}

/**
 * The frames after `settled - 1` from which both release stages are at most
 * `steady + error - ρ'` ({@link afterStages}: the Hann mean and the gain round after them),
 * after an onset whose largest need is `onset` (steps 4 and 5 of {@link limitedPlan}); 0 when
 * the onset needs no more than the steady sine. The held need they fall toward is at most
 * `steady + D`, `D` (`heldExcess`) 0 where it is provably zero ({@link heldIsZero}), else
 * `D_b = error - ρ' - σ - t`, all the error the need itself can carry. The fast stage decays
 * from at most `onset + error` by `k_f` a frame, to `steady + error - ρ'`. The slow stage rises
 * toward the onset to at most `(onset + error)·(1 - k_s^settled)` by frame `settled - 1`, then
 * falls toward the held need, its excess `a - D` above it contracted by its keep a frame
 * ({@link slowFallKeep}) and its roundings able to hold it `σ` above ({@link slowStall}): it is
 * within once `(a - D)⁺·k^j ≤ D_b - D + t`, `t` the remainder the error holds for it
 * ({@link releaseRemainder}). Each takes the fewest whole frames; the later decides.
 * @throws {RangeError} When `error` is not finite or not above `ρ' + σ + t`, or `heldExcess` is
 * outside `[0, D_b]`: whatever the onset, the targets and the room would not be positive and
 * finite; when `steady` is not a finite need of 0 or more; and when an
 * onset above the steady need leaves the slow stage risen by `settled` beyond
 * {@link riseShare}, past {@link riseFrames}, where its rise is not derived.
 */
export function released(onset: number, steady: number, error: number, rate: number, settled: number, lookahead: number, heldExcess: number): number {
  // What the error holds beyond the need's own: ρ', the stall and the remainder. Below it the
  // stages' targets and the slow stage's room are no longer positive, and the frames NaN,
  // infinite or 0 as if settled: refused, whatever the onset; and so is an infinite error,
  // whose targets and room are infinite and frames NaN.
  const edge = afterStages(lookahead) + slowStall(rate) + releaseRemainder(lookahead);
  const largest = error - edge;
  if (!(Number.isFinite(error) && error > edge && heldExcess >= 0 && heldExcess <= largest)) {
    throw new RangeError(`the release takes an error above ${String(edge)}, its stall and what the stages leave after them, and a held excess from 0 to ${String(largest)}: got ${String(error)} and ${String(heldExcess)}`);
  }
  // A steady need is a need: finite, 0 or more. A NaN one would make the onset not above it,
  // 0 frames, a start at once with nothing raised.
  if (!(Number.isFinite(steady) && steady >= 0)) {
    throw new RangeError(`the release takes a finite steady need of 0 or more: got ${String(steady)}`);
  }
  if (!(onset > steady)) {
    return 0;
  }
  // The slow stage's rise toward the onset is derived only within its share of the need.
  if (settled > riseFrames(rate)) {
    throw new RangeError(`the slow stage's rise is derived only within its share of the onset's need: ${String(settled)} frames at ${String(rate)} Hz reach beyond it`);
  }
  // Both stages end at least ρ' below the steady need plus the error: the Hann mean and the
  // gain round after them.
  const target = steady + error - afterStages(lookahead);
  const fast = Math.ceil(Math.log((onset + error) / target) / -Math.log(fastKeep(rate)));
  // The slow stage's excess above the held need it falls toward, steady + D, and the room it
  // must fall within: D_b - D + t, D_b the most the held need can exceed steady.
  const above = (onset + error) * (1 - slowKeep(rate) ** settled) - steady - heldExcess;
  const room = largest - heldExcess + releaseRemainder(lookahead);
  // An excess at or below its room takes no frame: the logarithm of 1, the room positive.
  const slow = Math.ceil(Math.log(Math.max(above, room) / room) / -Math.log(slowFallKeep(rate)));
  return Math.max(fast, slow);
}

/**
 * The detector's estimate at frame `frame` of `signal` (`signal(n)`, zero before frame 0):
 * the largest magnitude of the interval's two ends and of each phase of `interpolator`.
 */
export function estimate(interpolator: Interpolator, signal: (frame: number) => number, frame: number): number {
  const delay = delayOf(interpolator);
  const phases = interpolator.phases.map((phase) =>
    Math.abs(
      phase.reduce((sum, coefficient, tap) => {
        const product = coefficient * signal(frame - tap);
        // Stryker disable next-line ArithmeticOperator: every product subtracted from 0 gives the sum's negation, whose magnitude is the same
        return sum + product;
      }, 0),
    ),
  );
  return Math.max(Math.abs(signal(frame - delay)), Math.abs(signal(frame - delay + 1)), ...phases);
}

/** The reduction an estimate `peak` needs to stay at the ceiling: `max(0, (peak - c) / max(peak, c))`. */
export function need(peak: number): number {
  return Math.max(0, (peak - ceiling()) / Math.max(peak, ceiling()));
}

/** The largest sum of the magnitudes of a phase's coefficients, at least 1 (the interval's ends): how much an error per sample can move an estimate. */
export function spread(interpolator: Interpolator): number {
  return Math.max(1, ...interpolator.phases.map((phase) => phase.reduce((sum, coefficient) => sum + Math.abs(coefficient), 0)));
}

/** What a limited channel's samples may lie off the exact limited sine, per sample, below and above, absolute. */
export interface Allowance {
  /** Toward a lower amplitude. */
  readonly below: number;
  /** Toward a higher amplitude. */
  readonly above: number;
}

/**
 * The plan of a limited channel: the range its amplitude settles in, the frame from which it
 * has settled, and the allowance of each render format; a fact of the case and its
 * expectation alone ({@link limitedPlan}).
 */
export interface LimitedPlan {
  /** The sample rate, in hertz. */
  readonly rate: number;
  /** The sine's frequency folded into [0, rate / 2], in hertz: the one its samples hold. */
  readonly frequency: number;
  /** Silence, exactly, over these first frames: the limiter's latency. */
  readonly latency: number;
  /** The first frame measured: the limiter has settled from it on. */
  readonly start: number;
  /** The range of the amplitude once settled. */
  readonly within: Range;
  /** The largest need of the onset's estimates (frames 0 to `taps - 2`). */
  readonly onset: number;
  /** The largest need of the steady sine, `need(A·G)`. */
  readonly steady: number;
  /** What each format's samples may lie off the exact limited sine. */
  readonly allowances: Readonly<Record<RenderFormat, Allowance>>;
}

/**
 * The oracle's own error on the response of a phase of `taps` taps and on its `G` and `R`
 * ({@link underRead}), per unit amplitude, `H` the spread `spreading`, `u = 2^-53`, each
 * rounding step of the code with the precision it runs in (binary64); every gain is at most
 * `H` (a phase's sums its magnitudes, the interval's ends 1):
 * - the response's products and sums, in order, and each cosine or sine within an ulp:
 *   `(T + 1)·u·H`;
 * - its angles: `ω = 2π·f / rate` computed from `Math.PI` (within `0.36u` of π, relative), its
 *   product by `f` and its quotient, within `2.4u·ω`; each `ω·tap` rounded once more, within
 *   `3.4u·ω·tap`, and a cosine or sine moves by no more than its angle: at most
 *   `3.4u·π·(T - 1)` a coefficient of magnitude 1, `3.4·π·(T - 1)·u·H` in all, with `ω ≤ π`;
 * - `G`, the largest root of a sum of two squares (`Math.hypot`, V8's MathHypot, within
 *   `3.25u` relative for two arguments, derived from its code and measured where the
 *   spectral check uses it): `3.25u·H`;
 * - `R`, scanned: each candidate `g·|sin(t + (ψ - s))|` moves by its phase `ψ` (`Math.atan2`,
 *   within an ulp of a value at most π, `4u`), its shift `s = ω·frame` below `3π` (`3.4u` of
 *   it, `10.2π·u`), their difference below `4π` (`4π·u`), the point `t = (π / SCAN)·point`
 *   below π (`2.4π·u`), their sum below `5π` (`5π·u`), the sine (`u`) and the product (`u`):
 *   `(6 + 21.6π)·u·g`; the interval's ends, of gain 1, by their angles `ω·delay`, below
 *   `π·T/2` (`3.4u` of it): `1.7π·T·u`; the minimum of maxima moves by no more, and the
 *   scan's correction subtracted rounds once, `u·R ≤ u·H`.
 * So `(T + 1 + 3.4π·(T - 1) + 3.25 + 7 + 21.6π)·u·H + 1.7π·T·u`, both `G`'s and `R`'s steps
 * counted together.
 */
export function responseError(taps: number, spreading: number): number {
  return (taps + 1 + 3.4 * Math.PI * (taps - 1) + 3.25 + 7 + 21.6 * Math.PI) * UNIT * spreading + 1.7 * Math.PI * taps * UNIT;
}

/**
 * The error of the peak estimate the engine computes, absolute, for `sine` (its amplitude or cables)
 * rendered in `format` over `frames` frames, through `interpolator`, each rounding step
 * with the precision it runs in (`spec/engine-design.md`, decision 12: the estimate in the
 * computing precision `S` of unit `u_S`, 2^-24 for a binary32 render and 2^-53 otherwise;
 * `u = 2^-53`), with `H` the {@link spread}, `T` the taps and `A` the amplitude:
 * - the input sine, off its ideal by at most `ε_S = inputErrorBound` (one cable or a sum) in the computing
 *   precision (the sine the limiter receives; a binary64 render's rounding at delivery comes
 *   after the limiter, in {@link allowance}): `H·ε_S`;
 * - the engine's sum of `T` products in `S`, in decision 28's order: each term meets `k_T`
 *   roundings ({@link reductionRoundings}), within
 *   `γ_{k_T} = k_T·u_S/(1 - k_T·u_S) ≤ (k_T + 1)·u_S` (as `k_T·(k_T + 1)·u_S ≤ 1`):
 *   `(k_T + 1)·u_S·H·A`;
 * - the engine's coefficients rounded to the nearest binary32 in a binary32 render
 *   (`S::from_binary64`), each within `2^-24` of itself: `2^-24·H·A`, for an interpolator
 *   with a coefficient that is not a binary32 value (the windowed ones; BS.1770's table is
 *   exact in binary32);
 * - a product or a sum below the smallest normal number of `S`, flushed to zero (a host
 *   under flush-to-zero) or subnormal, off by at most that number, `λ_S`, each: `2·T·λ_S`;
 * - the oracle's own response of each phase and its `G` and `R` ({@link underRead}),
 *   {@link responseError} times `A`;
 * - each coefficient within `(T + 14)·u` of exact, the engine's as the oracle's
 *   ({@link kaiser}): `2·T·(T + 14)·u·A`, for a computed interpolator only (BS.1770's table
 *   is exact, {@link Interpolator.exact}).
 */
export function estimateError(interpolator: Interpolator, sine: SineLevel, frames: number, format: RenderFormat): number {
  const taps = interpolator.taps;
  const spreading = spread(interpolator);
  const magnitude = Math.abs(amplitudeOf(sine));
  const narrowed = format === "binary32" && interpolator.phases.some((phase) => phase.some((coefficient) => Math.fround(coefficient) !== coefficient)) ? BINARY32_UNIT : 0;
  const smallest = computing(format) === "binary32" ? 2 ** -126 : 2 ** -1022;
  const coefficients = interpolator.exact ? 0 : 2 * taps * (taps + 14) * UNIT;
  const summed = ((reductionRoundings(taps) + 1) * computingUnit(format) + narrowed) * spreading + responseError(taps, spreading) + coefficients;
  return spreading * inputErrorBound(sine, frames, computing(format)) + summed * magnitude + 2 * taps * smallest;
}

/**
 * The limiter's control-path rounding at a lookahead of `lookahead` frames, `ρ = (43·L + 3)·u`
 * (`spec/measurements.md`, "The true-peak limiter", step 5), held to the engine's tests by
 * the `limiter_roundings` of `spec/measurement-vectors.json`.
 */
export function controlRounding(lookahead: number): number {
  return (43 * lookahead + 3) * UNIT;
}

/**
 * The share of the control error the engine spends after the release stages, absolute: the
 * Hann mean's and the gain's roundings, `43·L·u` of the rounding `ρ = (43L + 3)·u`
 * ({@link controlRounding}), the need's own `3u` being before the stages. Both stages must end
 * at least that far below the steady need plus the error.
 */
export function afterStages(lookahead: number): number {
  return 43 * lookahead * UNIT;
}

/**
 * The remainder `t` the control error holds for the release stages to end within, absolute:
 * the held need can sit above the steady need by all the rest of the error, so without it no
 * finite frame brings the slow stage back within (catch-up run 10, analysis N01, C02). Chosen
 * as `ρ` ({@link controlRounding}): it widens every allowance by `A·ρ`, about 4e-13 at the
 * longest lookahead, and gives the slow stage's return a finite start.
 */
export function releaseRemainder(lookahead: number): number {
  return controlRounding(lookahead);
}

/**
 * The lowest ceiling the engine compares a need with, in any render format: a binary32 render,
 * or one given as binary32, compares with its ceiling rounded toward zero in binary32
 * (`ceiling_of` in `audio-core`'s limiter), the oracle's ceiling rounded so. The engine's
 * binary64 ceiling lies within `3u` of `10^(-1/20)` and the oracle's within `2u`, so it is at
 * least the oracle's times `1 - 6u` (the product's rounding included, as {@link peakCeiling}
 * counts them from above), which lies above the binary32 one: the binary32 one is the lowest,
 * as the test "takes as its lowest ceiling the binary32 one rounded toward zero" holds from the
 * real constant.
 */
export function lowestCeiling(): number {
  return towardZero32(ceiling());
}

/**
 * Whether the held need is exactly zero once the onset has left the window: every estimate of
 * the steady sine, at most its peak `peak` plus the estimate's error `error`, lies at or below
 * the lowest ceiling the engine compares it with in any format ({@link lowestCeiling}). Taken
 * at the largest error over the formats, so that it holds for every one.
 */
export function heldIsZero(peak: number, error: number): boolean {
  return peak + error <= lowestCeiling();
}

/** The largest error of the peak estimate of `sine` over `frames` frames through `interpolator`, over the render formats ({@link estimateError}): what decides whether the held need is zero in every one. */
export function largestEstimateError(interpolator: Interpolator, sine: Sine, frames: number): number {
  return Math.max(...RENDER_FORMATS.map((format) => estimateError(interpolator, sine, frames, format)));
}

/**
 * The most the held need can exceed the steady need `steady` once the onset has left the
 * window, for an error `error` at `rate` and a lookahead of `lookahead` frames: 0 where it is
 * provably zero (the steady sine needs nothing and its peak `peak` plus the largest estimate
 * error `largest` lies at or below the ceiling, {@link heldIsZero}), otherwise
 * `D_b = error - (ρ' + σ + t)`, all the error the need itself can carry, as {@link released}
 * computes it.
 */
export function heldExcessOf(steady: number, peak: number, largest: number, error: number, rate: number, lookahead: number): number {
  const zero = steady === 0 && heldIsZero(peak, largest);
  return zero ? 0 : error - (afterStages(lookahead) + slowStall(rate) + releaseRemainder(lookahead));
}

/**
 * The error of the need the engine computes, absolute, for `sine` (its amplitude or cables) rendered
 * in `format` over `frames` frames, through `interpolator` with a lookahead of `lookahead`
 * frames at `rate`, each rounding step with the precision it runs in (the control path from
 * the need on in binary64, `u = 2^-53`):
 * - the estimate's error ({@link estimateError}) over `c`: the need is `1/c`-Lipschitz in
 *   the peak;
 * - the need's roundings, the Hann mean's and the gain's, {@link controlRounding}
 *   (`spec/measurements.md`, "The true-peak limiter", steps 3 to 5: the need's difference,
 *   quotient and sum with the margin, the mean within `(43·L - 2)·u·V` with every value
 *   `V ≤ 1 + 2^-30`, and the gain's rounding);
 * - the slow stage's one-pole, two roundings a frame contracted by its keep, `2u` over its
 *   step, `2u·(τ + 1)` with `τ` the release in frames;
 * - the remainder `t` ({@link releaseRemainder}) the release stages end within, beyond the
 *   held need's own excess (step 5 of {@link limitedPlan}).
 */
export function controlError(interpolator: Interpolator, sine: SineLevel, frames: number, format: RenderFormat, lookahead: number, rate: number): number {
  return estimateError(interpolator, sine, frames, format) / ceiling() + controlRounding(lookahead) + slowStall(rate) + releaseRemainder(lookahead);
}

/**
 * The {@link Allowance} of the limited `sine` (its amplitude or cables) in `within` rendered in `format`,
 * whose need errs by at most `error` ({@link controlError}), term by term, `u_S` the unit
 * roundoff of the precision that computes it (`2^-24` for a binary32 render, `2^-53`
 * otherwise), `u_C` that of the format it is given in (`2^-53` for binary64, `2^-24` for the
 * two formats given in binary32):
 * - the input sine, off its ideal by `ε_S = inputErrorBound` (one cable or a sum) in the computing precision,
 *   passed through a gain of at most 1: `ε_S` both ways;
 * - the need's error and the engine's margin on every need (`margin`, {@link needMargin}),
 *   scaled by `A`: the reduction lies within `error` of the exact one, plus the margin, so
 *   `A·(error + margin)` below, `A·error` above;
 * - the ceiling: the oracle's within `2u`, the engine's within `3u` of `10^(-1/20)`, and
 *   rounded toward zero in the format given, by less than an ulp of it, at most `2·u_C`
 *   relative: `(5u + 2·u_C)` of the lowest below, `5u` of the highest above (rounding toward
 *   zero only lowers it);
 * - the gain `1 - r`, rounded in binary64 within the need's error, then given in the sample
 *   precision rounded toward zero, as the engine always rounds it (`toward_zero` in
 *   `crates/audio-core/src/limiter.rs`): at most `2·u_S` below, never above; and its product
 *   with the sample, `u_S` either way: `3·u_S` of the highest below, `u_S` above;
 * - a binary64 render given as binary32, rounded once more, `2^-24` of the highest either way;
 * - a sample flushed to zero below the smallest normal number, `2^-1022` given in binary64,
 *   `2^-126` in binary32, either way.
 */
export function allowance(within: Range, sine: SineLevel, error: number, margin: number, frames: number, format: RenderFormat): Allowance {
  const sample = computingUnit(format);
  const given = format === "binary64" ? UNIT : BINARY32_UNIT;
  const delivered = format === "binary64-as-binary32" ? BINARY32_UNIT : 0;
  const flushed = format === "binary64" ? 2 ** -1022 : 2 ** -126;
  const magnitude = Math.abs(amplitudeOf(sine));
  const input = inputErrorBound(sine, frames, computing(format));
  return {
    below: input + magnitude * (error + margin) + within.lowest * (5 * UNIT + 2 * given) + within.highest * (3 * sample + delivered) + flushed,
    above: input + magnitude * error + within.highest * (5 * UNIT + sample + delivered) + flushed,
  };
}

/** The error per sample of a limited sine against the sine of the middle gain: half the range, and the larger side of its allowance. */
export function limitedError(within: Range, allowed: Allowance): number {
  return (within.highest - within.lowest) / 2 + Math.max(allowed.below, allowed.above);
}

/**
 * The plan of a channel of a case of `frames` frames at `rate` through the protected
 * `output`, expected to hold `sine` limited at the default ceiling, or why the oracle
 * cannot judge it (a fault of the corpus, not of a render), the engine adding `margin` to
 * every need ({@link needMargin}). With `L` the lookahead in frames, `W = L + 2` the window
 * the limiter holds its needs over, `T` the taps, `c` the ceiling, `ε` the smallest error of
 * the need over the formats ({@link controlError}) plus the margin: since each stage's frames
 * fall as `ε` grows (the fast stage's `(onset + ε)·k_f^j - (steady + ε)` falls; the slow
 * stage's excess `a - D` grows at `1 - k_s^T1 < 1` a unit of `ε` while its room `D_b + t`
 * grows at 1 where the held need is zero, and falls while its room `t` stays where `D = D_b`,
 * its room above zero in both, as {@link released} requires; step 5), a start derived from
 * the smallest holds for every format, each judged with its own error:
 * 1. its frequency is folded into [0, rate / 2], strictly between DC and Nyquist, and a
 *    period of it fits `W`;
 * 2. from frame `T - 1` on, each estimate reads the steady sine, so its need is at most
 *    `steady = need(A·G)`; the onset's needs (frames 0 to `T - 2`, whose taps reach before
 *    the sine) are computed exactly, their largest `onset`;
 * 3. from `T1 = T - 2 + W` on, the window holds no onset need: the held need lies between
 *    `need(A·R)` and `steady`;
 * 4. the fast stage keeps the largest of the held need and its own decay, `k_f` per frame:
 *    it is at most `steady + ε - ρ'` from `T1 - 1 + j_f` on, `j_f` the fewest frames with
 *    `(onset + ε)·k_f^j_f ≤ steady + ε - ρ'` (0 when the onset needs no more than the steady
 *    sine), `k_f` raised by `4u` for its own rounding, `ρ'` ({@link afterStages}) left for the
 *    Hann mean and the gain, which round after the stages;
 * 5. the slow stage, a one-pole of the release toward the held need, reaches at most
 *    `(onset + ε)·(1 - k_s^T1)` by `T1 - 1` (`k_s` lowered by `4u`), then falls toward a held
 *    need of at most `steady + D`, `D` 0 where the held need is provably zero (the steady peak
 *    plus the largest estimate error at or below the ceiling, {@link heldIsZero}) and otherwise
 *    `D_b = ε - ρ' - σ - t`: its excess `a - D` contracts by `k_s` raised by `4u` a frame, and
 *    its roundings can stall it `2u·(τ + 1)` above (`σ`, part of `ε`), so it is at most
 *    `steady + ε - ρ'` from `T1 - 1 + j_s` on, `j_s` the fewest frames with
 *    `(a - D)⁺·k_s^j_s ≤ D_b - D + t`, `t` the remainder `ε` holds for it
 *    ({@link releaseRemainder}); the released reduction, the larger of both stages, from
 *    `T1 - 1 + j` on, `j = max(j_f, j_s)` ({@link released}). Every condition is hardest at the
 *    smallest error, so a start derived there holds for every format;
 * 6. the Hann smoothing averages the last `L` released reductions: the gain is within its
 *    range from `max(T1, T1 - 1 + j) + L - 1` on, where the measurement starts: every
 *    release the Hann window reads then holds a whole window of steady estimates (step 3),
 *    which the under-read needs when a period takes more than `W - 1` frames, and the fast
 *    stage is at most `steady + ε` (step 4). That is `T + 2L - 2 + max(1, j)`, at least
 *    `T/2 + L - 1` frames after the latency `L + T/2`, at least 6 with `T ≥ 12` taps and
 *    `L ≥ 1` frame, so the output holds the sine from the start on (held for every detector by "starts after the latency at the smallest
 *    lookahead of every detector");
 * 7. the case must not end before the start, the frames left must be measurable, and the
 *    range must leave the fundamental a margin
 *    above its error in every format (`hasMargin`).
 * @throws {RangeError} When {@link released} refuses the release it is asked for.
 */
export function limitedPlan(output: ProtectedOutput, rate: number, frames: number, sine: Sine, margin: number): LimitedPlan | string {
  const interpolator = interpolatorOf(output.detector);
  const frequency = fold(sine.frequency, rate);
  const lookahead = framesOf(output.lookahead, rate);
  const span = lookahead + 2;
  if (!(frequency > 0 && frequency < rate / 2)) {
    return `the sine, folded to ${String(frequency)} Hz, is not strictly between DC and Nyquist`;
  }
  if (rate / frequency > span) {
    return `a period of the sine (${String(rate / frequency)} frames) does not fit the limiter's window (${String(span)} frames)`;
  }
  const read = underRead((2 * Math.PI * frequency) / rate, interpolator);
  const within = range(read, amplitudeOf(sine));
  const signal = (frame: number): number => (frame < 0 ? 0 : ideal(sine, rate, frame));
  const taps = interpolator.taps;
  const onset = Math.max(...Array.from({ length: taps - 1 }, (_frame, frame) => need(estimate(interpolator, signal, frame))));
  // The steady sine's peak estimate: its need, and whether the held need is zero, read it.
  const peak = Math.abs(amplitudeOf(sine)) * read.high;
  const steady = need(peak);
  const errorOf = (format: RenderFormat): number => controlError(interpolator, sine, frames, format, lookahead, rate);
  const settled = taps - 2 + span;
  // The smallest error: every condition of the release is hardest there, so the start holds
  // for every format. The held need is zero only if even the largest error leaves the steady
  // peak below the ceiling; otherwise it may exceed steady by all but ρ', σ and t of the error.
  const smallest = Math.min(...RENDER_FORMATS.map(errorOf)) + margin;
  const excess = heldExcessOf(steady, peak, largestEstimateError(interpolator, sine, frames), smallest, rate, lookahead);
  const decayed = released(onset, steady, smallest, rate, settled, lookahead, excess);
  const delay = lookahead + delayOf(interpolator);
  const start = settled - 1 + Math.max(decayed, 1) + lookahead - 1;
  // A case ending before its start: its length is the cause, not the fit.
  if (frames < start) {
    return `it cannot be measured from frame ${String(start)}, where the limiter has settled: the case ends at frame ${String(frames)}, before it`;
  }
  const measured = Math.min(frames - start, MAX_FRAMES);
  const conditioning = sineFitConditioning(frequency, rate, measured);
  if (conditioning instanceof MeasureError) {
    return `it cannot be measured from frame ${String(start)}, where the limiter has settled: ${conditioning.message}`;
  }
  const allowed = (format: RenderFormat): Allowance => allowance(within, sine, errorOf(format), margin, frames, format);
  const allowances = { binary64: allowed("binary64"), "binary64-as-binary32": allowed("binary64-as-binary32"), binary32: allowed("binary32") };
  if (!RENDER_FORMATS.every((format) => hasMargin((within.lowest + within.highest) / 2, limitedError(within, allowances[format]), conditioning))) {
    return "its range leaves the fundamental no margin to be measured";
  }
  return { rate, frequency, latency: delay, start, within, onset, steady, allowances };
}

/** The verdict on one limited channel: its problems, or the fundamental of its sine fit and its THD+N. */
export type Limited = { readonly problems: readonly string[] } | { readonly fundamental: number; readonly thdPlusN: number };

/**
 * Holds the measurements of a limited channel to `within` and its allowance `allowed`: the
 * fundamental of its sine fit, between the range's ends moved by the allowance as the sine fit carries it
 * (`√(2(1 + ρ))/(1 - ρ)` times an error per sample, `ρ` the fit's conditioning, "Bounds for
 * a sine") and by the fit's floor, and its THD+N at most that of a sine within
 * {@link limitedError} of the sine of the middle gain.
 */
export function holdLimited(levels: Measurements, within: Range, allowed: Allowance): Limited {
  const problems: string[] = [];
  const fundamental = levels.fundamental;
  const rho = levels.sine.conditioning;
  const carried = Math.sqrt(2 * (1 + rho)) / (1 - rho);
  const lowest = within.lowest - carried * allowed.below - levels.sine.floor;
  const highest = within.highest + carried * allowed.above + levels.sine.floor;
  if (!(fundamental <= highest && fundamental >= lowest)) {
    problems.push(`fundamental ${String(fundamental)}, not between ${String(lowest)} and ${String(highest)}`);
  }
  const bounds = sineBounds((within.highest + within.lowest) / 2, limitedError(within, allowed), levels);
  if (bounds === null) {
    problems.push("its range leaves the fundamental no margin to be measured");
  } else if (!(levels.thdPlusN <= bounds.thdPlusN)) {
    problems.push(`THD+N ${String(levels.thdPlusN)} dB, above ${String(bounds.thdPlusN)} dB`);
  }
  return problems.length > 0 ? { problems } : { fundamental, thdPlusN: levels.thdPlusN };
}

/**
 * Why `samples` are not silence, exactly (+0), over their first `frames` frames, the
 * latency of a protected output stage, whose delay starts empty; null when they are.
 */
export function unsilenced(samples: readonly number[], frames: number): string | null {
  return samples.slice(0, frames).every((sample) => Object.is(sample, 0)) ? null : `not silent over its latency, ${String(frames)} frames`;
}

/**
 * The largest sample a limited render of `format` may give at the default ceiling: the
 * engine gives every sample at or below its ceiling, with no slack, its ceiling rounded
 * toward zero in the format given (`spec/measurements.md`, "The true-peak limiter"). The
 * engine's ceiling lies within `3u` of `10^(-1/20)`, the oracle's within `2u` (`u = 2^-53`),
 * so the engine's is at most the oracle's times `1 + 5u` to first order; `1 + 6u`, exact in
 * binary64, also covers the product's rounding. In binary32, that bound rounded toward zero,
 * since rounding toward zero keeps the order: the binary32 ceiling of a larger amplitude is
 * never smaller.
 */
export function peakCeiling(format: RenderFormat): number {
  const bound = ceiling() * (1 + 6 * UNIT);
  if (format === "binary64") {
    return bound;
  }
  return towardZero32(bound);
}

/** Four bytes, to step the magnitude of a binary32 by one unit in the last place through its bits. */
const BINARY32_BITS = new DataView(new ArrayBuffer(4));

/** `value`, finite, rounded to binary32 toward zero: the nearest, one step nearer zero when it lies farther. */
export function towardZero32(value: number): number {
  const nearest = Math.fround(value);
  if (!(Math.abs(nearest) > Math.abs(value))) {
    return nearest;
  }
  // A magnitude one unit lower: the bits below the sign one fewer, whatever the sign.
  BINARY32_BITS.setFloat32(0, nearest);
  BINARY32_BITS.setUint32(0, BINARY32_BITS.getUint32(0) - 1);
  return BINARY32_BITS.getFloat32(0);
}

/**
 * Why a sample of `samples`, a limited render of `format`, lies above {@link peakCeiling}
 * (the first such, by its frame and value), or null when none does: the limiter's promise
 * checked sample by sample, independently of any sine, for every channel of a protected
 * output, a measured one or not.
 */
export function aboveCeiling(samples: readonly number[], format: RenderFormat): string | null {
  const most = peakCeiling(format);
  const frame = samples.findIndex((sample) => !(Math.abs(sample) <= most));
  return frame < 0 ? null : `sample ${String(frame)} (${String(samples[frame])}) above the ceiling, at most ${String(most)}`;
}

/**
 * Judges one channel of a render of `format` by its `plan` ({@link limitedPlan}): its first
 * `plan.latency` frames are silence, exactly ({@link unsilenced}); no sample lies above the
 * ceiling ({@link aboveCeiling}); from `plan.start` on, its measurements hold to the plan's
 * range and allowance ({@link holdLimited}).
 */
export function judgeLimited(samples: readonly number[], plan: LimitedPlan, format: RenderFormat): Limited {
  const noise = unsilenced(samples, plan.latency);
  if (noise !== null) {
    return { problems: [noise] };
  }
  const above = aboveCeiling(samples, format);
  const peak = above === null ? [] : [above];
  let levels;
  try {
    levels = measure(Float64Array.from(samples.slice(plan.start, plan.start + MAX_FRAMES)), plan.rate, plan.frequency);
  } catch (error) {
    // A MeasureError, or any other: a channel that cannot be measured fails its case.
    return { problems: [...peak, `cannot be measured: ${String(error)}`] };
  }
  const held = holdLimited(levels, plan.within, plan.allowances[format]);
  if ("problems" in held) {
    return { problems: [...peak, ...held.problems] };
  }
  return peak.length > 0 ? { problems: peak } : held;
}
