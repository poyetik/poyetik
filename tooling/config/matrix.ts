// The shared test matrix (conformance/test-matrix.json): its one reader in the TypeScript of the
// repository, typed, so that the values every package's tests iterate (sample rates, buffer
// sizes, precisions, the time zones and locales of the browsers, where a hint runs) are read and
// checked once, never retyped.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { inCheckout } from "./checkout.ts";

/** The matrix's path from the root of the checkout. */
export const MATRIX_FILE = "conformance/test-matrix.json";

/** The keys of the matrix, sorted: a key added to the file is refused until it is read here. */
const MATRIX_KEYS = ["hint_directories", "hint_repository", "hint_staged", "host_buffer_sizes", "locales", "precisions", "sample_rates", "time_zones"] as const;

/** The test matrix, every key under its own name. */
export interface TestMatrix {
  /** The precisions, by their widths in bits: 64 for binary64, 32 for binary32. */
  readonly precisions: readonly [32 | 64, ...(32 | 64)[]];
  /** The sample rates, in hertz. */
  readonly sampleRates: readonly [number, ...number[]];
  /** The host buffer sizes, in frames: how hosts split time. */
  readonly hostBufferSizes: readonly [number, ...number[]];
  /** The IANA time zones the browsers of the end-to-end tests run in. */
  readonly timeZones: readonly [string, ...string[]];
  /** The locales (BCP 47 tags) the browsers of the end-to-end tests run in. */
  readonly locales: readonly [string, ...string[]];
  /** The name of the repository a hint runs in. */
  readonly hintRepository: string;
  /** The folders a hint runs from, relative to that repository (`""`: its root). */
  readonly hintDirectories: readonly string[];
  /** Whether the damage a hint repairs is staged, for each state a hint runs in. */
  readonly hintStaged: readonly boolean[];
}

/** The value of `json` under `key`. */
function at(json: object, key: (typeof MATRIX_KEYS)[number]): unknown {
  return Reflect.get(json, key);
}

/** The refusal of a matrix, in `words`, after the file it was read from when one is named. */
type Refuse = (words: string) => Error;

/** The refusals of a matrix read from `file`, or from no file when it is undefined. */
function refusalsOf(file: string | undefined): Refuse {
  return (words) => new Error(file === undefined ? words : `${file}: ${words}`);
}

/** The list of `key` when every item passes `item`. */
function listOf<T>(json: object, key: (typeof MATRIX_KEYS)[number], item: (value: unknown) => value is T, shape: string, refuse: Refuse): readonly T[] {
  const value = at(json, key);
  if (!Array.isArray(value) || !value.every(item)) {
    throw refuse(`invalid test matrix: ${key} must be ${shape}`);
  }
  return value;
}

/** Whether `value` is a positive safe integer. */
function isCount(value: unknown): value is number {
  // Number.isSafeInteger is false for every value but a number.
  return Number.isSafeInteger(value) && Number(value) > 0;
}

/** Whether `value` is a string. */
function isString(value: unknown): value is string {
  return typeof value === "string";
}

/** Whether `value` is a boolean. */
function isBoolean(value: unknown): value is boolean {
  return typeof value === "boolean";
}

/** Whether `value` is a width of the matrix's precisions. */
function isWidth(value: unknown): value is 32 | 64 {
  return value === 32 || value === 64;
}

/** The list of `key` when every item passes `item` and it holds one at least. */
function filledListOf<T>(json: object, key: (typeof MATRIX_KEYS)[number], item: (value: unknown) => value is T, shape: string, refuse: Refuse): readonly [T, ...T[]] {
  const [first, ...rest] = listOf(json, key, item, shape, refuse);
  if (first === undefined) {
    throw refuse(`invalid test matrix: ${key} must be ${shape}`);
  }
  return [first, ...rest];
}

/**
 * The test matrix `json` holds (the file's parsed text), each key checked.
 * @param json The matrix, as the file's text parses.
 * @param file The path of the file `json` was read from, which every refusal names first; none
 * for a matrix read from no file.
 * @throws {Error} when it is no object, holds other keys than the matrix's, or a key of another
 * shape, naming the key.
 */
export function parseTestMatrix(json: unknown, file?: string): TestMatrix {
  const refuse = refusalsOf(file);
  if (typeof json !== "object" || json === null || Array.isArray(json)) {
    throw refuse("the test matrix is no object");
  }
  if (Object.keys(json).sort().join() !== MATRIX_KEYS.join()) {
    throw refuse(`the test matrix must have exactly the keys ${MATRIX_KEYS.join(", ")}`);
  }
  const repository = at(json, "hint_repository");
  if (typeof repository !== "string") {
    throw refuse("invalid test matrix: hint_repository must be a string");
  }
  return {
    precisions: filledListOf(json, "precisions", isWidth, "a non-empty list of 32 and 64", refuse),
    sampleRates: filledListOf(json, "sample_rates", isCount, "a non-empty list of positive whole numbers", refuse),
    hostBufferSizes: filledListOf(json, "host_buffer_sizes", isCount, "a non-empty list of positive whole numbers", refuse),
    timeZones: filledListOf(json, "time_zones", isString, "a non-empty list of strings", refuse),
    locales: filledListOf(json, "locales", isString, "a non-empty list of strings", refuse),
    hintRepository: repository,
    hintDirectories: listOf(json, "hint_directories", isString, "a list of strings", refuse),
    hintStaged: listOf(json, "hint_staged", isBoolean, "a list of booleans", refuse),
  };
}

/**
 * The test matrix of the checkout holding `from` (this module by default), read from its
 * {@link MATRIX_FILE}.
 * @throws {Error} when no checkout holds `from` or its root lacks the file ({@link inCheckout});
 * naming the file when it cannot be read, is not UTF-8 or is no JSON, the error its cause; or what
 * {@link parseTestMatrix} refuses, naming the file first.
 */
export function testMatrix(from: URL = new URL(import.meta.url)): TestMatrix {
  const file = inCheckout(MATRIX_FILE, from);
  let json: unknown;
  try {
    // UTF-8 only, a byte that is none refused, not replaced; built here, where its failure is the
    // read's.
    json = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(readFileSync(file)));
  } catch (error) {
    throw new Error(`${fileURLToPath(file)}: no JSON test matrix`, { cause: error });
  }
  return parseTestMatrix(json, fileURLToPath(file));
}
