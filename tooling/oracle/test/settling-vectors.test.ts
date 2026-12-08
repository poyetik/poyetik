import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import { DETECTORS, LOOKAHEAD_MS } from "../src/inputs.ts";
import { limitedPlan, needMargin } from "../src/limited.ts";
import { upTo } from "./repository.ts";

/**
 * The shared limited-settling vectors (`spec/limited-settling-vectors.json`, whose layout
 * `spec/measurements.md` gives under "Limited-settling vectors"): the oracle's plans of sines
 * through the limiter, held here to {@link limitedPlan} exactly, and by
 * `crates/audio-testkit/tests/limited_settling.rs` to the real limiter, sample by sample from
 * each start on.
 */
const VECTORS: unknown = JSON.parse(readFileSync(upTo("spec/limited-settling-vectors.json"), "utf8"));

/** The shared test matrix, whose rates the vectors sweep. */
const MATRIX: unknown = JSON.parse(readFileSync(upTo("conformance/test-matrix.json"), "utf8"));

/** Each kind of refusal a vector may name, and the words the oracle's refusal of that kind opens with. */
const REFUSALS = {
  "not-between-dc-and-nyquist": "the sine, folded to ",
  "period-exceeds-window": "a period of the sine (",
  "release-not-derived": "its onset needs a reduction of ",
  "not-measurable": "it cannot be measured from frame ",
  "no-margin": "its range leaves the fundamental no margin to be measured",
} as const;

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

/** The kind of the oracle's `refusal` ({@link REFUSALS}). */
function kindOf(refusal: string): string {
  const found = Object.entries(REFUSALS).find(([, opening]) => refusal.startsWith(opening));
  if (found === undefined) {
    throw new TypeError(`a refusal of no known kind: ${refusal}`);
  }
  return found[0];
}

/** The oracle's plan of a vector's input, as the vectors write it: the plan's fields, or its refusal's kind. */
function planOf(input: unknown): unknown {
  const output = { mode: "protected", lookahead: num(input, "lookahead_ms"), detector: detector(input) } as const;
  const rate = num(input, "rate");
  const plan = limitedPlan(output, rate, num(input, "frames"), { frequency: num(input, "frequency"), amplitude: num(input, "amplitude"), phase: num(input, "phase") }, needMargin(output, rate));
  if (typeof plan === "string") {
    return { refused: kindOf(plan) };
  }
  const { start, latency, frequency, within, onset, steady, allowances } = plan;
  return { start, latency, frequency, within, onset, steady, allowances };
}

describe("the shared limited-settling vectors", { timeout: 60_000 }, () => {
  const vectors = list(VECTORS, "vectors");

  test("are of their scheme, each named once, each of an input and a plan", () => {
    expect(text(VECTORS, "scheme")).toBe("limited-settling/1");
    const names = vectors.map((vector) => text(vector, "name"));
    expect(new Set(names).size).toBe(names.length);
    expect(vectors.filter((vector) => typeof vector !== "object" || vector === null || Object.keys(vector).join() !== "name,input,plan")).toStrictEqual([]);
  });

  test.each(vectors.map((vector) => [text(vector, "name"), vector] as const))("holds %s to the oracle's plan, exactly", (_name, vector) => {
    expect(planOf(field(vector, "input"))).toStrictEqual(field(vector, "plan"));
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
    const refused = vectors.map((vector) => field(field(vector, "plan"), "refused")).filter((kind) => kind !== undefined);
    expect(new Set(refused)).toStrictEqual(new Set(Object.keys(REFUSALS)));
  });

  test("tells each refusal by its opening words, and no other", () => {
    expect(kindOf("its range leaves the fundamental no margin to be measured")).toBe("no-margin");
    expect(kindOf("a period of the sine (96 frames) does not fit the limiter's window (74 frames)")).toBe("period-exceeds-window");
    expect(() => kindOf("an unknown refusal")).toThrow(new TypeError("a refusal of no known kind: an unknown refusal"));
  });
});
