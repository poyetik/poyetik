import { describe, expect, test } from "vitest";
import { PROBE, REFUSALS, REFUSAL_KINDS, SCHEME, TAIL, asRecord, chosen, kindOf, matrixRates, planOf, readVectors, settlingVectors, vectorOf, vectorsText, type Chosen, type SettlingInput, type SettlingPlan } from "../src/settling.ts";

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
  test("chooses three sines per rate and detector, then one refusal of each kind, each named once", () => {
    const all = chosen(RATES);
    expect(all).toHaveLength(RATES.length * 3 * 3 + 6);
    expect(BY_NAME.size).toBe(all.length);
    expect(all.slice(-6).map((choice) => [choice.name, choice.frames])).toStrictEqual([
      ["refused-dc", 4000],
      ["refused-nyquist", 4000],
      ["refused-period", 4000],
      ["refused-release", 4000],
      ["refused-measure", 156],
      ["refused-margin", 4000],
    ]);
    expect(all.slice(0, -6).filter((choice) => choice.frames !== undefined)).toStrictEqual([]);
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

  test("renders a case past its start by the tail, found from a plan over the probe's frames", () => {
    const seen: number[] = [];
    const plan = (input: SettlingInput): SettlingPlan => {
      seen.push(input.frames);
      return { start: 123, latency: 7, frequency: input.frequency, within: { lowest: 0.5, highest: 0.5 }, onset: 0, steady: 0, allowances: {} };
    };
    const vector = vectorOf(named("8000-standard-lowest-0.5ms"), plan);
    expect(seen).toStrictEqual([PROBE, 123 + TAIL]);
    expect(vector.input.frames).toBe(123 + TAIL);
    expect(vector.name).toBe("8000-standard-lowest-0.5ms");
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
      planOf(input48k(1000, 0.89, Math.PI / 2, 4000)),
      planOf(input48k(1000, 1, 0, 156)),
      planOf(input48k(1000, 2 ** -126, 0, 4000)),
    ]).toStrictEqual([{ refused: "not-between-dc-and-nyquist" }, { refused: "period-exceeds-window" }, { refused: "release-not-derived" }, { refused: "not-measurable" }, { refused: "no-margin" }]);
  });

  test("tells each refusal by its opening words, and no other", () => {
    expect(REFUSAL_KINDS).toStrictEqual(Object.keys(REFUSALS));
    expect(REFUSAL_KINDS).toStrictEqual(["not-between-dc-and-nyquist", "period-exceeds-window", "release-not-derived", "not-measurable", "no-margin"]);
    expect(kindOf("the sine, folded to 0 Hz, is not between DC and Nyquist")).toBe("not-between-dc-and-nyquist");
    expect(kindOf("its onset needs a reduction of 2")).toBe("release-not-derived");
    expect(kindOf("it cannot be measured from frame 3")).toBe("not-measurable");
    expect(kindOf("its range leaves the fundamental no margin to be measured")).toBe("no-margin");
    expect(kindOf("a period of the sine (96 frames) does not fit the limiter's window (74 frames)")).toBe("period-exceeds-window");
    expect(() => kindOf("an unknown refusal")).toThrow(new TypeError("a refusal of no known kind: an unknown refusal"));
  });

  test("writes the file as two-space JSON of its scheme, with a final newline", () => {
    const vector = { name: "a", input: input48k(1000, 1, 0, 4000), plan: { refused: "no-margin" } } as const;
    expect(vectorsText([vector])).toBe(`{\n  "scheme": "${SCHEME}",\n  "vectors": [\n    {\n      "name": "a",\n      "input": {\n        "rate": 48000,\n        "detector": "standard",\n        "lookahead_ms": 1.5,\n        "frequency": 1000,\n        "amplitude": 1,\n        "phase": 0,\n        "frames": 4000\n      },\n      "plan": {\n        "refused": "no-margin"\n      }\n    }\n  ]\n}\n`);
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

  test("writes, for one rate, its nine cases and the six refusals, each planned by the oracle and read back as written", () => {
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
      "refused-dc",
      "refused-nyquist",
      "refused-period",
      "refused-release",
      "refused-measure",
      "refused-margin",
    ]);
  });
});
