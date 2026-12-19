import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { expect, onTestFinished, test } from "vitest";
import { inCheckout } from "../checkout.ts";
import { MATRIX_FILE, parseTestMatrix, testMatrix } from "../matrix.ts";

/** A matrix of every key, each value differing from the real file's. */
const VALID = {
  precisions: [32, 64],
  sample_rates: [44_100, 7],
  host_buffer_sizes: [3],
  time_zones: ["Asia/Kathmandu", "UTC"],
  locales: ["hi-IN"],
  hint_repository: "a b",
  hint_directories: ["", "x"],
  hint_staged: [true],
};

test("reads every key of the matrix under its own name, in the file's order", () => {
  expect(parseTestMatrix(VALID)).toStrictEqual({
    precisions: [32, 64],
    sampleRates: [44_100, 7],
    hostBufferSizes: [3],
    timeZones: ["Asia/Kathmandu", "UTC"],
    locales: ["hi-IN"],
    hintRepository: "a b",
    hintDirectories: ["", "x"],
    hintStaged: [true],
  });
  // Empty lists where a hint runs are read: no directory, no staged state, is a choice of the file.
  expect(parseTestMatrix({ ...VALID, hint_directories: [], hint_staged: [] })).toMatchObject({ hintDirectories: [], hintStaged: [] });
});

/** Each matrix the parse refuses, named, and its refusal's message. */
const REFUSED: readonly (readonly [string, unknown, string])[] = [
  ["a list", [], "the test matrix is no object"],
  ["null", null, "the test matrix is no object"],
  ["a number", 7, "the test matrix is no object"],
  ["a missing key", Object.fromEntries(Object.entries(VALID).filter(([key]) => key !== "locales")), "the test matrix must have exactly the keys hint_directories, hint_repository, hint_staged, host_buffer_sizes, locales, precisions, sample_rates, time_zones"],
  ["an extra key", { ...VALID, extra: [] }, "the test matrix must have exactly the keys hint_directories, hint_repository, hint_staged, host_buffer_sizes, locales, precisions, sample_rates, time_zones"],
  ["a precision of 16 bits", { ...VALID, precisions: [32, 16] }, "invalid test matrix: precisions must be a non-empty list of 32 and 64"],
  ["no precision", { ...VALID, precisions: [] }, "invalid test matrix: precisions must be a non-empty list of 32 and 64"],
  ["a rate of 0", { ...VALID, sample_rates: [0] }, "invalid test matrix: sample_rates must be a non-empty list of positive whole numbers"],
  ["a fractional rate", { ...VALID, sample_rates: [44_100.5] }, "invalid test matrix: sample_rates must be a non-empty list of positive whole numbers"],
  ["a rate beyond the safe integers", { ...VALID, sample_rates: [2 ** 53] }, "invalid test matrix: sample_rates must be a non-empty list of positive whole numbers"],
  ["a rate written as text", { ...VALID, sample_rates: ["48000"] }, "invalid test matrix: sample_rates must be a non-empty list of positive whole numbers"],
  ["no rate", { ...VALID, sample_rates: [] }, "invalid test matrix: sample_rates must be a non-empty list of positive whole numbers"],
  ["no buffer size", { ...VALID, host_buffer_sizes: [] }, "invalid test matrix: host_buffer_sizes must be a non-empty list of positive whole numbers"],
  ["no locale", { ...VALID, locales: [] }, "invalid test matrix: locales must be a non-empty list of strings"],
  ["a negative buffer size", { ...VALID, host_buffer_sizes: [-1] }, "invalid test matrix: host_buffer_sizes must be a non-empty list of positive whole numbers"],
  ["no time zone", { ...VALID, time_zones: [] }, "invalid test matrix: time_zones must be a non-empty list of strings"],
  ["a time zone as a number", { ...VALID, time_zones: [1] }, "invalid test matrix: time_zones must be a non-empty list of strings"],
  ["locales as one string", { ...VALID, locales: "de-DE" }, "invalid test matrix: locales must be a non-empty list of strings"],
  ["a repository as a list", { ...VALID, hint_repository: ["a"] }, "invalid test matrix: hint_repository must be a string"],
  ["a directory as a number", { ...VALID, hint_directories: [0] }, "invalid test matrix: hint_directories must be a list of strings"],
  ["a staged state as text", { ...VALID, hint_staged: ["true"] }, "invalid test matrix: hint_staged must be a list of booleans"],
];

