/**
 * The generator of the shared limited-settling vectors (`spec/limited-settling-vectors.json`,
 * whose layout and selection `spec/measurements.md` gives under "Limited-settling vectors"):
 * the cases chosen from the rates of the test matrix, and the oracle's plan of each, written
 * as the file holds them. `node src/bin.ts settling-vectors <test matrix>` prints the file.
 */

import { inTurn } from "@poyetik/config/playwright";
import { DETECTORS, LOOKAHEAD_MS } from "./inputs.ts";
import { framesOf, limitedPlan, needMargin, type Detector } from "./limited.ts";
import { MAX_CABLES, cablesOf, type Cables, type Sine } from "./signal.ts";

/** The scheme the file names. */
export const SCHEME = "limited-settling/2";

/** The frames a case renders past its plan's start. */
export const TAIL = 4096;

/** The frames a case's first plan is derived over, to find its start: more than any start. */
export const PROBE = 1_000_000;

/** The largest window, in frames, the lowest frequency's case scans a whole period of. */
export const LOWEST_WINDOW = 256;

/** The lookaheads the cases take in turn, in milliseconds. */
export const LOOKAHEADS = [LOOKAHEAD_MS.lowest, 1.5, LOOKAHEAD_MS.highest] as const;

/** The amplitudes the lowest frequency's cases take in turn across the rates. */
export const LOWEST_AMPLITUDES = [0.5, 1, 2] as const;

/** A case: a sine through the limiter, as the file writes its input. */
export interface SettlingInput {
  /** The sample rate, in hertz. */
  readonly rate: number;
  /** The detector. */
  readonly detector: Detector;
  /** The lookahead and its maximum, in milliseconds. */
  readonly lookahead_ms: number;
  /** The sine's frequency, in hertz. */
  readonly frequency: number;
  /** The sine's amplitude. */
  readonly amplitude: number;
  /** The sine's phase at frame 0, in radians. */
  readonly phase: number;
  /** How many full-scale sines it is summed from, one per cable, its amplitude their count; absent for one sine. */
  readonly cables?: Cables;
  /** The frames rendered. */
  readonly frames: number;
}

/** A case chosen: its name, its input but its frames, and its frames when they are fixed (a refusal's). */
export interface Chosen {
  /** Its name, unique. */
  readonly name: string;
  /** Its input, but its frames. */
  readonly input: Omit<SettlingInput, "frames">;
  /** Its frames, fixed; `undefined` for a case rendered past its start ({@link TAIL}). */
  readonly frames: number | undefined;
}

/** Each kind of refusal a vector may name, and the words the oracle's refusal of that kind opens with. */
export const REFUSALS = {
  "not-between-dc-and-nyquist": "the sine, folded to ",
  "period-exceeds-window": "a period of the sine (",
  "not-measurable": "it cannot be measured from frame ",
  "no-margin": "its range leaves the fundamental no margin to be measured",
} as const;

/** A kind of refusal. */
export type RefusalKind = keyof typeof REFUSALS;

/** The kinds of {@link REFUSALS}, typed, in its order. */
export const REFUSAL_KINDS: readonly RefusalKind[] = ["not-between-dc-and-nyquist", "period-exceeds-window", "not-measurable", "no-margin"];

/** A plan as the file writes it: the oracle's plan's fields, or its refusal's kind. */
export type SettlingPlan =
  | { readonly refused: RefusalKind }
  | {
      readonly start: number;
      readonly latency: number;
      readonly frequency: number;
      readonly within: unknown;
      readonly onset: number;
      readonly steady: number;
      readonly allowances: unknown;
    };

/** A vector of the file. */
export interface SettlingVector {
  /** Its name. */
  readonly name: string;
  /** Its input. */
  readonly input: SettlingInput;
  /** Its plan. */
  readonly plan: SettlingPlan;
}

/**
 * The kind of the oracle's `refusal` ({@link REFUSALS}).
 * @throws {TypeError} When it opens with the words of no kind.
 */
