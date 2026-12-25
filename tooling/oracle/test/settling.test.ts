import { describe, expect, test } from "vitest";
import { RENDER_FORMATS } from "../src/format.ts";
import { limitedPlan, needMargin, type LimitedPlan } from "../src/limited.ts";
import { PROBE, REFUSALS, REFUSAL_KINDS, SCHEME, TAIL, asRecord, chosen, isFewest, kindOf, matrixRates, planOf, readVectors, settlingVectors, vectorOf, vectorsText, type Chosen, type SettlingInput, type SettlingPlan } from "../src/settling.ts";
import { cablesOf, type Sine } from "../src/signal.ts";

/** The rates of the test matrix, as literals (`conformance/test-matrix.json`, read whole by the vectors' test). */
const RATES = [8000, 11_025, 16_000, 22_050, 44_100, 48_000, 96_000, 384_000];

/** The cases `chosen` gives for {@link RATES}, by name. */
const BY_NAME = new Map(chosen(RATES).map((choice) => [choice.name, choice] as const));

/** The case `chosen` gives the name `name`. */
function named(name: string): Chosen {
  const found = BY_NAME.get(name);
  if (found === undefined) {
    throw new TypeError(`no case ${name}`);
  }
  return found;
}

/** A case of 48 kHz with the standard detector and a lookahead of 1.5 ms, of `frames` frames. */
function input48k(frequency: number, amplitude: number, phase: number, frames: number): SettlingInput {
  return { rate: 48_000, detector: "standard", lookahead_ms: 1.5, frequency, amplitude, phase, frames };
}

