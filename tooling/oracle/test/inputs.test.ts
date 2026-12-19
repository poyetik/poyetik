import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import { MAX_CASE_BYTES } from "../src/cli.ts";
import { InputError, MAX_CABLES, MAX_RATE, MIN_RATE, parseCase, parseExpectations, parseReferences } from "../src/inputs.ts";
import { sineErrorBound, type Sine } from "../src/signal.ts";
import type { ChannelExpectation } from "../src/inputs.ts";
import { inCheckout } from "@poyetik/config/checkout";

/** The sine of a channel expectation that holds one. */
function sineOf(expectation: ChannelExpectation | undefined): Sine | undefined {
  return expectation !== undefined && "sine" in expectation ? expectation.sine : undefined;
}

/** A well-formed SHA-256 hash: 64 lowercase hexadecimal digits. */
const HASH = "a".repeat(64);
/** A valid channel expectation, with a non-zero phase so that a dropped field shows. */
const CHANNEL = { sine: { frequency: 440, amplitude: 1, phase: 0.5 } };

describe("parseCase", () => {
  test("reads the rate and the duration, from the lowest supported rate to the highest", () => {
    // Raw when the case names no output stage, as audio-cli reads it.
    const raw = { mode: "raw" };
    expect(parseCase('{"sample_rate":48000,"frames":10}', "c")).toStrictEqual({ rate: 48_000, frames: 10, output: raw });
    expect(parseCase('{ "frames" : 536870912 , "sample_rate" : 8000 }', "c")).toStrictEqual({ rate: 8000, frames: 2 ** 29, output: raw });
    expect(parseCase('{"sample_rate":384000,"frames":1}', "c")).toStrictEqual({ rate: 384_000, frames: 1, output: raw });
  });

  test("reads the output stage a case names, its lookahead at each end of its range", () => {
    for (const [lookahead, detector] of [[0.5, "standard"], [5, "mastering"], [1.25, "precise"]] as const) {
      const text = JSON.stringify({ sample_rate: 48_000, frames: 10, output: { mode: "protected", lookahead, detector } });
      expect(parseCase(text, "c")).toStrictEqual({ rate: 48_000, frames: 10, output: { mode: "protected", lookahead, detector } });
    }
    // A raw stage named carries no setting.
    expect(parseCase('{"sample_rate":48000,"frames":10,"output":{"mode":"raw"}}', "c")).toStrictEqual({ rate: 48_000, frames: 10, output: { mode: "raw" } });
  });

  test.each([
    ['{"sample_rate":48000,"frames":10,"output":null}', "c: output is not an object"],
    ['{"sample_rate":48000,"frames":10,"output":[]}', "c: output is not an object"],
    ['{"sample_rate":48000,"frames":10,"output":{"mode":"loud","lookahead":1.5,"detector":"standard"}}', "c: output: mode is not one of raw, protected"],
    ['{"sample_rate":48000,"frames":10,"output":{"mode":"protected","lookahead":1.5,"detector":"exact"}}', "c: output: detector is not one of standard, precise, mastering"],
    ['{"sample_rate":48000,"frames":10,"output":{"mode":"protected","lookahead":0.25,"detector":"standard"}}', "c: output: lookahead is not a number of milliseconds from 0.5 to 5"],
    ['{"sample_rate":48000,"frames":10,"output":{"mode":"protected","lookahead":5.5,"detector":"standard"}}', "c: output: lookahead is not a number of milliseconds from 0.5 to 5"],
    ['{"sample_rate":48000,"frames":10,"output":{"mode":"protected","lookahead":"1","detector":"standard"}}', "c: output: lookahead is not a number of milliseconds from 0.5 to 5"],
    ['{"sample_rate":48000,"frames":10,"output":{"mode":"protected","lookahead":1,"detector":"standard","gain":1}}', "c: output: unknown field gain"],
    ['{"sample_rate":48000,"frames":10,"output":{"mode":"raw","gain":1}}', "c: output: unknown field gain"],
    // A raw stage carries no setting, whatever its value; a protected one needs both.
    ['{"sample_rate":48000,"frames":10,"output":{"mode":"raw","lookahead":1.5,"detector":"standard"}}', "c: output: a raw output stage takes no lookahead"],
    ['{"sample_rate":48000,"frames":10,"output":{"mode":"raw","lookahead":0.25}}', "c: output: a raw output stage takes no lookahead"],
    ['{"sample_rate":48000,"frames":10,"output":{"mode":"raw","detector":"standard"}}', "c: output: a raw output stage takes no detector"],
    ['{"sample_rate":48000,"frames":10,"output":{"mode":"raw","lookahead":null}}', "c: output: a raw output stage takes no lookahead"],
    ['{"sample_rate":48000,"frames":10,"output":{"mode":"protected","detector":"standard"}}', "c: output: lookahead is not a number of milliseconds from 0.5 to 5"],
    ['{"sample_rate":48000,"frames":10,"output":{"mode":"protected","lookahead":1.5}}', "c: output: detector is not one of standard, precise, mastering"],
  ])("refuses the output stage of %s", (text, message) => {
    expect(() => parseCase(text, "c")).toThrow(new InputError(message));
  });

  test.each([
    ['{"frames":10}', "c: sample_rate is not a finite number"],
    ['{"sample_rate":48000}', "c: frames is not a finite number"],
    ['{"sample_rate":"48000","frames":10}', "c: sample_rate is not a finite number"],
    ['{"sample_rate":48000,"frames":10,"patch":{}}', "c: unknown field patch"],
    ['{"sample_rate":48000,"frames":10,"note":"x"}', "c: unknown field note"],
    ['{"sample_rate":48000.5,"frames":10}', "c: sample_rate is not a positive whole number"],
    ['{"sample_rate":48000.0,"frames":10}', "c: sample_rate is not a whole number written without fraction or exponent"],
    ['{"sample_rate":48000,"frames":100.0}', "c: frames is not a whole number written without fraction or exponent"],
    ['{"sample_rate":48000,"frames":1e2}', "c: frames is not a whole number written without fraction or exponent"],
    ['{"sample_rate":48000,"frames":1E2}', "c: frames is not a whole number written without fraction or exponent"],
    ['{"sample_rate":48000,"frames":0}', "c: frames is not a positive whole number"],
    ['{"sample_rate":48000,"frames":-1}', "c: frames is not a positive whole number"],
    ['{"sample_rate":48000,"frames":-0}', "c: frames is not a positive whole number"],
    // The same domain as the expectations: 1 to 2^29 frames.
    ['{"sample_rate":48000,"frames":536870913}', "c: frames is above 536870912, the longest case with an exact reference"],
    // The engine's range of rates, as audio-cli refuses the case.
    ['{"sample_rate":7999,"frames":10}', "c: sample_rate is not a supported sample rate (8000 to 384000 Hz)"],
    ['{"sample_rate":384001,"frames":10}', "c: sample_rate is not a supported sample rate (8000 to 384000 Hz)"],
    ['{"sample_rate":4294967296,"frames":10}', "c: sample_rate is not a supported sample rate (8000 to 384000 Hz)"],
    ["null", "c is not an object"],
    ['"case"', "c is not an object"],
    ["[48000,10]", "c is not an object"],
    ["{", "c: not JSON (SyntaxError: Expected property name or '}' in JSON at position 1 (line 1 column 2))"],
  ])("rejects %s", (text, detail) => {
    expect(() => parseCase(text, "c")).toThrow(new InputError(detail));
  });

  test.each([
    ['{"sample_rate":48000,"frames":10,"frames":10}', "c: frames is written twice"],
    // Its escapes read as JSON reads them, the spaces around its colon whatever they are.
    ['{"sample_rate":48000,"frames":10,"fr\\u0061mes":10}', "c: frames is written twice"],
    ['{ "sample_rate" : 48000 , "sample_rate"\n:\t8000, "frames": 1 }', "c: sample_rate is written twice"],
    ['{"a\\"":1,"a\\"":2}', 'c: a" is written twice'],
    ['{"sample_rate":48000,"frames":10,"output":{"mode":"raw","mode":"raw"}}', "c: output: mode is written twice"],
    // Named before any other fault, as audio-cli names it, the value it would keep valid or not.
    ['{"sample_rate":48000,"frames":10,"output":{"mode":"protected","mode":"raw","lookahead":1.5,"detector":"standard"}}', "c: output: mode is written twice"],
    // A key once in each of two objects, or a value equal to a key, is no repeat.
    ['{"a":{"mode":1},"b":{"mode":1}}', "c: unknown field a"],
    ['{"note":"frames","frames":10,"sample_rate":48000}', "c: unknown field note"],
    // An array's elements are separate values; an object after an array is the one holding it.
    ['[{"mode":1},{"mode":1}]', "c is not an object"],
    ['[{"m":1,"m":2}]', "c: m is written twice"],
    ['{"a":[{"m":1}],"a":1}', "c: a is written twice"],
    ['{"a":[{"m":1,"m":2}]}', "c: a: m is written twice"],
    // The innermost object holds the key, however deep it is nested.
    ['{"a":{"b":{"m":1,"m":2}}}', "c: a: b: m is written twice"],
    // A bracket inside a string is part of the string, not a bracket of the text.
    ['{"frames":"}","frames":10}', "c: frames is written twice"],
    ['{"frames":"{","sample_rate":"[","frames":10}', "c: frames is written twice"],
  ])("refuses %s, reading a key written twice in one object as such, and only that", (text, detail) => {
    expect(() => parseCase(text, "c")).toThrow(new InputError(detail));
  });

  test("refuses a deeply nested text without overflowing the stack", () => {
    // 20 KB of nesting, within the 64 KiB of a case file: a reviver recursing through it overflows.
    const nested = `${"[".repeat(10_000)}${"]".repeat(10_000)}`;
    expect(() => parseCase(nested, "c")).toThrow(new InputError("c is not an object"));
    expect(() => parseCase(`{"sample_rate":48000,"frames":${nested}}`, "c")).toThrow(new InputError("c: frames is not a finite number"));
  });

  test("states the engine's range of rates", () => {
    expect([MIN_RATE, MAX_RATE]).toStrictEqual([8000, 384_000]);
  });
});