export function kindOf(refusal: string): RefusalKind {
  const kind = REFUSAL_KINDS.find((known) => refusal.startsWith(REFUSALS[known]));
  if (kind === undefined) {
    throw new TypeError(`a refusal of no known kind: ${refusal}`);
  }
  return kind;
}

/**
 * The oracle's plan of `input`, as the file writes it: the plan's fields, or its refusal's kind.
 * @throws {TypeError} When the oracle's refusal opens with the words of no kind ({@link kindOf}).
 * @throws {RangeError} When `limitedPlan` throws one, from the release it derives.
 */
export function planOf(input: SettlingInput): SettlingPlan {
  const output = { mode: "protected", lookahead: input.lookahead_ms, detector: input.detector } as const;
  const sine: Sine = input.cables === undefined ? { frequency: input.frequency, amplitude: input.amplitude, phase: input.phase } : { frequency: input.frequency, phase: input.phase, cables: input.cables };
  const plan = limitedPlan(output, input.rate, input.frames, sine, needMargin(output, input.rate));
  if (typeof plan === "string") {
    return { refused: kindOf(plan) };
  }
  const { start, latency, frequency, within, onset, steady, allowances } = plan;
  return { start, latency, frequency, within, onset, steady, allowances };
}

/** `value` as an object, `undefined` when it is none (a primitive or `null`). */
export function asRecord(value: unknown): object | undefined {
  return typeof value === "object" && value !== null ? value : undefined;
}

/**
 * The rate and the phase's index `k` on the grid {@link EDGE_GRID} of each detector's
 * window-edge case: its lowest case's sine, whose period exceeds the window minus one, at the
 * phase a probe of 2026-12-25 over that grid found to leave the least margin a frame before the
 * start among those whose onset needs no more than the steady sine (`j = 0`), where the start is
 * `T1 + L - 1` and the former start, `T1 + L - 2`, read a window short of a whole steady sine,
 * at the rate whose lowest case leaves the least. Literals of that probe, which no test reruns
 * yet (#24 step 333).
 */
export const WINDOW_EDGES = {
  standard: { rate: 16_000, k: 3977 },
  precise: { rate: 384_000, k: 1793 },
  mastering: { rate: 44_100, k: 4085 },
} as const satisfies Record<Detector, { readonly rate: number; readonly k: number }>;

/** The grid of phases {@link WINDOW_EDGES} indexes: phase `2πk / EDGE_GRID`. */
export const EDGE_GRID = 4096;

/**
 * The cases of the file for `rates`, in its order: at each rate, for each detector, the lowest
 * whole frequency whose period fits the window (its lookahead held so that the window is at
 * most {@link LOWEST_WINDOW} frames), then, at the rate {@link WINDOW_EDGES} names for that
 * detector, the same sine at its window-edge phase, one at 0.43 of the rate and an amplitude of 4, and one
 * at 0.13 of the rate from its peak, at least the lowest that fits its window, the lookaheads
 * taken in turn ({@link LOOKAHEADS}); then five sines whose slow stage decides their start, 1 kHz
 * from its peak, in each of its return's regimes and through each detector: at 48 kHz and 1.5 ms,
 * at an amplitude of 0.875, where the onset needs a reduction and the steady sine none, and at
 * 0.890625, where the steady sine needs one too, the slow stage falling back to it; at 8 kHz, 5 ms
 * through the mastering detector, at 0.90625, the steady sine needing one, where the held need's
 * excess weighs most (the lookahead longest); and at 44.1 kHz, 1.5 ms through the precise
 * detector, at 0.875, the steady sine needing none, and at 0.884765625, the steady sine needing a
 * little; then a sine summed from four cables at the conformance case's parameters (48 kHz,
 * 1.5 ms through the precise detector, 1 kHz, phase 0), whose plan takes the sum's bound; then
 * one refusal of each kind, and a case whose slow stage decides a start past its end, at fixed
 * frames.
 */