describe("the limited-settling vectors' generator", () => {
  test("chooses for each detector its lowest case at the phase of a grid of 4,096 that leaves the least margin a frame before the start", () => {
    // The phases the probe of 2026-12-25 found (light review of catch-up run 10's fixes,
    // the third finding of reviewer L3), each at the rate whose lowest case leaves the least.
    expect(named("16000-standard-window-edge-5ms").input).toStrictEqual({ rate: 16_000, detector: "standard", lookahead_ms: 5, frequency: 196, amplitude: 2, phase: (2 * Math.PI * 3977) / 4096 });
    expect(named("384000-precise-window-edge-0.5ms").input).toStrictEqual({ rate: 384_000, detector: "precise", lookahead_ms: 0.5, frequency: 1980, amplitude: 1, phase: (2 * Math.PI * 1793) / 4096 });
    expect(named("44100-mastering-window-edge-0.5ms").input).toStrictEqual({ rate: 44_100, detector: "mastering", lookahead_ms: 0.5, frequency: 1838, amplitude: 1, phase: (2 * Math.PI * 4085) / 4096 });
  });

  test("chooses the conformance case's sum of four cables, its amplitude their count", () => {
    expect(named("48000-precise-from-4-cables-1.5ms").input).toStrictEqual({ rate: 48_000, detector: "precise", lookahead_ms: 1.5, frequency: 1000, amplitude: 4, phase: 0, cables: 4 });
  });

  test("plans a sine summed from cables with the sum's bound, one of its amplitude with one sine's", () => {
    const single = { rate: 48_000, detector: "precise", lookahead_ms: 1.5, frequency: 1000, amplitude: 4, phase: 0, frames: 4800 } as const;
    const output = { mode: "protected", lookahead: 1.5, detector: "precise" } as const;
    const plan = (sine: Sine): unknown => {
      const planned = limitedPlan(output, 48_000, 4800, sine, needMargin(output, 48_000));
      if (typeof planned === "string") {
        return planned;
      }
      const { start, latency, frequency, within, onset, steady, allowances } = planned;
      return { start, latency, frequency, within, onset, steady, allowances };
    };
    const summed = planOf({ ...single, cables: cablesOf(4) });
    expect(summed).toStrictEqual(plan({ frequency: 1000, phase: 0, cables: cablesOf(4) }));
    expect(planOf(single)).toStrictEqual(plan({ frequency: 1000, amplitude: 4, phase: 0 }));
    // The sum's bound is wider: its start the same, each allowance of each format wider.
    const typed = (sine: Sine): LimitedPlan => {
      const planned = limitedPlan(output, 48_000, 4800, sine, needMargin(output, 48_000));
      if (typeof planned === "string") {
        throw new Error(planned);
      }
      return planned;
    };
    const wide = typed({ frequency: 1000, phase: 0, cables: cablesOf(4) });
    const one = typed({ frequency: 1000, amplitude: 4, phase: 0 });
    expect(wide.start).toBe(one.start);
    const narrower = RENDER_FORMATS.flatMap((format) => (["below", "above"] as const).filter((side) => !(wide.allowances[format][side] > one.allowances[format][side])).map((side) => `${format} ${side}`));
    expect(narrower).toStrictEqual([]);
  });

  test("chooses three sines per rate and detector, the five slow releases, a sum of cables, then one refusal of each kind and one ending before it settles, each named once", () => {
    const all = chosen(RATES);
    expect(all).toHaveLength(RATES.length * 3 * 3 + 3 + 5 + 1 + 6);
    expect(BY_NAME.size).toBe(all.length);
    expect(all.slice(-12).map((choice) => [choice.name, choice.frames])).toStrictEqual([
      ["48000-standard-slow-release-from-its-peak-1.5ms", undefined],
      ["48000-standard-slow-release-above-steady-from-its-peak-1.5ms", undefined],
      ["8000-mastering-slow-release-above-steady-from-its-peak-5ms", undefined],
      ["44100-precise-slow-release-from-its-peak-1.5ms", undefined],
      ["44100-precise-slow-release-above-steady-from-its-peak-1.5ms", undefined],
      ["48000-precise-from-4-cables-1.5ms", undefined],
      ["refused-dc", 4000],
      ["refused-nyquist", 4000],
      ["refused-period", 4000],
      ["refused-measure", 156],
      ["refused-ends-before-it-settles", 4000],
      ["refused-margin", 4000],
    ]);
    expect(all.slice(0, -6).filter((choice) => choice.frames !== undefined)).toStrictEqual([]);
    // 0.875, 0.890625 (57/64), 0.90625 (29/32) and 0.884765625 (453/512) are exact in binary32, as every rendered input is.
    expect(named("48000-standard-slow-release-from-its-peak-1.5ms").input).toStrictEqual({ rate: 48_000, detector: "standard", lookahead_ms: 1.5, frequency: 1000, amplitude: 0.875, phase: Math.PI / 2 });
    expect(named("48000-standard-slow-release-above-steady-from-its-peak-1.5ms").input).toStrictEqual({ rate: 48_000, detector: "standard", lookahead_ms: 1.5, frequency: 1000, amplitude: 0.890625, phase: Math.PI / 2 });
    expect(named("8000-mastering-slow-release-above-steady-from-its-peak-5ms").input).toStrictEqual({ rate: 8000, detector: "mastering", lookahead_ms: 5, frequency: 1000, amplitude: 0.90625, phase: Math.PI / 2 });
    expect(named("44100-precise-slow-release-from-its-peak-1.5ms").input).toStrictEqual({ rate: 44_100, detector: "precise", lookahead_ms: 1.5, frequency: 1000, amplitude: 0.875, phase: Math.PI / 2 });
    expect(named("44100-precise-slow-release-above-steady-from-its-peak-1.5ms").input).toStrictEqual({ rate: 44_100, detector: "precise", lookahead_ms: 1.5, frequency: 1000, amplitude: 0.884765625, phase: Math.PI / 2 });
  });

  test.each([
    ["8000-standard-lowest-0.5ms", 0.5, 1334, 0.5, 1],
    ["8000-standard-near-nyquist-1.5ms", 1.5, 3440, 4, 0],
    ["8000-standard-from-its-peak-5ms", 5, 1040, 1, Math.PI / 2],
    // 0.13 of the rate is 1,040 Hz, whose period does not fit a 0.5 ms window of 6 frames.
    ["8000-precise-from-its-peak-0.5ms", 0.5, 1334, 1, Math.PI / 2],
    ["8000-mastering-lowest-5ms", 5, 191, 0.5, 1],
    ["96000-standard-lowest-0.5ms", 0.5, 1920, 0.5, 1],
    ["96000-precise-lowest-1.5ms", 1.5, 658, 0.5, 1],
    ["96000-precise-from-its-peak-0.5ms", 0.5, 12_480, 1, Math.PI / 2],
    ["384000-standard-lowest-0.5ms", 0.5, 1980, 1, 1],
    ["384000-mastering-from-its-peak-5ms", 5, 49_920, 1, Math.PI / 2],
  ])("chooses %s as the selection rules give it", (name, lookahead, frequency, amplitude, phase) => {
    expect(named(name).input).toStrictEqual({ rate: Number(name.split("-")[0]), detector: name.split("-")[1], lookahead_ms: lookahead, frequency, amplitude, phase });
  });

  test("holds the lowest frequency's window to 256 frames, narrowing its lookahead where a longer one would not fit", () => {
    // At 96 kHz, 5 ms is a window of 482 frames: 1.5 ms, 146; at 384 kHz, 1.5 ms is 578: 0.5 ms, 194.
    expect(named("96000-mastering-lowest-1.5ms").input.lookahead_ms).toBe(1.5);
    expect(named("384000-precise-lowest-0.5ms").input.lookahead_ms).toBe(0.5);
    expect([...BY_NAME.keys()].filter((name) => /^(96000|384000)-.*-lowest-5ms$/u.test(name))).toStrictEqual([]);
  });

  /**
   * The most plans a search may ask ({@link vectorOf}): the probe and its start plus the tail,
   * 8 steps upward by doubled gaps (`TAIL·2^8 > PROBE`) and 20 of bisection (`2^20 > PROBE`),
   * asserted where the budget is used. A search asking more fails at once, a mutant that loops
   * among them, rather than running until a time limit.
   */
  const BUDGET = 2 + 8 + 20;

  /**
   * A plan that starts at `startOf(frames)`, every other field fixed, or that is refused once
   * `refusedFrom` frames are asked after the probe; past {@link BUDGET} plans, an error.
   */
  const startingAt =
    (startOf: (frames: number) => number, seen: number[], refusedFrom = Number.POSITIVE_INFINITY) =>
    (input: SettlingInput): SettlingPlan => {
      seen.push(input.frames);
      if (seen.length > BUDGET) {
        throw new Error(`more than ${String(BUDGET)} plans asked`);
      }
      if (seen.length > 1 && input.frames >= refusedFrom) {
        return { refused: "not-measurable" };
      }
      return { start: startOf(input.frames), latency: 7, frequency: input.frequency, within: { lowest: 0.5, highest: 0.5 }, onset: 0, steady: 0, allowances: {} };
    };

  test("asks at most its budget of plans, derived from the tail and the probe", () => {
    expect(TAIL * 2 ** 8).toBeGreaterThan(PROBE);
    expect(2 ** 20).toBeGreaterThan(PROBE);
    expect(BUDGET).toBe(30);
  });

  test("takes the probe's own plan when its start plus the tail is the probe, asking it once", () => {
    // A start whose tail ends exactly at the probe: the fewest frames that hold it are the
    // probe's, whatever the counts below it say, and its plan is already asked.
    const seen: number[] = [];
    const vector = vectorOf(named("8000-standard-lowest-0.5ms"), startingAt(() => PROBE - TAIL, seen));
    expect(vector.input.frames).toBe(PROBE);
    expect("start" in vector.plan ? vector.plan.start : vector.plan).toBe(PROBE - TAIL);
    expect(seen).toStrictEqual([PROBE]);
  });

  test("never asks a plan at or past the probe after it, the probe holding the case's end", () => {
    // A start that holds over the probe and over no count below it but the last before it,
    // every plan at or past the probe after it refused: the next count up from the start plus
    // the tail is the probe itself, which the search must not ask again.
    const startOf = (frames: number): number => (frames < PROBE ? PROBE - 2 * TAIL + 1 : PROBE - 2 * TAIL);
    const seen: number[] = [];
    const vector = vectorOf(named("8000-standard-lowest-0.5ms"), startingAt(startOf, seen, PROBE));
    // The fewest frames that hold it, by a scan apart.
    let fewest = PROBE - TAIL;
    while (startOf(fewest) + TAIL > fewest) {
      fewest += 1;
    }
    expect(fewest).toBe(995_905);
    expect(vector.input.frames).toBe(fewest);
    // The probe, its start plus the tail, then a bisection up to the probe.
    expect(seen).toStrictEqual([1_000_000, 995_904, 997_952, 996_928, 996_416, 996_160, 996_032, 995_968, 995_936, 995_920, 995_912, 995_908, 995_906, 995_905]);
  });

  test("renders a case past its start by the tail, found from a plan over the probe's frames", () => {
    const seen: number[] = [];
    const vector = vectorOf(named("8000-standard-lowest-0.5ms"), startingAt(() => 123, seen));
    // A start that does not move: the start plus the tail, the fewest frames that hold it.
    expect(vector.input.frames).toBe(123 + TAIL);
    expect(vector.name).toBe("8000-standard-lowest-0.5ms");
    expect(seen).toStrictEqual([PROBE, 123 + TAIL]);
  });

  test("finds the fewest frames holding a start that moves later with fewer frames", () => {
    // A start that falls as the frames grow, as a plan's does: the fewest frames holding it, by
    // a scan apart.
    const startOf = (frames: number): number => 30_000 + Math.floor(2e9 / frames);
    const seen: number[] = [];
    const vector = vectorOf(named("8000-standard-lowest-0.5ms"), startingAt(startOf, seen));
    let fewest = startOf(PROBE) + TAIL;
    while (startOf(fewest) + TAIL > fewest) {
      fewest += 1;
    }
    expect(vector.input.frames).toBe(fewest);
    expect(fewest).toBe(64_908);
    expect(vector.plan).toStrictEqual(startingAt(startOf, [])({ ...vector.input }));
    // The probe, the start plus the tail, upward by doubled gaps until one holds, then a
    // bisection of the last gap.
    expect(seen).toStrictEqual([1_000_000, 36_096, 40_192, 48_384, 64_768, 97_536, 81_152, 72_960, 68_864, 66_816, 65_792, 65_280, 65_024, 64_896, 64_960, 64_928, 64_912, 64_904, 64_908, 64_906, 64_907]);
    // Every plan after the probe fits a short signal: none asks more than twice the fewest
    // frames, as an upward search by doubling gaps does, where a bisection from the probe would
    // ask hundreds of thousands.
    expect(seen.slice(1).filter((frames) => frames > 2 * fewest)).toStrictEqual([]);
    // And every count after the start plus the tail lies above it: the search only goes up.
    expect(seen.slice(2).filter((frames) => frames <= startOf(PROBE) + TAIL)).toStrictEqual([]);
  });

  test("judges a case by its fewest frames, a start that jumps past its frames less the tail included", () => {
    // 700 Hz at 48 kHz from its peak, amplitude 0.8 (found by a scan of the grid around the
    // slow-release cases, 2026-12-17): its fewest frames hold its start plus the tail with a
    // frame to spare, since one frame fewer starts later, so its frames are not its start plus
    // the tail, which the judge must not require.
    const choice: Chosen = { name: "jump", input: { rate: 48_000, detector: "standard", lookahead_ms: 1.5, frequency: 700, amplitude: 0.8, phase: Math.PI / 2 }, frames: undefined };
    const vector = vectorOf(choice, planOf);
    expect(vector.input.frames).toBe(65_784);
    expect(vector.plan).toStrictEqual(planOf(vector.input));
    expect("start" in vector.plan ? vector.plan.start : vector.plan).toBe(61_687);
    expect(isFewest(vector.input, planOf)).toBe(true);
    // One frame more holds but is not the fewest; one fewer does not hold.
    expect(isFewest({ ...vector.input, frames: 65_785 }, planOf)).toBe(false);
    expect(isFewest({ ...vector.input, frames: 65_783 }, planOf)).toBe(false);
    // A refusal holds nothing.
    expect(isFewest(input48k(48_000, 1, 0, 4000), planOf)).toBe(false);
    // Each judgement plans a long signal twice, slow under Stryker's instrumentation: given its time.
  }, 60_000);

  test("refuses a case whose probe does not hold its start plus the tail", () => {
    expect(() => vectorOf(named("8000-standard-lowest-0.5ms"), startingAt(() => PROBE, []))).toThrow(
      new RangeError(`8000-standard-lowest-0.5ms: ${String(PROBE)} frames do not hold its start plus ${String(TAIL)}`),
    );
  });

  test("keeps a refusal over the probe's frames, and a fixed case's frames", () => {
    const seen: number[] = [];
    const refuse = (input: SettlingInput): SettlingPlan => {
      seen.push(input.frames);
      return { refused: "no-margin" };
    };
    expect(vectorOf(named("8000-standard-lowest-0.5ms"), refuse)).toStrictEqual({ name: "8000-standard-lowest-0.5ms", input: { ...named("8000-standard-lowest-0.5ms").input, frames: PROBE }, plan: { refused: "no-margin" } });
    expect(vectorOf(named("refused-measure"), refuse).input.frames).toBe(156);
    expect(seen).toStrictEqual([PROBE, 156]);
  });

  test("plans each refusal of its own kind with the oracle", () => {
    expect([
      planOf(input48k(48_000, 1, 0, 4000)),
      planOf(input48k(500, 1, 0, 4000)),
      planOf(input48k(1000, 1, 0, 156)),
      planOf(input48k(1000, 2 ** -126, 0, 4000)),
    ]).toStrictEqual([{ refused: "not-between-dc-and-nyquist" }, { refused: "period-exceeds-window" }, { refused: "not-measurable" }, { refused: "no-margin" }]);
  });

  test("tells each refusal by its opening words, and no other", () => {
    expect(REFUSAL_KINDS).toStrictEqual(Object.keys(REFUSALS));
    expect(REFUSAL_KINDS).toStrictEqual(["not-between-dc-and-nyquist", "period-exceeds-window", "not-measurable", "no-margin"]);
    expect(kindOf("the sine, folded to 0 Hz, is not between DC and Nyquist")).toBe("not-between-dc-and-nyquist");
    expect(() => kindOf("its onset needs a reduction of 2")).toThrow(new TypeError("a refusal of no known kind: its onset needs a reduction of 2"));
    expect(kindOf("it cannot be measured from frame 3")).toBe("not-measurable");
    expect(kindOf("its range leaves the fundamental no margin to be measured")).toBe("no-margin");
    expect(kindOf("a period of the sine (96 frames) does not fit the limiter's window (74 frames)")).toBe("period-exceeds-window");
    expect(() => kindOf("an unknown refusal")).toThrow(new TypeError("a refusal of no known kind: an unknown refusal"));
  });

  test("writes the file as two-space JSON of its scheme and the oracle's most cables, with a final newline", () => {
    const vector = { name: "a", input: input48k(1000, 1, 0, 4000), plan: { refused: "no-margin" } } as const;
    expect(SCHEME).toBe("limited-settling/2");
    expect(vectorsText([vector])).toBe(`{\n  "scheme": "limited-settling/2",\n  "max_cables": 64,\n  "vectors": [\n    {\n      "name": "a",\n      "input": {\n        "rate": 48000,\n        "detector": "standard",\n        "lookahead_ms": 1.5,\n        "frequency": 1000,\n        "amplitude": 1,\n        "phase": 0,\n        "frames": 4000\n      },\n      "plan": {\n        "refused": "no-margin"\n      }\n    }\n  ]\n}\n`);
  });

  test("reads the rates of a test matrix, and refuses what holds none", () => {
    expect(matrixRates({ sample_rates: [8000, 384_000] })).toStrictEqual([8000, 384_000]);
    expect(() => matrixRates(null)).toThrow(new TypeError("the test matrix holds no list of sample_rates"));
    expect(() => matrixRates({})).toThrow(new TypeError("the test matrix holds no list of sample_rates"));
    expect(() => matrixRates({ sample_rates: [] })).toThrow(new TypeError("the test matrix holds no list of sample_rates"));
    expect(() => matrixRates({ sample_rates: "8000" })).toThrow(new TypeError("the test matrix holds no list of sample_rates"));
    expect(() => matrixRates({ sample_rates: [8000.5] })).toThrow(new TypeError("the test matrix holds a sample rate that is not a whole positive number: 8000.5"));
    expect(() => matrixRates({ sample_rates: [0] })).toThrow(new TypeError("the test matrix holds a sample rate that is not a whole positive number: 0"));
    expect(() => matrixRates({ sample_rates: ["8000"] })).toThrow(new TypeError("the test matrix holds a sample rate that is not a number: string"));
    expect(() => matrixRates({ sample_rates: [8000, null] })).toThrow(new TypeError("the test matrix holds a sample rate that is not a number: object"));
    expect(() => matrixRates({ sample_rates: [-8000] })).toThrow(new TypeError("the test matrix holds a sample rate that is not a whole positive number: -8000"));
    expect(() => matrixRates({ sample_rates: [2 ** 53] })).toThrow(new TypeError("the test matrix holds a sample rate that is not a whole positive number: 9007199254740992"));
    expect(() => matrixRates(5)).toThrow(new TypeError("the test matrix holds no list of sample_rates"));
    expect(() => matrixRates("sample_rates")).toThrow(new TypeError("the test matrix holds no list of sample_rates"));
  });

  test("tells an object from a primitive or null", () => {
    const object = { sample_rates: [8000] };
    const list: unknown[] = [];
    expect(asRecord(object)).toBe(object);
    expect(asRecord(list)).toBe(list);
    expect([null, undefined, "x", 5, true].map(asRecord)).toStrictEqual([undefined, undefined, undefined, undefined, undefined]);
  });

  test("holds a window of exactly the lowest window's frames, and narrows one frame past it", () => {
    // A window is the lookahead's frames plus 2: at 50,800 Hz, 5 ms is 254 frames, a window of
    // 256; at 169,333 Hz, 1.5 ms is 254 frames (253.9995 rounded), a window of 256; at
    // 169,667 Hz, 255 frames (254.5005 rounded), a window of 257.
    const lowest = (rate: number): readonly string[] => chosen([rate]).filter((choice) => choice.name.includes("-lowest-")).map((choice) => choice.name);
    expect(lowest(50_800)).toStrictEqual(["50800-standard-lowest-0.5ms", "50800-precise-lowest-1.5ms", "50800-mastering-lowest-5ms"]);
    expect(lowest(169_333)).toStrictEqual(["169333-standard-lowest-0.5ms", "169333-precise-lowest-1.5ms", "169333-mastering-lowest-1.5ms"]);
    expect(lowest(169_667)).toStrictEqual(["169667-standard-lowest-0.5ms", "169667-precise-lowest-0.5ms", "169667-mastering-lowest-0.5ms"]);
  });

  // Each plan scans the under-read and conditions a fit, and each case's fewest frames are found by
  // `vectorOf`'s upward search from its start plus the tail, by doubled gaps and then a bisection
  // of the last: at most one plan past the probe for a start that does not move, and for a slow
  // release up to the budget the generator's test derives; slow under Stryker's instrumentation,
  // given its time.
  test("writes, for one rate, its nine cases, the five slow releases, the sum of cables and the six refusals, each planned by the oracle and read back as written", () => {
    const vectors = readVectors(settlingVectors({ sample_rates: [8000] }));
    const names = vectors.map((vector): unknown => (typeof vector === "object" && vector !== null ? Reflect.get(vector, "name") : undefined));
    expect(names).toStrictEqual([
      "8000-standard-lowest-0.5ms",
      "8000-standard-near-nyquist-1.5ms",
      "8000-standard-from-its-peak-5ms",
      "8000-precise-lowest-1.5ms",
      "8000-precise-near-nyquist-5ms",
      "8000-precise-from-its-peak-0.5ms",
      "8000-mastering-lowest-5ms",
      "8000-mastering-near-nyquist-0.5ms",
      "8000-mastering-from-its-peak-1.5ms",
      "48000-standard-slow-release-from-its-peak-1.5ms",
      "48000-standard-slow-release-above-steady-from-its-peak-1.5ms",
      "8000-mastering-slow-release-above-steady-from-its-peak-5ms",
      "44100-precise-slow-release-from-its-peak-1.5ms",
      "44100-precise-slow-release-above-steady-from-its-peak-1.5ms",
      "48000-precise-from-4-cables-1.5ms",
      "refused-dc",
      "refused-nyquist",
      "refused-period",
      "refused-measure",
      "refused-ends-before-it-settles",
      "refused-margin",
    ]);
  }, 60_000);
});