/**
 * Each file of the shared invalid corpus (`conformance/invalid/cases`), by name, with the
 * refusal the oracle holds for it: `parseCase`'s message, or "too large" for a file the
 * reader refuses by its size before parsing it (above {@link MAX_CASE_BYTES}), so that a
 * file refused for another reason than its own fault fails. Its names are exactly the
 * directory's.
 */
const INVALID_CASES: readonly (readonly [string, string])[] = [
  ["case-above-64-kib", "too large"],
  ["case-as-an-array", "case-as-an-array is not an object"],
  ["frames-0", "frames-0: frames is not a positive whole number"],
  ["frames-above-the-limit", "frames-above-the-limit: frames is above 536870912, the longest case with an exact reference"],
  ["frames-not-an-integer", "frames-not-an-integer: frames is not a whole number written without fraction or exponent"],
  ["frames-repeated", "frames-repeated: frames is written twice"],
  ["output-as-an-array", "output-as-an-array: output is not an object"],
  ["output-detector-as-object", "output-detector-as-object: output: detector is not one of standard, precise, mastering"],
  ["output-detector-repeated", "output-detector-repeated: output: detector is written twice"],
  ["output-detector-unknown", "output-detector-unknown: output: detector is not one of standard, precise, mastering"],
  ["output-lookahead-out-of-range", "output-lookahead-out-of-range: output: lookahead is not a number of milliseconds from 0.5 to 5"],
  ["output-lookahead-repeated", "output-lookahead-repeated: output: lookahead is written twice"],
  ["output-mode-as-object", "output-mode-as-object: output: mode is not one of raw, protected"],
  ["output-mode-repeated", "output-mode-repeated: output: mode is written twice"],
  ["output-mode-unknown", "output-mode-unknown: output: mode is not one of raw, protected"],
  ["output-null", "output-null: output is not an object"],
  ["output-protected-without-detector", "output-protected-without-detector: output: detector is not one of standard, precise, mastering"],
  ["output-protected-without-lookahead", "output-protected-without-lookahead: output: lookahead is not a number of milliseconds from 0.5 to 5"],
  ["output-raw-with-detector", "output-raw-with-detector: output: a raw output stage takes no detector"],
  ["output-raw-with-lookahead", "output-raw-with-lookahead: output: a raw output stage takes no lookahead"],
  ["output-raw-with-settings", "output-raw-with-settings: output: a raw output stage takes no lookahead"],
  ["output-unknown-field", "output-unknown-field: output: unknown field gain"],
  ["rate-above-u32", "rate-above-u32: sample_rate is not a supported sample rate (8000 to 384000 Hz)"],
  ["rate-as-a-string", "rate-as-a-string: sample_rate is not a finite number"],
  ["rate-below-the-minimum", "rate-below-the-minimum: sample_rate is not a supported sample rate (8000 to 384000 Hz)"],
  ["unknown-field", "unknown-field: unknown field note"],
];