export function chosen(rates: readonly number[]): readonly Chosen[] {
  const cases: Chosen[] = [];
  const spanOf = (lookahead: number, rate: number): number => framesOf(lookahead, rate) + 2;
  rates.forEach((rate, rateAt) => {
    DETECTORS.forEach((detector, detectorAt) => {
      const pick = (offset: number): number => inTurn(LOOKAHEADS, rateAt + detectorAt + offset);
      const narrower = spanOf(1.5, rate) > LOWEST_WINDOW ? LOOKAHEAD_MS.lowest : 1.5;
      const low = spanOf(pick(0), rate) > LOWEST_WINDOW ? narrower : pick(0);
      const lowest = { rate, detector, lookahead_ms: low, frequency: Math.ceil(rate / spanOf(low, rate)), amplitude: inTurn(LOWEST_AMPLITUDES, rateAt), phase: 1 };
      cases.push({ name: `${String(rate)}-${detector}-lowest-${String(low)}ms`, input: lowest, frames: undefined });
      const edge = WINDOW_EDGES[detector];
      if (edge.rate === rate) {
        cases.push({ name: `${String(rate)}-${detector}-window-edge-${String(low)}ms`, input: { ...lowest, phase: (2 * Math.PI * edge.k) / EDGE_GRID }, frames: undefined });
      }
      const high = pick(1);
      cases.push({
        name: `${String(rate)}-${detector}-near-nyquist-${String(high)}ms`,
        input: { rate, detector, lookahead_ms: high, frequency: Math.round(rate * 0.43), amplitude: 4, phase: 0 },
        frames: undefined,
      });
      const peak = pick(2);
      cases.push({
        name: `${String(rate)}-${detector}-from-its-peak-${String(peak)}ms`,
        input: { rate, detector, lookahead_ms: peak, frequency: Math.max(Math.round(rate * 0.13), Math.ceil(rate / spanOf(peak, rate))), amplitude: 1, phase: Math.PI / 2 },
        frames: undefined,
      });
    });
  });
  const refused = (name: string, frequency: number, amplitude: number, phase: number, frames: number): Chosen => ({
    name,
    input: { rate: 48_000, detector: "standard", lookahead_ms: 1.5, frequency, amplitude, phase },
    frames,
  });
  cases.push(
    {
      name: "48000-standard-slow-release-from-its-peak-1.5ms",
      input: { rate: 48_000, detector: "standard", lookahead_ms: 1.5, frequency: 1000, amplitude: 0.875, phase: Math.PI / 2 },
      frames: undefined,
    },
    {
      name: "48000-standard-slow-release-above-steady-from-its-peak-1.5ms",
      input: { rate: 48_000, detector: "standard", lookahead_ms: 1.5, frequency: 1000, amplitude: 0.890625, phase: Math.PI / 2 },
      frames: undefined,
    },
    {
      name: "8000-mastering-slow-release-above-steady-from-its-peak-5ms",
      input: { rate: 8000, detector: "mastering", lookahead_ms: LOOKAHEAD_MS.highest, frequency: 1000, amplitude: 0.90625, phase: Math.PI / 2 },
      frames: undefined,
    },
    {
      name: "44100-precise-slow-release-from-its-peak-1.5ms",
      input: { rate: 44_100, detector: "precise", lookahead_ms: 1.5, frequency: 1000, amplitude: 0.875, phase: Math.PI / 2 },
      frames: undefined,
    },
    {
      name: "44100-precise-slow-release-above-steady-from-its-peak-1.5ms",
      input: { rate: 44_100, detector: "precise", lookahead_ms: 1.5, frequency: 1000, amplitude: 0.884765625, phase: Math.PI / 2 },
      frames: undefined,
    },
    {
      name: "48000-precise-from-4-cables-1.5ms",
      input: { rate: 48_000, detector: "precise", lookahead_ms: 1.5, frequency: 1000, amplitude: 4, phase: 0, cables: cablesOf(4) },
      frames: undefined,
    },
    refused("refused-dc", 48_000, 1, 0, 4000),
    refused("refused-nyquist", 72_000, 1, 1, 4000),
    refused("refused-period", 500, 1, 0, 4000),
    refused("refused-measure", 1000, 1, 0, 156),
    refused("refused-ends-before-it-settles", 1000, 0.875, Math.PI / 2, 4000),
    refused("refused-margin", 1000, 2 ** -126, 0, 4000),
  );
  return cases;
}