test.each(REFUSED)("refuses %s", (_case, json, message) => {
  expect(() => parseTestMatrix(json)).toThrow(new Error(message));
});

test.each(REFUSED)("refuses a matrix file holding %s, naming the file", (_case, json, message) => {
  const top = mkdtempSync(path.join(tmpdir(), "poyetik-matrix-"));
  onTestFinished(() => {
    rmSync(top, { recursive: true, force: true });
  });
  writeFileSync(path.join(top, "pnpm-workspace.yaml"), "");
  mkdirSync(path.join(top, "conformance"));
  const file = path.join(top, "conformance", "test-matrix.json");
  writeFileSync(file, JSON.stringify(json));
  expect(() => testMatrix(pathToFileURL(path.join(top, "x.ts")))).toThrow(new Error(`${file}: ${message}`));
});

test("reads the checkout's own matrix file, as its parse of the file's text", () => {
  expect(MATRIX_FILE).toBe("conformance/test-matrix.json");
  const file = inCheckout(MATRIX_FILE, new URL(import.meta.url));
  expect(testMatrix()).toStrictEqual(parseTestMatrix(JSON.parse(readFileSync(file, "utf8"))));
  expect(testMatrix(new URL(import.meta.url))).toStrictEqual(testMatrix());
});

test("refuses a matrix file that is no JSON, naming it, the parse's error its cause", () => {
  const top = mkdtempSync(path.join(tmpdir(), "poyetik-matrix-"));
  onTestFinished(() => {
    rmSync(top, { recursive: true, force: true });
  });
  writeFileSync(path.join(top, "pnpm-workspace.yaml"), "");
  mkdirSync(path.join(top, "conformance"));
  const file = path.join(top, "conformance", "test-matrix.json");
  writeFileSync(file, "{");
  const parsed = ((): unknown => {
    try {
      return JSON.parse("{");
    } catch (error) {
      return error;
    }
  })();
  expect(() => testMatrix(pathToFileURL(path.join(top, "x.ts")))).toThrow(new Error(`${file}: no JSON test matrix`, { cause: parsed }));
  // The same file, made valid, is read.
  writeFileSync(file, JSON.stringify(VALID));
  expect(testMatrix(pathToFileURL(path.join(top, "x.ts"))).hintRepository).toBe("a b");
});

test("refuses a matrix file that is not UTF-8, never reading a byte of it as a replacement character", () => {
  const top = mkdtempSync(path.join(tmpdir(), "poyetik-matrix-"));
  onTestFinished(() => {
    rmSync(top, { recursive: true, force: true });
  });
  writeFileSync(path.join(top, "pnpm-workspace.yaml"), "");
  mkdirSync(path.join(top, "conformance"));
  const file = path.join(top, "conformance", "test-matrix.json");
  // A valid matrix but for one byte of its repository's name, 0xff, which UTF-8 never holds.
  const [before, after] = JSON.stringify({ ...VALID, hint_repository: "a|b" }).split("|");
  writeFileSync(file, Buffer.concat([Buffer.from(before ?? ""), Buffer.from([0xff]), Buffer.from(after ?? "")]));
  const decoded = ((): unknown => {
    try {
      return new TextDecoder("utf-8", { fatal: true }).decode(new Uint8Array([0xff]));
    } catch (error) {
      return error;
    }
  })();
  expect(decoded).toBeInstanceOf(TypeError);
  expect(() => testMatrix(pathToFileURL(path.join(top, "x.ts")))).toThrow(new Error(`${file}: no JSON test matrix`, { cause: decoded }));
});