test("refuses every case of the shared invalid corpus for its own reason", () => {
  const dir = inCheckout("conformance/invalid/cases/", new URL(import.meta.url));
  expect(readdirSync(dir).sort()).toStrictEqual(INVALID_CASES.map(([name]) => `${name}.json`));
  for (const [name, refusal] of INVALID_CASES) {
    const text = readFileSync(new URL(`${name}.json`, dir), "utf8");
    if (refusal === "too large") {
      expect(new TextEncoder().encode(text).length, name).toBeGreaterThan(MAX_CASE_BYTES);
    } else {
      expect(() => parseCase(text, name), name).toThrow(new InputError(refusal));
    }
  }
});

describe("parseReferences", () => {
  /** A hash per render format. */
  const HASHES = { binary64: "0".repeat(64), "binary64-as-binary32": HASH, binary32: "1".repeat(64) };

  test("reads case names and the hash of each render format", () => {
    expect(parseReferences({ a: HASHES, b: { binary32: HASH, binary64: HASH, "binary64-as-binary32": HASH } })).toStrictEqual(
      new Map([
        [
          "a",
          new Map([
            ["binary64", "0".repeat(64)],
            ["binary64-as-binary32", HASH],
            ["binary32", "1".repeat(64)],
          ]),
        ],
        [
          "b",
          new Map([
            ["binary64", HASH],
            ["binary64-as-binary32", HASH],
            ["binary32", HASH],
          ]),
        ],
      ]),
    );
  });

  test("lists the hashes in the order of the render formats, whatever the order of the file", () => {
    const read = parseReferences({ a: { binary32: HASH, "binary64-as-binary32": HASH, binary64: HASH } }).get("a");
    expect([...(read?.keys() ?? [])]).toStrictEqual(["binary64", "binary64-as-binary32", "binary32"]);
  });

  test.each([
    [[HASH], "references.json is not an object"],
    [null, "references.json is not an object"],
    ["x", "references.json is not an object"],
    [{ a: HASH }, "references.json: a is not an object"],
    [{ a: [HASH, HASH, HASH] }, "references.json: a is not an object"],
    [{ a: { ...HASHES, binary16: HASH } }, "references.json: a: unknown field binary16"],
    [{ a: { "binary64-as-binary32": HASH, binary32: HASH } }, "references.json: a: binary64 is not a SHA-256 hash"],
    [{ a: { binary64: HASH, binary32: HASH } }, "references.json: a: binary64-as-binary32 is not a SHA-256 hash"],
    [{ a: { binary64: HASH, "binary64-as-binary32": HASH } }, "references.json: a: binary32 is not a SHA-256 hash"],
    [{ a: { ...HASHES, binary32: 1 } }, "references.json: a: binary32 is not a SHA-256 hash"],
    [{ a: { ...HASHES, binary32: HASH.toUpperCase() } }, "references.json: a: binary32 is not a SHA-256 hash"],
    [{ a: { ...HASHES, binary32: `${HASH}0` } }, "references.json: a: binary32 is not a SHA-256 hash"],
    [{ a: { ...HASHES, binary32: `x${HASH}` } }, "references.json: a: binary32 is not a SHA-256 hash"],
    // Its text is a valid hash, but it is not a string.
    [{ a: { ...HASHES, binary32: [HASH] } }, "references.json: a: binary32 is not a SHA-256 hash"],
  ])("rejects %o", (value, detail) => {
    expect(() => parseReferences(value)).toThrow(new InputError(detail));
  });
});

