import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import { DETECTORS, LOOKAHEAD_MS } from "../src/inputs.ts";
import { REFUSALS, asRecord, chosen, isFewest, matrixRates, planOf, readVectors, type SettlingInput } from "../src/settling.ts";
import { isCables } from "../src/signal.ts";
import { inCheckout } from "@poyetik/config/checkout";
import { parseTestMatrix, testMatrix } from "@poyetik/config/matrix";

/**
 * The shared limited-settling vectors (`spec/limited-settling-vectors.json`, whose layout
 * `spec/measurements.md` gives under "Limited-settling vectors"): the oracle's plans of sines
 * through the limiter, held here to the oracle's `limitedPlan` exactly, and to the cases its generator chooses,, and by
 * `crates/audio-testkit/tests/limited_settling.rs` to the real limiter, sample by sample from
 * each start on.
 */
const TEXT = readFileSync(inCheckout("spec/limited-settling-vectors.json", new URL(import.meta.url)), "utf8");

/** The shared test matrix, whose rates the vectors sweep. */
const MATRIX: unknown = JSON.parse(readFileSync(inCheckout("conformance/test-matrix.json", new URL(import.meta.url)), "utf8"));

test("reads the rates of the test matrix as the shared reader does, its twin", () => {
  expect(matrixRates(MATRIX)).toStrictEqual(testMatrix(new URL(import.meta.url)).sampleRates);
});

/** A generator of numbers in [0, 1), seeded: the same draws on every run (mulberry32). */
function seeded(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let mixed = Math.imul(state ^ (state >>> 15), state | 1);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61);
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
}

/** The kinds of rate the twin test draws, each a value or what makes it: whole positive ones, and every kind of refusal. */
const DRAWN_RATES: readonly (readonly [string, (draw: () => number) => unknown])[] = [
  ["whole", (draw) => 1 + Math.floor(draw() * 400_000)],
  ["largest safe", () => Number.MAX_SAFE_INTEGER],
  ["unsafe", () => 2 ** 53],
  ["zero", () => 0],
  ["minus zero", () => -0],
  ["negative", (draw) => -1 - Math.floor(draw() * 1000)],
  ["fraction", (draw) => 1 + Math.floor(draw() * 1000) + 0.5],
  ["not a number", () => Number.NaN],
  ["infinite", () => Number.POSITIVE_INFINITY],
  ["text", (draw) => String(Math.floor(draw() * 1000))],
  ["null", () => null],
  ["list", () => [48_000]],
];

test("accepts and refuses the same sample rates as the shared reader, on seeded random matrices, its twin", () => {
  const draw = seeded(20_261_219);
  const kinds = new Set<string>();
  const differing: string[] = [];
  for (let run = 0; run < 2000; run += 1) {
    const count = Math.floor(draw() * 4);
    const rates = Array.from({ length: count }, () => {
      const [kind, value] = DRAWN_RATES[Math.floor(draw() * DRAWN_RATES.length)] ?? DRAWN_RATES[0] ?? ["whole", () => 1];
      kinds.add(kind);
      return value(draw);
    });
    // The other keys stay the real matrix's, which matrixRates does not read: the twins differ only in what they read.
    const drawn: unknown = draw() < 0.05 ? "48000" : rates;
    const matrix: Record<string, unknown> = { ...(typeof MATRIX === "object" && MATRIX !== null ? MATRIX : {}), sample_rates: drawn };
    const ours = ((): unknown => {
      try {
        return matrixRates(matrix);
      } catch {
        return "refused";
      }
    })();
    const shared = ((): unknown => {
      try {
        return parseTestMatrix(matrix).sampleRates;
      } catch {
        return "refused";
      }
    })();
    if (JSON.stringify(ours) !== JSON.stringify(shared)) {
      differing.push(`${JSON.stringify(drawn)}: ${JSON.stringify(ours)} against ${JSON.stringify(shared)}`);
    }
  }
  expect(differing).toStrictEqual([]);
  expect([...kinds].sort(), "every kind drawn").toStrictEqual(DRAWN_RATES.map(([kind]) => kind).sort());
});