/**
 * The vector of `chosen`, its plan given by `plan`: at its fixed frames, a case refused over
 * {@link PROBE} frames keeping them; otherwise at the fewest frames that hold its plan's start
 * plus {@link TAIL}. A plan's start depends on the case's frames (the errors it allows grow with
 * them, and a later start follows from smaller ones): with more frames it starts no later, so a
 * case's frames hold its start plus the tail from some count on: the start over {@link PROBE}
 * frames plus the tail when that holds it (a count below it never does, as no plan of fewer
 * frames starts earlier), the probe's own plan when that count is the probe; else the first
 * count above it, by gaps of {@link TAIL} doubled each step below {@link PROBE}, that holds
 * it, or {@link PROBE} itself, already planned and holding
 * it, when none below it does (no plan at or past {@link PROBE} is asked again, so the search
 * ends whatever a plan of more frames says), then a bisection of the last gap: each plan asked
 * fits a short signal, where a bisection from {@link PROBE} would fit long ones.
 * @throws {RangeError} When {@link PROBE} frames do not hold the start plus the tail.
 * @throws {Error} Whatever `plan` throws, passed on unchanged: {@link planOf}'s TypeError and
 * RangeError, named in its doc.
 */
export function vectorOf(choice: Chosen, plan: (input: SettlingInput) => SettlingPlan): SettlingVector {
  const at = (frames: number): SettlingVector => {
    const input = { ...choice.input, frames };
    return { name: choice.name, input, plan: plan(input) };
  };
  if (choice.frames !== undefined) {
    return at(choice.frames);
  }
  const probed = at(PROBE);
  if (!("start" in probed.plan)) {
    return probed;
  }
  const holds = holdsItsTail;
  if (!holds(probed)) {
    throw new RangeError(`${choice.name}: ${String(PROBE)} frames do not hold its start plus ${String(TAIL)}`);
  }
  // A start whose tail ends at the probe: the probe's frames are the fewest, already planned.
  if (probed.plan.start + TAIL >= PROBE) {
    return probed;
  }
  // Most starts do not move: their start plus the tail holds them, one plan more.
  const first = at(probed.plan.start + TAIL);
  if (holds(first)) {
    return first;
  }
  // Upward from that count, by gaps of the tail doubled each step, so that each plan's fit
  // stays short, until one holds below the probe, or else the probe itself, which holds; then
  // a bisection of the last gap.
  let below = first.input.frames;
  let held = probed;
  for (let gap = TAIL; below + gap < PROBE; gap *= 2) {
    const next = at(below + gap);
    if (holds(next)) {
      held = next;
      break;
    }
    below = next.input.frames;
  }
  while (held.input.frames - below > 1) {
    const middle = at(Math.floor((below + held.input.frames) / 2));
    if (holds(middle)) {
      held = middle;
    } else {
      below = middle.input.frames;
    }
  }
  return held;
}

/**
 * Whether `vector`'s plan starts early enough for its frames to hold the start plus {@link TAIL};
 * a refusal holds nothing. It reads only the input and the plan, so that a caller judging frames
 * names no vector.
 */
function holdsItsTail(vector: Pick<SettlingVector, "input" | "plan">): boolean {
  return "start" in vector.plan && vector.plan.start + TAIL <= vector.input.frames;
}

/**
 * Whether `input`'s frames are the fewest that hold its start plus {@link TAIL}, as
 * {@link vectorOf} promises, each start given by `plan`: its plan over them holds it, and its
 * plan over one frame fewer does not. Not that they equal the start plus the tail: one frame
 * fewer may start later, so that the fewest frames hold the tail with frames to spare. One
 * frame fewer stands for every count below only under {@link vectorOf}'s premise, that a plan
 * of more frames starts no later: then no count below holds it either.
 */