describe("parseExpectations", () => {
  test("reads a sine summed from cables, from two to the most, its amplitude their count", () => {
    for (const cables of [2, 4, MAX_CABLES]) {
      const limited = { frequency: 1000, amplitude: cables, phase: 0, cables };
      // Read as a summed sine, its amplitude derived from its cables rather than kept.
      expect(parseExpectations({ a: { sample_rate: 48_000, frames: 4000, channels: [{ limited }] } })).toStrictEqual(new Map([["a", { rate: 48_000, frames: 4000, channels: [{ limited: { frequency: 1000, phase: 0, cables } }] }]]));
    }
    expect(MAX_CABLES).toBe(64);
  });

  test.each([
    [1, 1, "cables is not a whole number from 2 to 64"],
    [65, 65, "cables is not a whole number from 2 to 64"],
    [2.5, 2.5, "cables is not a whole number from 2 to 64"],
    ["4", 4, "cables is not a whole number from 2 to 64"],
    [0, 1, "cables is not a whole number from 2 to 64"],
    [4, 3, "amplitude is not its cables' count, 4: each cable is a full-scale sine"],
    [4, 1, "amplitude is not its cables' count, 4: each cable is a full-scale sine"],
  ])("refuses %o cables of amplitude %o", (cables, amplitude, detail) => {
    const sine = { frequency: 1000, amplitude, phase: 0, cables };
    expect(() => parseExpectations({ a: { sample_rate: 48_000, frames: 4000, channels: [{ sine }] } })).toThrow(new InputError(`expectations.json: a: channel 0: sine.${detail}`));
  });

  test("reads every case's rate, duration and channels", () => {
    expect(parseExpectations({ a: { sample_rate: 8000, frames: 4000, channels: [CHANNEL] } })).toStrictEqual(
      new Map([["a", { rate: 8000, frames: 4000, channels: [{ sine: { frequency: 440, amplitude: 1, phase: 0.5 } }] }]]),
    );
  });

  test.each([
    [[], "expectations.json is not an object"],
    [{ a: null }, "expectations.json: a is not an object"],
    [{ a: { sample_rate: 8000, frames: 4000, channels: [{ sine: null }] } }, "expectations.json: a: channel 0: sine is not an object"],
    // Exactly the documented fields, at every level.
    [{ a: { sample_rate: 8000, frames: 4000, channels: [CHANNEL], max_error: 1e-6 } }, "expectations.json: a: unknown field max_error"],
    [{ a: { sample_rate: 8000, frames: 4000, channels: [{ sine: { ...CHANNEL.sine, offset: 0 } }] } }, "expectations.json: a: channel 0: sine: unknown field offset"],
    [{ a: { sample_rate: 8000, frames: 4 } }, "expectations.json: a: channels is not a non-empty list"],
    [{ a: { sample_rate: 8000, frames: 4000, channels: [] } }, "expectations.json: a: channels is not a non-empty list"],
    [{ a: { frames: 4, channels: [CHANNEL] } }, "expectations.json: a: sample_rate is not a finite number"],
    [{ a: { sample_rate: 8000, channels: [CHANNEL] } }, "expectations.json: a: frames is not a finite number"],
    [{ a: { sample_rate: 8000, frames: 4000, channels: [{}] } }, "expectations.json: a: channel 0: sine is not an object"],
    [{ a: { sample_rate: 8000, frames: 4000, channels: [3] } }, "expectations.json: a: channel 0 is not an object"],
    [{ a: { sample_rate: 8000, frames: 2 ** 29 + 1, channels: [CHANNEL] } }, "expectations.json: a: frames is above 536870912, the longest case with an exact reference"],
    [{ a: { sample_rate: 8000, frames: 4000, channels: [CHANNEL, { ...CHANNEL, sine: { frequency: 1, phase: 0 } }] } }, "expectations.json: a: channel 1: sine.amplitude is not a finite number"],
    [{ a: { sample_rate: 8000, frames: 4000, channels: [{ sine: { ...CHANNEL.sine, amplitude: 1e300 } }] } }, "expectations.json: a: channel 0: sine.amplitude is not a binary32 value (the error bound of a binary32 render counts a gain only when it is exact in binary32)"],
    [{ a: { sample_rate: 8000, frames: 4000, channels: [{ ...CHANNEL, sine: { frequency: 1, amplitude: 1 } }] } }, "expectations.json: a: channel 0: sine.phase is not a finite number"],
    // The bound is derived below 4 cycles per sample.
    [{ a: { sample_rate: 8000, frames: 4000, channels: [{ sine: { ...CHANNEL.sine, frequency: 32_000 } }] } }, "expectations.json: a: channel 0: sine.frequency is not in [0, 4 × sample_rate)"],
    [{ a: { sample_rate: 8000, frames: 4000, channels: [{ sine: { ...CHANNEL.sine, frequency: -(2 ** -149) } }] } }, "expectations.json: a: channel 0: sine.frequency is not in [0, 4 × sample_rate)"],
    // The binary32 bound counts a gain only when it is exact in binary32.
    [
      { a: { sample_rate: 8000, frames: 4000, channels: [{ sine: { ...CHANNEL.sine, amplitude: 0.1 } }] } },
      "expectations.json: a: channel 0: sine.amplitude is not a binary32 value (the error bound of a binary32 render counts a gain only when it is exact in binary32)",
    ],
    [
      { a: { sample_rate: 8000, frames: 4000, channels: [{ sine: { ...CHANNEL.sine, amplitude: 1e-35 } }] } },
      "expectations.json: a: channel 0: sine.amplitude is not a binary32 value (the error bound of a binary32 render counts a gain only when it is exact in binary32)",
    ],
    // A sine the oracle would measure must have enough frames for its fit.
    [
      { a: { sample_rate: 8000, frames: 2, channels: [CHANNEL] } },
      "expectations.json: a: channel 0: sine.frequency cannot be measured over 2 frames (the signal has 2 frames, fewer than the 3 unknowns of the fit): lengthen the case",
    ],
    // The bound covers a start phase in [0, 2π) only: a larger one cannot be reduced exactly.
    [{ a: { sample_rate: 8000, frames: 4000, channels: [{ sine: { ...CHANNEL.sine, phase: 1e6 } }] } }, "expectations.json: a: channel 0: sine.phase is not in [0, 2π)"],
    [{ a: { sample_rate: 8000, frames: 4000, channels: [{ sine: { ...CHANNEL.sine, phase: 2 * Math.PI } }] } }, "expectations.json: a: channel 0: sine.phase is not in [0, 2π)"],
    [{ a: { sample_rate: 8000, frames: 4000, channels: [{ sine: { ...CHANNEL.sine, phase: -Number.MIN_VALUE } }] } }, "expectations.json: a: channel 0: sine.phase is not in [0, 2π)"],
    [
      { a: { sample_rate: 8000, frames: 4000, channels: [{ sine: CHANNEL.sine, max_error: 1e-6 }] } },
      "expectations.json: a: channel 0: unknown field max_error (tolerances are derived, not declared)",
    ],
  ])("rejects %o", (value, detail) => {
    expect(() => parseExpectations(value)).toThrow(new InputError(detail));
  });

  test("names its errors", () => {
    expect(new InputError("x")).toMatchObject({ name: "InputError", message: "invalid conformance input: x" });
  });
});