/**
 * The relative spread allowed between a float of a plan and the vector's: V8's own sine,
 * cosine and exponential differ by an ulp between processor architectures (fused
 * multiply-adds in its C++ on aarch64), which a plan's floats carry; measured at 1.9e-15 at
 * most, the vectors written on the maintainer's Mac (aarch64) against CI's x86_64 Linux, run
 * 48299307125 of 2026-12-09 (2 of 78 vectors differing, every integer equal). 2^-40 is 480 times
 * that, until the oracle computes its own correctly rounded sine, cosine and exponential
 * (#24 step 236). The integers (starts, latencies, frequencies) are compared exactly: audio-testkit's
 * plans derived apart (`limited_plans`) hold each vector's every float within its derived bound
 * and every rounding decision clear of its boundary, on both architectures.
 */
const SPREAD = 2 ** -40;

/** Where `actual` differs from `expected`, each as `path: actual, not expected`: the same keys and strings, integers equal, other numbers within {@link SPREAD} of each other. */
function differences(actual: unknown, expected: unknown, path: string): string[] {
  if (typeof actual === "number" && typeof expected === "number") {
    const close = Number.isInteger(actual) && Number.isInteger(expected) ? actual === expected : Math.abs(actual - expected) <= SPREAD * Math.max(Math.abs(actual), Math.abs(expected));
    return close ? [] : [`${path}: ${String(actual)}, not ${String(expected)}`];
  }
  if (typeof actual === "object" && actual !== null && typeof expected === "object" && expected !== null) {
    const [have, want] = [Object.keys(actual), Object.keys(expected)];
    if (have.join() !== want.join()) {
      return [`${path}: its keys ${have.join()}, not ${want.join()}`];
    }
    return have.flatMap((key) => differences(Reflect.get(actual, key), Reflect.get(expected, key), `${path}.${key}`));
  }
  return actual === expected ? [] : [`${path}: ${String(actual)}, not ${String(expected)}`];
}

/** A field of a JSON object, `undefined` when it is not one. */
function field(json: unknown, key: string): unknown {
  return typeof json === "object" && json !== null ? Reflect.get(json, key) : undefined;
}

/** A number field. */
function num(json: unknown, key: string): number {
  const value = field(json, key);
  if (typeof value !== "number") {
    throw new TypeError(`${key} is not a number`);
  }
  return value;
}

/** A text field. */
function text(json: unknown, key: string): string {
  const value = field(json, key);
  if (typeof value !== "string") {
    throw new TypeError(`${key} is not a string`);
  }
  return value;
}

/** A list field. */
function list(json: unknown, key: string): unknown[] {
  const value = field(json, key);
  if (!Array.isArray(value)) {
    throw new TypeError(`${key} is not a list`);
  }
  return value;
}

/** A detector field. */
function detector(json: unknown): (typeof DETECTORS)[number] {
  const name = text(json, "detector");
  const found = DETECTORS.find((known) => known === name);
  if (found === undefined) {
    throw new TypeError(`no detector ${name}`);
  }
  return found;
}

/**
 * A vector's input, read as the generator writes it: a summed sine's cables a count the
 * oracle's parser accepts, from 2 to `MAX_CABLES`, whole, and its amplitude that count.
 * @throws {TypeError} When a field is missing or of another type, the cables out of that
 * range, or the amplitude not their count.
 */
function inputOf(vector: unknown): SettlingInput {
  const input = field(vector, "input");
  const read = { rate: num(input, "rate"), detector: detector(input), lookahead_ms: num(input, "lookahead_ms"), frequency: num(input, "frequency"), amplitude: num(input, "amplitude"), phase: num(input, "phase") };
  const cables = field(input, "cables");
  if (cables === undefined) {
    return { ...read, frames: num(input, "frames") };
  }
  if (!isCables(cables)) {
    throw new TypeError("a count of cables out of the parser's range");
  }
  if (read.amplitude !== cables) {
    throw new TypeError(`a summed sine's amplitude, ${String(read.amplitude)}, is not its count of cables, ${String(cables)}`);
  }
  return { ...read, cables, frames: num(input, "frames") };
}

