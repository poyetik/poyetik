// The one TypeScript reader of the shared visual test matrix
// (`conformance/visual/test-matrix.json`), whose layout `spec/visual-design.md` section 7 writes
// ("The matrix's file"): every key named, each read whole, so that a key added to the file
// fails here until it is read, and a wide integer is exact past 2^53. The Rust reader is
// `visual-testkit`'s `matches_the_shared_json_matrix`. Test code, never built into dist/:
// measured and mutated as the package's sources are.

/** A pair of 32-bit unsigned integers: a rate, a size or a shutter, numerator or width first. */
export type Pair = readonly [number, number];

/** An instant on no image grid: its numerator, below 2^96, over its 32-bit denominator. */
export interface MatrixInstant {
  /** The numerator, exact. */
  readonly numerator: bigint;
  /** The denominator. */
  readonly denominator: number;
}

/** The visual test matrix, every key of its file read. */
export interface VisualMatrix {
  /** The image rates, images per second as numerator then denominator. */
  readonly rates: readonly Pair[];
  /** The image sizes, width then height. */
  readonly sizes: readonly Pair[];
  /** The image indices, exact to 2^64 - 1. */
  readonly indices: readonly bigint[];
  /** The shutters, a share of the image period as numerator then denominator. */
  readonly shutters: readonly Pair[];
  /** The instants on no image grid. */
  readonly instants: readonly MatrixInstant[];
}

/** The file's keys, sorted: a file with another key, or without one of these, is refused. */
export const MATRIX_KEYS = ["image_indices", "image_rates", "image_sizes", "instants", "shutters"] as const;

/** The largest 32-bit unsigned integer, the widest a number of the file holds. */
const WORD = 2 ** 32 - 1;

/** The largest image index, 2^64 - 1. */
const LAST_INDEX = 2n ** 64n - 1n;

/** The bound of an instant's numerator, 2^96 (`visual_core::Instant::NUMERATOR_BOUND`), excluded. */
const NUMERATOR_BOUND = 2n ** 96n;

/** A decimal string as the file writes a wide integer: no sign, no leading zero, digits only. */
const DECIMAL = /^(?:0|[1-9]\d*)$/u;

/**
 * The 32-bit unsigned integer `value`, as the file writes one: a JSON number.
 * @param value The value read.
 * @param where Where it is, for the error.
 * @returns The integer.
 * @throws {Error} When it is not a number that is an integer from 0 to 2^32 - 1.
 */
function word(value: unknown, where: string): number {
  if (typeof value !== "number" || !Number.isInteger(value) || value < 0 || value > WORD) {
    throw new Error(`test-matrix.json: ${where} is not a 32-bit unsigned integer`);
  }
  return value;
}

/**
 * The wide integer `value`, as the file writes one: a decimal string.
 * @param value The value read.
 * @param bound The bound it must be at most.
 * @param where Where it is, for the error.
 * @returns The integer.
 * @throws {Error} When it is not a decimal string with no sign and no leading zero, or is above `bound`.
 */
function wide(value: unknown, bound: bigint, where: string): bigint {
  if (typeof value !== "string" || !DECIMAL.test(value)) {
    throw new Error(`test-matrix.json: ${where} is not a decimal string`);
  }
  const read = BigInt(value);
  if (read > bound) {
    throw new Error(`test-matrix.json: ${where} is above ${String(bound)}`);
  }
  return read;
}

/**
 * The list `value`, each of its entries read by `entry`.
 * @param value The value read.
 * @param key Its key, for the errors.
 * @param entry Reads one entry, given its place.
 * @returns The entries read.
 * @throws {Error} When it is not a list, or as `entry` throws.
 */
function list<T>(value: unknown, key: string, entry: (item: unknown, where: string) => T): T[] {
  if (!Array.isArray(value)) {
    throw new Error(`test-matrix.json: ${key} is not a list`);
  }
  return value.map((item: unknown, at) => entry(item, `${key}[${String(at)}]`));
}

/**
 * The two entries of the list `value`.
 * @param value The value read.
 * @param where Where it is, for the error.
 * @returns Its two entries.
 * @throws {Error} When it is not a list of two.
 */
function two(value: unknown, where: string): readonly [unknown, unknown] {
  if (!Array.isArray(value) || value.length !== 2) {
    throw new Error(`test-matrix.json: ${where} is not a pair`);
  }
  const first: unknown = value[0];
  const second: unknown = value[1];
  return [first, second];
}

/**
 * The pair of 32-bit unsigned integers `value`.
 * @param value The value read.
 * @param where Where it is, for the errors.
 * @returns The pair.
 * @throws {Error} As {@link two} and {@link word} do.
 */
function pair(value: unknown, where: string): Pair {
  const [first, second] = two(value, where);
  return [word(first, `${where}[0]`), word(second, `${where}[1]`)];
}

/**
 * Reads the shared visual test matrix from its file's text.
 * @param text The file's text.
 * @returns Every key of it, read.
 * @throws {Error} When the text is not JSON, its keys are not exactly {@link MATRIX_KEYS}, or a value is not as the layout writes it.
 */
export function readVisualMatrix(text: string): VisualMatrix {
  const json: unknown = JSON.parse(text);
  if (typeof json !== "object" || json === null || Array.isArray(json)) {
    throw new Error("test-matrix.json is not a JSON object");
  }
  const keys = Object.keys(json).sort();
  if (keys.join(",") !== MATRIX_KEYS.join(",")) {
    throw new Error(`test-matrix.json: keys ${keys.join(", ")}, not exactly ${MATRIX_KEYS.join(", ")}`);
  }
  const read = (key: (typeof MATRIX_KEYS)[number]): unknown => Reflect.get(json, key);
  return {
    rates: list(read("image_rates"), "image_rates", pair),
    sizes: list(read("image_sizes"), "image_sizes", pair),
    indices: list(read("image_indices"), "image_indices", (item, where) => wide(item, LAST_INDEX, where)),
    shutters: list(read("shutters"), "shutters", pair),
    instants: list(read("instants"), "instants", (item, where) => {
      const [numerator, denominator] = two(item, where);
      return { numerator: wide(numerator, NUMERATOR_BOUND - 1n, `${where}[0]`), denominator: word(denominator, `${where}[1]`) };
    }),
  };
}