test("refuses a sine the oracle would measure but cannot tell from DC over its frames, and accepts one it can", () => {
  const at = (frequency: number): unknown => ({ a: { sample_rate: 48_000, frames: 1000, channels: [CHANNEL, { sine: { ...CHANNEL.sine, frequency } }] } });
  expect(() => parseExpectations(at(1))).toThrow(
    new InputError("expectations.json: a: channel 1: sine.frequency cannot be measured over 1000 frames (the components are too close to be told apart (conditioning 2.5288416807903404, at most 0.5)): lengthen the case"),
  );
  // Two whole cycles over the 1000 frames: the sine and DC are orthogonal there.
  expect(sineOf(parseExpectations(at(96)).get("a")?.channels[1])?.frequency).toBe(96);
});

test("refuses a sine measured in one render format only when it cannot be told from DC", () => {
  // At 2^-30 of full scale and about 7.6e-9 Hz, the sine rises above the error bound of
  // binary64 over 1000 frames, never above that of binary32: measured in binary64 only, where
  // it cannot be told from DC.
  const amplitude = 2 ** -30;
  const frequency = Math.fround(7.6e-9);
  const peak = amplitude * Math.sin((2 * Math.PI * frequency * 999) / 48_000);
  expect(peak).toBeGreaterThan(sineErrorBound(amplitude, 1000, "binary64"));
  expect(peak).toBeLessThan(sineErrorBound(amplitude, 1000, "binary32"));
  expect(() => parseExpectations({ a: { sample_rate: 48_000, frames: 1000, channels: [{ sine: { frequency, amplitude, phase: 0 } }] } })).toThrow(
    new InputError("expectations.json: a: channel 0: sine.frequency cannot be measured over 1000 frames (the components are too close to be told apart (conditioning 2.4142135633669377, at most 0.5)): lengthen the case"),
  );
});