describe("the shared limited-settling vectors", { timeout: 60_000 }, () => {
  const vectors = readVectors(TEXT);

  test("reads a summed sine's cables only from 2 to MAX_CABLES, whole, its amplitude their count", () => {
    const vector = (amplitude: number, cables: unknown): unknown => ({
      input: { rate: 48_000, detector: "precise", lookahead_ms: 1.5, frequency: 1000, amplitude, phase: 0, cables, frames: 4271 },
    });
    expect(inputOf(vector(4, 4))).toStrictEqual({ rate: 48_000, detector: "precise", lookahead_ms: 1.5, frequency: 1000, amplitude: 4, phase: 0, cables: 4, frames: 4271 });
    expect(inputOf(vector(64, 64)).cables).toBe(64);
    for (const cables of [1, 65, 2.5, "4"]) {
      expect(() => inputOf(vector(4, cables))).toThrow(new TypeError("a count of cables out of the parser's range"));
    }
    expect(() => inputOf(vector(3, 4))).toThrow(new TypeError("a summed sine's amplitude, 3, is not its count of cables, 4"));
  });

  test("hold the sum of four cables at the conformance case's parameters, the case it stands for", () => {
    // The case and its expectation, as the corpus holds them: its rate, its output's lookahead
    // and detector, and each channel's limited sine, the vector's but for the frames it takes.
    const name = "sine-1000-from-4-cables-limited-precise-at-48k";
    const conformance: unknown = JSON.parse(readFileSync(inCheckout(`conformance/cases/${name}.json`, new URL(import.meta.url)), "utf8"));
    const expectation = field(JSON.parse(readFileSync(inCheckout("conformance/expectations.json", new URL(import.meta.url)), "utf8")), name);
    const output = field(conformance, "output");
    const channels = field(expectation, "channels");
    if (!Array.isArray(channels)) {
      throw new TypeError("the expectation's channels are not a list");
    }
    const vector = vectors.find((each) => text(each, "name") === "48000-precise-from-4-cables-1.5ms");
    const { frames, ...input } = inputOf(vector);
    expect(frames).toBeGreaterThan(0);
    expect(num(expectation, "sample_rate")).toBe(num(conformance, "sample_rate"));
    expect(text(output, "mode")).toBe("protected");
    // Each channel's sine holds exactly these four keys, none the reader would drop.
    expect(channels.map((channel) => Object.keys(asRecord(field(channel, "limited")) ?? {}).sort())).toStrictEqual([["amplitude", "cables", "frequency", "phase"], ["amplitude", "cables", "frequency", "phase"]]);
    expect(channels.map((channel) => ({ rate: num(conformance, "sample_rate"), detector: text(output, "detector"), lookahead_ms: num(output, "lookahead"), frequency: num(field(channel, "limited"), "frequency"), amplitude: num(field(channel, "limited"), "amplitude"), phase: num(field(channel, "limited"), "phase"), cables: num(field(channel, "limited"), "cables") }))).toStrictEqual([input, input]);
  });

  test("are each named once", () => {
    const names = vectors.map((vector) => text(vector, "name"));
    expect(new Set(names).size).toBe(names.length);
  });

  test("reads the vectors only as the oracle's settling-vectors command writes them", () => {
    const refusal = (why: string): TypeError => new TypeError(`spec/limited-settling-vectors.json ${why}: write it with the generator (see: pnpm --filter @poyetik/oracle settling-vectors)`);
    expect(() => readVectors("")).toThrow(refusal("is not JSON"));
    expect(() => readVectors(TEXT.trimEnd())).toThrow(refusal("is not laid out as the generator writes it"));
    expect(() => readVectors(JSON.stringify(JSON.parse(TEXT)))).toThrow(refusal("is not laid out as the generator writes it"));
    expect(() => readVectors(`${JSON.stringify({ scheme: "limited-settling/1", max_cables: 64, vectors: [] }, null, 2)}\n`)).toThrow(refusal("is not of the scheme limited-settling/2"));
    expect(() => readVectors(`${JSON.stringify({ scheme: "limited-settling/2", max_cables: 64, vectors: [], more: 1 }, null, 2)}\n`)).toThrow(refusal("is not of the scheme limited-settling/2"));
    expect(() => readVectors(`${JSON.stringify({ scheme: "limited-settling/2", max_cables: 64, vectors: {} }, null, 2)}\n`)).toThrow(refusal("is not of the scheme limited-settling/2"));
    expect(() => readVectors("[]\n")).toThrow(refusal("is not of the scheme limited-settling/2"));
    expect(() => readVectors("5\n")).toThrow(refusal("is not of the scheme limited-settling/2"));
    expect(() => readVectors(`${JSON.stringify({ scheme: "limited-settling/2", max_cables: 64, vectors: [5] }, null, 2)}\n`)).toThrow(refusal("is not laid out as the generator writes it"));
    expect(() => readVectors("null\n")).toThrow(refusal("is not of the scheme limited-settling/2"));
    expect(() => readVectors(`${JSON.stringify({ scheme: "limited-settling/2", max_cables: 64, vectors: [null] }, null, 2)}\n`)).toThrow(refusal("is not laid out as the generator writes it"));
    expect(() => readVectors(`${JSON.stringify({ scheme: "limited-settling/2", max_cables: 64, vectors: [{ name: "a", plan: {}, input: {} }] }, null, 2)}\n`)).toThrow(refusal("is not laid out as the generator writes it"));
    expect(readVectors(`${JSON.stringify({ scheme: "limited-settling/2", max_cables: 64, vectors: [] }, null, 2)}\n`)).toStrictEqual([]);
    // The bound of cables is the oracle's, one source every reader reads: a file holding another
    // is refused, and so is one without it.
    expect(() => readVectors(`${JSON.stringify({ scheme: "limited-settling/2", max_cables: 65, vectors: [] }, null, 2)}\n`)).toThrow(refusal("holds 65 as the most cables, not the oracle's 64"));
    expect(() => readVectors(`${JSON.stringify({ scheme: "limited-settling/2", max_cables: "64", vectors: [] }, null, 2)}\n`)).toThrow(refusal("holds no number as the most cables, not the oracle's 64"));
    expect(() => readVectors(`${JSON.stringify({ scheme: "limited-settling/2", vectors: [] }, null, 2)}\n`)).toThrow(refusal("is not of the scheme limited-settling/2"));
  });

  test("holds the cases the generator chooses for the matrix, each at its fixed frames or at the fewest that hold its start plus the tail", () => {
    const choices = chosen(matrixRates(MATRIX));
    expect(vectors.map((vector) => text(vector, "name"))).toStrictEqual(choices.map((choice) => choice.name));
    // Compared as JSON text, so that the order of the fields is the generator's too.
    expect(
      vectors.filter((vector, index) => {
        const choice = choices[index];
        const input = inputOf(vector);
        const fixed = choice?.frames === undefined ? isFewest(input, planOf) : input.frames === choice.frames;
        return choice === undefined || !fixed || JSON.stringify(field(vector, "input")) !== JSON.stringify({ ...choice.input, frames: input.frames });
      }),
    ).toStrictEqual([]);
  });

  test("hold each lowest case at the lowest whole frequency whose period fits the window: one hertz less is refused for its period", () => {
    const lowest = vectors.filter((vector) => text(vector, "name").includes("-lowest-")).map(inputOf);
    expect(lowest).toHaveLength(list(MATRIX, "sample_rates").length * DETECTORS.length);
    expect(lowest.filter((input) => !("start" in planOf(input)) || JSON.stringify(planOf({ ...input, frequency: input.frequency - 1 })) !== JSON.stringify({ refused: "period-exceeds-window" }))).toStrictEqual([]);
  });

  test("give every value of an input the engine renders exactly in binary32, but the phase", () => {
    expect(vectors.filter((vector) => field(field(vector, "plan"), "refused") === undefined).map(inputOf).filter((input) => [input.rate, input.lookahead_ms, input.frequency, input.amplitude, input.frames].some((value) => Math.fround(value) !== value))).toStrictEqual([]);
  });

  test.each(vectors.map((vector) => [text(vector, "name"), vector] as const))("holds %s to the oracle's plan, its integers exactly", (_name, vector) => {
    expect(differences(planOf(inputOf(vector)), field(vector, "plan"), "plan")).toStrictEqual([]);
  });

  test("compares a plan's integers exactly, and its other numbers within the platforms' spread", () => {
    expect(differences({ start: 162, onset: 0.15358889127217665 }, { start: 162, onset: 0.15358889127217684 }, "plan")).toStrictEqual([]);
    expect(differences({ start: 162 }, { start: 163 }, "plan")).toStrictEqual(["plan.start: 162, not 163"]);
    expect(differences({ onset: 0.1536 }, { onset: 0.1536 * (1 + 2 ** -39) }, "plan")).toStrictEqual([`plan.onset: 0.1536, not ${String(0.1536 * (1 + 2 ** -39))}`]);
    expect(differences({ a: { b: 1 } }, { a: { c: 1 } }, "plan")).toStrictEqual(["plan.a: its keys b, not c"]);
    expect(differences({ refused: "no-margin" }, { refused: "not-measurable" }, "plan")).toStrictEqual(["plan.refused: no-margin, not not-measurable"]);
    expect(SPREAD).toBe(2 ** -40);
  });

  test("holds a vector in each regime of the slow stage's return, to a steady need of zero and above one, through each detector at three rates", () => {
    // Each slow release's start lies past its fast stage's: from its peak, the fast stage
    // releases within a few thousand frames, as the other cases from their peak show.
    const slow = vectors.filter((vector) => text(vector, "name").includes("-slow-release-"));
    const fastest = Math.max(...vectors.filter((vector) => text(vector, "name").includes("-from-its-peak-") && !text(vector, "name").includes("-slow-release-")).map((vector) => num(field(vector, "plan"), "start")));
    expect(slow.filter((vector) => !(num(field(vector, "plan"), "start") > fastest)).map((vector) => text(vector, "name"))).toStrictEqual([]);
    const regimes = slow.map((vector) => `${num(field(vector, "plan"), "steady") === 0 ? "zero" : "above"} ${String(num(field(vector, "input"), "lookahead_ms"))}`);
    expect(new Set(regimes)).toStrictEqual(new Set(["zero 1.5", "above 1.5", `above ${String(LOOKAHEAD_MS.highest)}`]));
    // The real limiter's slow stage, through each detector, at the lowest rate, at 44.1 kHz and at 48 kHz.
    expect(new Set(slow.map((vector) => `${String(num(field(vector, "input"), "rate"))} ${detector(field(vector, "input"))}`))).toStrictEqual(new Set(["48000 standard", "8000 mastering", "44100 precise"]));
  });

  test("start each plan once every release its Hann window reads holds a whole under-read of the steady sine", () => {
    // From each vector's input and start alone, apart from limitedPlan: T the detector's
    // taps; L the lookahead's frames, rounded halves up, at least one; W = L + 2 the frames a
    // release holds; P = rate / frequency; F = min(W, ⌊P⌋ + 1) the frames the under-read reads.
    // At the start, the oldest release the Hann window reads is frame s0 = start - L + 1's,
    // which holds frames s0 - W + 1 to s0, the steady sine's estimates from frame T - 1 on:
    // s0 - (T - 1) + 1 of them, at least F. The control: some plan meets it exactly, F = W.
    const taps: Record<string, number> = { standard: 12, precise: 32, mastering: 128 };
    const short: string[] = [];
    let edges = 0;
    for (const vector of vectors) {
      const [input, plan] = [field(vector, "input"), field(vector, "plan")];
      if (field(plan, "start") === undefined || num(plan, "steady") === 0) {
        continue;
      }
      const count = taps[detector(input)] ?? Number.NaN;
      const lookahead = Math.max(1, Math.floor((num(input, "lookahead_ms") * num(input, "rate")) / 1000 + 0.5));
      const read = Math.min(lookahead + 2, Math.floor(num(input, "rate") / num(plan, "frequency")) + 1);
      const steady = num(plan, "start") - lookahead + 1 - (count - 1) + 1;
      if (steady < read) {
        short.push(`${text(vector, "name")}: ${String(steady)} of ${String(read)}`);
      }
      edges += steady === read && read === lookahead + 2 ? 1 : 0;
    }
    expect(short).toStrictEqual([]);
    expect(edges).toBeGreaterThan(0);
  });

  test("hold for each detector one plan at the window's edge, whose period exceeds the window minus one and whose start is a frame past the former one", () => {
    // From each vector's input and plan alone, apart from limitedPlan: T the detector's taps,
    // L the lookahead's frames, rounded halves up, at least one, W = L + 2, P = rate / frequency.
    // At the window's edge the period exceeds W - 1, the steady sine needs a reduction and the
    // onset no more than it (j = 0), so that the start is T1 + L - 1 = T + 2L - 1, T1 = T - 2 + W:
    // the former start, T1 + L - 2, was a frame short of a whole steady window.
    const taps: Record<string, number> = { standard: 12, precise: 32, mastering: 128 };
    const edges = vectors.filter((vector) => text(vector, "name").includes("-window-edge-"));
    expect(edges.map((vector) => text(vector, "name"))).toStrictEqual([
      "16000-standard-window-edge-5ms",
      "44100-mastering-window-edge-0.5ms",
      "384000-precise-window-edge-0.5ms",
    ]);
    const off: string[] = [];
    for (const vector of edges) {
      const [input, plan] = [field(vector, "input"), field(vector, "plan")];
      const count = taps[detector(input)] ?? Number.NaN;
      const lookahead = Math.max(1, Math.floor((num(input, "lookahead_ms") * num(input, "rate")) / 1000 + 0.5));
      const name = text(vector, "name");
      if (!(num(input, "rate") / num(plan, "frequency") > lookahead + 1)) {
        off.push(`${name}: a period within the window minus one`);
      }
      if (!(num(plan, "steady") > 0 && num(plan, "onset") <= num(plan, "steady"))) {
        off.push(`${name}: not a steady need the onset does not exceed`);
      }
      if (num(plan, "start") !== count + 2 * lookahead - 1) {
        off.push(`${name}: starts at ${String(num(plan, "start"))}, not ${String(count + 2 * lookahead - 1)}`);
      }
    }
    expect(off).toStrictEqual([]);
  });

  test("sweep every rate of the matrix with every detector, both ends of the lookahead, a sine from its peak, and every refusal", () => {
    const accepted = vectors.filter((vector) => field(field(vector, "plan"), "refused") === undefined).map((vector) => field(vector, "input"));
    const swept = new Set(accepted.map((input) => `${String(num(input, "rate"))} ${detector(input)}`));
    const rates = list(MATRIX, "sample_rates");
    expect([...swept].sort()).toStrictEqual(rates.flatMap((rate) => DETECTORS.map((name) => `${String(rate)} ${name}`)).sort());
    expect(new Set(accepted.map((input) => num(input, "lookahead_ms")))).toStrictEqual(new Set([LOOKAHEAD_MS.lowest, 1.5, LOOKAHEAD_MS.highest]));
    // From its peak, the onset needs more than the steady sine: the fast stage's release decides the start.
    const fromPeak = accepted.filter((input) => num(input, "phase") === Math.PI / 2);
    expect(new Set(fromPeak.map(detector))).toStrictEqual(new Set(DETECTORS));
    // Each from its peak is the case its name keeps for: an onset that needs more than the steady sine.
    expect(vectors.filter((vector) => text(vector, "name").includes("-from-its-peak-") && !(num(field(vector, "plan"), "onset") > num(field(vector, "plan"), "steady"))).map((vector) => text(vector, "name"))).toStrictEqual([]);
    const refused = vectors.map((vector) => field(field(vector, "plan"), "refused")).filter((kind) => kind !== undefined);
    expect(new Set(refused)).toStrictEqual(new Set(Object.keys(REFUSALS)));
  });
});
