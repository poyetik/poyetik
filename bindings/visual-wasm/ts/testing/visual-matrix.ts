// The one TypeScript reader of the shared visual test matrix
// (`conformance/visual/test-matrix.json`), whose layout `spec/visual-design.md` section 7 writes
// ("The matrix's file"): every key named, each read whole, so that a key added to the file
// fails here until it is read, a wide integer is exact past 2^53, and every number is read as
// its text is written, by a scan of its own, never by a mechanism of one JavaScript version. The
// Rust reader is `visual-testkit`'s `read_visual_matrix`; both refuse every document of the
// refusals section 7 of that specification gives, each an edit of the real file. Test code, never built into dist/:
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

/** The largest side of an image, in pixels (`visual_core::ImageSize::MAX_SIDE`, held to it by a test). */
export const MAX_SIDE = 16_384;

/** The most pixels of an image (`visual_core::ImageSize::MAX_PIXELS`, held to it by a test). */
export const MAX_PIXELS = 2 ** 25;

/** The most images a second (`visual_core::ImageRate::MAX_PER_SECOND`, held to it by a test). */
export const MAX_PER_SECOND = 1000;

/** The characters that can open a JSON number. */
const NUMBER_START = /[-\d]/u;

/** The characters a JSON number is written with. */
const NUMBER_PART = /[-+.\deE]/u;

/**
 * Every number of the JSON text `text` as it is written, outside its strings: read by a scan of
 * the text itself, so that no reader of any JavaScript version decides it (JSON.parse gives `1e0`,
 * `1.0` and `-0` as the number 1 or 0, which the file never writes).
 * @param text A JSON text, already parsed.
 * @returns Its numbers' texts, in order.
 */
export function numberTexts(text: string): string[] {
  const numbers: string[] = [];
  let at = 0;
  // An index past the end reads `undefined`, which ends the scan, inside a string or out.
  for (let character = text[at]; character !== undefined; character = text[at]) {
    if (character === '"') {
      at += 1;
      for (let inside = text[at]; inside !== undefined && inside !== '"'; inside = text[at]) {
        at += inside === "\\" ? 2 : 1;
      }
      at += 1;
    } else if (NUMBER_START.test(character)) {
      const start = at;
      // `charAt` past the end gives "", which no number part matches: the loop ends there.
      while (NUMBER_PART.test(text.charAt(at))) {
        at += 1;
      }
      numbers.push(text.slice(start, at));
    } else {
      at += 1;
    }
  }
  return numbers;
}

/**
 * The greatest common divisor of `left` and `right`, by Euclid's algorithm (of `left` and 0, `left`).
 * @param left A nonnegative integer.
 * @param right A nonnegative integer.
 * @returns Their greatest common divisor.
 */
function gcd(left: bigint, right: bigint): bigint {
  return right === 0n ? left : gcd(right, left % right);
}

/**
 * Whether the fraction `numerator / denominator` is reduced: its terms have no common divisor but 1.
 * @param numerator Its numerator.
 * @param denominator Its denominator.
 * @returns Whether it is reduced.
 */
function reduced(numerator: bigint | number, denominator: number): boolean {
  return gcd(BigInt(numerator), BigInt(denominator)) === 1n;
}

/**
 * The 32-bit unsigned integer `value`, as the file writes one: a JSON number.
 * @param value The value read.
 * @param where Where it is, for the error.
 * @returns The integer.
 * @throws {Error} When it is not a number up to 2^32 - 1: every number of the file is already
 * written as a decimal integer ({@link numberTexts}), so none is negative or a fraction.
 */