test("reads frequencies that are exact binary32 values, as the engine plays them", () => {
  const channel = { sine: { frequency: 440.100006103515625, amplitude: 1, phase: 0 } };
  const parsed = parseExpectations({ a: { sample_rate: 8000, frames: 4000, channels: [channel] } });
  expect(sineOf(parsed.get("a")?.channels[0])?.frequency).toBe(Math.fround(440.1));
});

test.each([
  // Not binary32. The engine rounds this decimal text to binary32 once, upwards; JSON.parse
  // rounds it to binary64 first, onto a binary32 midpoint, which then rounds downwards.
  "1.00000005960464477539062500001",
  "440.1",
  "0.1",
])("rejects the frequency %s, which is not a binary32 value", (frequency) => {
  const expectations: unknown = JSON.parse(`{"a":{"sample_rate":8000,"frames":4,"channels":[{"sine":{"frequency":${frequency},"amplitude":1,"phase":0}}]}}`);
  expect(() => parseExpectations(expectations)).toThrow(
    new InputError("expectations.json: a: channel 0: sine.frequency is not a binary32 value (parameters are binary32: give the value the engine plays)"),
  );
});

test("accepts the longest case with an exact reference", () => {
  const parsed = parseExpectations({ a: { sample_rate: 8000, frames: 2 ** 29, channels: [CHANNEL] } });
  expect(parsed.get("a")?.frames).toBe(2 ** 29);
});