export function isFewest(input: SettlingInput, plan: (input: SettlingInput) => SettlingPlan): boolean {
  const at = (frames: number): Pick<SettlingVector, "input" | "plan"> => {
    const counted = { ...input, frames };
    return { input: counted, plan: plan(counted) };
  };
  return holdsItsTail(at(input.frames)) && !holdsItsTail(at(input.frames - 1));
}

/**
 * The file's text for `vectors`, as it is committed: two-space JSON and a final newline, the
 * oracle's {@link MAX_CABLES} beside them, the one source of the bound every reader holds a
 * summed sine's cables to.
 */
export function vectorsText(vectors: readonly SettlingVector[]): string {
  return `${JSON.stringify({ scheme: SCHEME, max_cables: MAX_CABLES, vectors }, null, 2)}\n`;
}

/**
 * The sample rates of the test matrix `matrix` (`conformance/test-matrix.json`'s
 * `sample_rates`).
 * @throws {TypeError} When it holds no list of whole positive rates.
 */
export function matrixRates(matrix: unknown): readonly number[] {
  const record = asRecord(matrix);
  const rates: unknown = record === undefined ? undefined : Reflect.get(record, "sample_rates");
  if (!Array.isArray(rates) || rates.length === 0) {
    throw new TypeError("the test matrix holds no list of sample_rates");
  }
  return rates.map((rate: unknown) => {
    if (typeof rate !== "number") {
      throw new TypeError(`the test matrix holds a sample rate that is not a number: ${typeof rate}`);
    }
    if (!Number.isSafeInteger(rate) || rate <= 0) {
      throw new TypeError(`the test matrix holds a sample rate that is not a whole positive number: ${String(rate)}`);
    }
    return rate;
  });
}

/**
 * The file's text for the rates of the test matrix `matrix`, each plan the oracle's.
 * @throws {TypeError} When `matrix` holds no list of whole positive rates ({@link matrixRates}),
 * or a refusal of no known kind ({@link planOf}).
 * @throws {RangeError} When a case's probe does not hold its start plus the tail
 * ({@link vectorOf}), or a plan's release throws one ({@link planOf}).
 */
export function settlingVectors(matrix: unknown): string {
  return vectorsText(chosen(matrixRates(matrix)).map((choice) => vectorOf(choice, planOf)));
}

/** The command that writes the file, as a remedy names it. */
export const WRITE_COMMAND = "pnpm --filter @poyetik/oracle settling-vectors";

/**
 * The vectors of the file's `text`, read only exactly as {@link vectorsText} writes them:
 * of its scheme, the oracle's {@link MAX_CABLES}, a list of vectors, each of a name, an input
 * and a plan, laid out as the generator lays them out.
 * @throws {TypeError} When it is not, an emptied file among them, naming the command that
 * writes it.
 */
export function readVectors(text: string): readonly unknown[] {
  const refused = (why: string): TypeError => new TypeError(`spec/limited-settling-vectors.json ${why}: write it with the generator (see: ${WRITE_COMMAND})`);
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    throw refused("is not JSON");
  }
  const record = asRecord(parsed);
  if (record === undefined || Object.keys(record).join() !== "scheme,max_cables,vectors") {
    throw refused(`is not of the scheme ${SCHEME}`);
  }
  const scheme: unknown = Reflect.get(record, "scheme");
  const most: unknown = Reflect.get(record, "max_cables");
  const vectors: unknown = Reflect.get(record, "vectors");
  if (scheme !== SCHEME || !Array.isArray(vectors)) {
    throw refused(`is not of the scheme ${SCHEME}`);
  }
  if (most !== MAX_CABLES) {
    throw refused(`holds ${typeof most === "number" ? String(most) : "no number"} as the most cables, not the oracle's ${String(MAX_CABLES)}`);
  }
  const shaped = vectors.filter((vector: unknown) => {
    const fields = asRecord(vector);
    return fields !== undefined && Object.keys(fields).join() === "name,input,plan";
  });
  if (shaped.length !== vectors.length || `${JSON.stringify({ scheme, max_cables: most, vectors }, null, 2)}\n` !== text) {
    throw refused("is not laid out as the generator writes it");
  }
  return vectors;
}