function word(value: unknown, where: string): number {
  if (typeof value !== "number" || value > WORD) {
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
 * The rate `value`, as `visual_core::ImageRate::new` accepts one: a reduced fraction of images
 * a second, from 1 to {@link MAX_PER_SECOND}.
 * @param value The value read.
 * @param where Where it is, for the errors.
 * @returns The rate's terms.
 * @throws {Error} As {@link pair} does, and when a term is 0, the fraction is not reduced, or the rate is outside 1 to {@link MAX_PER_SECOND} a second.
 */
function rate(value: unknown, where: string): Pair {
  const [numerator, denominator] = pair(value, where);
  // A zero denominator puts any numerator above the maximum, and 0/0 is not reduced (its divisor is 0).
  if (numerator < denominator || numerator > denominator * MAX_PER_SECOND || !reduced(numerator, denominator)) {
    throw new Error(`test-matrix.json: ${where} is no reduced rate from 1 to ${String(MAX_PER_SECOND)} images a second`);
  }
  return [numerator, denominator];
}

/**
 * The size `value`, a width and a height each from 1 to {@link MAX_SIDE}.
 * @param value The value read.
 * @param where Where it is, for the errors.
 * @returns The size.
 * @throws {Error} As {@link pair} does, when a side is 0 or above {@link MAX_SIDE}, and when it has more than {@link MAX_PIXELS} pixels.
 */
function size(value: unknown, where: string): Pair {
  const read = pair(value, where);
  if (read.some((side) => side === 0 || side > MAX_SIDE)) {
    throw new Error(`test-matrix.json: ${where} has a side outside 1 to ${String(MAX_SIDE)}`);
  }
  if (read[0] * read[1] > MAX_PIXELS) {
    throw new Error(`test-matrix.json: ${where} has more than ${String(MAX_PIXELS)} pixels`);
  }
  return read;
}

/**
 * The shutter `value`, a share of the image period from 0 to 1.
 * @param value The value read.
 * @param where Where it is, for the errors.
 * @returns The shutter's terms.
 * @throws {Error} As {@link pair} does, and when its denominator is 0 or below its numerator, or the fraction is not reduced.
 */
function shutter(value: unknown, where: string): Pair {
  const read = pair(value, where);
  // A zero denominator puts any numerator above it, and 0/0 is not reduced (its divisor is 0).
  if (read[0] > read[1] || !reduced(read[0], read[1])) {
    throw new Error(`test-matrix.json: ${where} is no reduced share from 0 to 1`);
  }
  return read;
}

/**
 * The JSON text `text`, parsed.
 * @param text The file's text.
 * @returns Its value.
 * @throws {Error} When it is not JSON, in the reader's own words, never the engine's.
 */
function parsed(text: string): unknown {
  try {
    const json: unknown = JSON.parse(text);
    return json;
  } catch {
    throw new Error("test-matrix.json is not JSON");
  }
}

/**
 * Reads the shared visual test matrix from its file's text.
 * @param text The file's text.
 * @returns Every key of it, read.
 * @throws {Error} When the text is not JSON, its keys are not exactly {@link MATRIX_KEYS}, a key is written twice, or a value is not as the layout writes it.
 */
export function readVisualMatrix(text: string): VisualMatrix {
  const json = parsed(text);
  if (typeof json !== "object" || json === null || Array.isArray(json)) {
    throw new Error("test-matrix.json is not a JSON object");
  }
  const written = numberTexts(text).find((number) => !DECIMAL.test(number));
  if (written !== undefined) {
    throw new Error(`test-matrix.json: the number ${written} is not written as a decimal integer`);
  }
  const keys = Object.keys(json).sort();
  if (keys.join(",") !== MATRIX_KEYS.join(",")) {
    throw new Error(`test-matrix.json: keys ${keys.join(", ")}, not exactly ${MATRIX_KEYS.join(", ")}`);
  }
  // JSON.parse keeps the last of two equal keys: each key's quoted name occurs once in the text,
  // since no value of the layout holds one.
  const twice = MATRIX_KEYS.find((key) => text.split(`"${key}"`).length !== 2);
  if (twice !== undefined) {
    throw new Error(`test-matrix.json: the key ${twice} is written twice`);
  }
  const read = (key: (typeof MATRIX_KEYS)[number]): unknown => Reflect.get(json, key);
  return {
    rates: list(read("image_rates"), "image_rates", rate),
    sizes: list(read("image_sizes"), "image_sizes", size),
    indices: list(read("image_indices"), "image_indices", (item, where) => wide(item, LAST_INDEX, where)),
    shutters: list(read("shutters"), "shutters", shutter),
    instants: list(read("instants"), "instants", (item, where) => {
      const [numerator, denominator] = two(item, where);
      const instant = { numerator: wide(numerator, NUMERATOR_BOUND - 1n, `${where}[0]`), denominator: word(denominator, `${where}[1]`) };
      if (instant.denominator === 0 || !reduced(instant.numerator, instant.denominator)) {
        throw new Error(`test-matrix.json: ${where} is no reduced instant with a nonzero denominator`);
      }
      return instant;
    }),
  };
}