test("accepts a start phase from 0 to just below 2π", () => {
  for (const phase of [0, -0, 2 * Math.PI - 2 ** -50]) {
    const parsed = parseExpectations({ a: { sample_rate: 8000, frames: 4000, channels: [{ sine: { ...CHANNEL.sine, phase } }] } });
    expect(sineOf(parsed.get("a")?.channels[0])?.phase).toBe(phase);
  }
});

test("accepts a frequency from 0 to just below 4 cycles per sample", () => {
  // One frame from phase 0: no level measured, so the domain check alone decides.
  for (const frequency of [0, Math.fround(32_000 - 2 ** -9)]) {
    const parsed = parseExpectations({ a: { sample_rate: 8000, frames: 1, channels: [{ sine: { ...CHANNEL.sine, frequency, phase: 0 } }] } });
    expect(sineOf(parsed.get("a")?.channels[0])?.frequency).toBe(frequency);
  }
});

describe("limited expectations", () => {
  test("reads a limited sine, and refuses a channel naming both", () => {
    const sine = { frequency: 1000, amplitude: 1, phase: 0 };
    const parsed = parseExpectations({ a: { sample_rate: 48_000, frames: 48_000, channels: [{ limited: sine }] } });
    expect(parsed.get("a")?.channels).toStrictEqual([{ limited: sine }]);
    expect(() => parseExpectations({ a: { sample_rate: 48_000, frames: 48_000, channels: [{ limited: sine, sine }] } })).toThrow(
      new InputError("expectations.json: a: channel 0 is not one sine, one limited sine or one unmeasured signal"),
    );
    expect(() => parseExpectations({ a: { sample_rate: 48_000, frames: 48_000, channels: [{ limited: { ...sine, frequency: 1000.1 } }] } })).toThrow(new InputError("expectations.json: a: channel 0: limited.frequency is not a binary32 value (parameters are binary32: give the value the engine plays)"));
  });
});

describe("unmeasured expectations", () => {
  /** The expectations of a case whose one channel is `channel`. */
  const one = (channel: unknown): unknown => ({ a: { sample_rate: 48_000, frames: 48_000, channels: [channel] } });

  test("reads the reason a signal is not measured, as it is written", () => {
    expect(parseExpectations(one({ unmeasured: " a sum of sines " })).get("a")?.channels).toStrictEqual([{ unmeasured: " a sum of sines " }]);
    expect(parseExpectations(one({ unmeasured: "x" })).get("a")?.channels).toStrictEqual([{ unmeasured: "x" }]);
  });

  test.each<[string, unknown, string]>([
    ["an empty reason", { unmeasured: "" }, "expectations.json: a: channel 0: unmeasured is not the reason it is not measured, in words"],
    ["a reason of white space only", { unmeasured: " \t\n" }, "expectations.json: a: channel 0: unmeasured is not the reason it is not measured, in words"],
    ["a reason that is not a string", { unmeasured: 1 }, "expectations.json: a: channel 0: unmeasured is not the reason it is not measured, in words"],
    ["a reason that is null", { unmeasured: null }, "expectations.json: a: channel 0: unmeasured is not the reason it is not measured, in words"],
    ["an unmeasured sine", { unmeasured: "x", sine: { frequency: 1000, amplitude: 1, phase: 0 } }, "expectations.json: a: channel 0 is not one sine, one limited sine or one unmeasured signal"],
    ["an unmeasured limited sine", { unmeasured: "x", limited: { frequency: 1000, amplitude: 1, phase: 0 } }, "expectations.json: a: channel 0 is not one sine, one limited sine or one unmeasured signal"],
    ["a field beside it", { unmeasured: "x", tolerance: 1 }, "expectations.json: a: channel 0: unknown field tolerance (tolerances are derived, not declared)"],
  ])("refuses %s", (_case, channel, detail) => {
    expect(() => parseExpectations(one(channel))).toThrow(new InputError(detail));
  });
});
