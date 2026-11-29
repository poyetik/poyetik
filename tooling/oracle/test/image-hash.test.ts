import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { ImageHasher, imageHeader, imageTrailer, LINEAR_RGBA_F32, type ImageSequence } from "../src/image-hash.ts";
import { once } from "./fixtures.ts";

/**
 * The known-answer vectors of the specification, found by walking up from this file: the
 * tests also run from a copy of the package (mutation testing sandbox), deeper in the
 * repository.
 */
function vectorsFile(): URL {
  for (let directory = new URL("./", import.meta.url); directory.pathname !== "/"; directory = new URL("../", directory)) {
    const candidate = new URL("spec/image-hash-vectors.json", directory);
    if (existsSync(candidate)) {
      return candidate;
    }
  }
  throw new Error("spec/image-hash-vectors.json not found");
}

/** Reads a field of a JSON object. */
function field(json: unknown, key: string): unknown {
  return typeof json === "object" && json !== null ? Reflect.get(json, key) : undefined;
}

/** Reads a text field. */
function text(json: unknown, key: string): string {
  const value = field(json, key);
  if (typeof value !== "string") {
    throw new TypeError(`${key} is not a string`);
  }
  return value;
}

/** Reads a whole-number field. */
function integer(json: unknown, key: string): number {
  const value = field(json, key);
  if (typeof value !== "number" || !Number.isSafeInteger(value)) {
    throw new TypeError(`${key} is not a whole number`);
  }
  return value;
}

/** Reads a list field. */
function list(json: unknown, key: string): unknown[] {
  const value = field(json, key);
  if (!Array.isArray(value)) {
    throw new TypeError(`${key} is not a list`);
  }
  return value;
}

/** The vectors file, parsed. */
const SPEC: unknown = JSON.parse(readFileSync(vectorsFile(), "utf8"));

/** A known-answer vector: a sequence, the bytes of its values, the bytes it hashes and its hash. */
interface Vector {
  /** Name of the vector, shown in the test title. */
  readonly name: string;
  /** What its header declares. */
  readonly sequence: ImageSequence;
  /** The number of images. */
  readonly images: bigint;
  /** The bytes of every value of every image, as a file of 32-bit floats holds them. */
  readonly values: Uint8Array;
  /** The exact bytes the hash covers, as the specification gives them. */
  readonly bytes: Buffer;
  /** The expected SHA-256 of those bytes, in lowercase hexadecimal. */
  readonly sha256: string;
}

/** The vector `raw` of the specification, read. */
function read(raw: unknown): Vector {
  const rate = list(raw, "rate");
  const images = list(raw, "images").map((image) => list({ image }, "image"));
  const bits = images.flat();
  const values = new Uint8Array(4 * bits.length);
  const view = new DataView(values.buffer);
  bits.forEach((digits, index) => {
    view.setUint32(4 * index, Number.parseInt(String(digits), 16), true);
  });
  return {
    name: text(raw, "name"),
    sequence: {
      rate: [Number(rate[0]), Number(rate[1])],
      width: integer(raw, "width"),
      height: integer(raw, "height"),
      encoding: integer(raw, "encoding"),
    },
    images: BigInt(images.length),
    values,
    bytes: Buffer.from(text(raw, "bytes"), "hex"),
    sha256: text(raw, "sha256"),
  };
}

/** Every vector of the specification, read on first use (see `once`). */
const vectors = once((): readonly Vector[] => list(SPEC, "vectors").map(read));

/** The hash of `vector`, its values given in pieces of at most `piece` bytes. */
function hashed(vector: Vector, piece: number): string {
  const hasher = new ImageHasher(vector.sequence);
  for (let at = 0; at < vector.values.length; at += piece) {
    hasher.update(vector.values.subarray(at, at + piece));
  }
  return hasher.digest(vector.images);
}

/** A sequence of `width` × `height` images at 60 per second, in the one encoding. */
function sequence(width: number, height: number): ImageSequence {
  return { rate: [60, 1], width, height, encoding: LINEAR_RGBA_F32 };
}

test("reads every known-answer vector of the specification, each of the one encoding", () => {
  expect(text(SPEC, "scheme")).toBe("image-hash/1");
  expect(vectors().length).toBeGreaterThanOrEqual(5);
  expect(vectors().map((vector) => vector.sequence.encoding)).toStrictEqual(vectors().map(() => LINEAR_RGBA_F32));
  expect(vectors().some((vector) => vector.images === 0n)).toBe(true);
  expect(vectors().some((vector) => vector.images > 1n)).toBe(true);
});

test.each(list(SPEC, "vectors").map((raw) => ({ name: text(raw, "name"), raw })))("reproduces the known-answer vector $name, its bytes and its hash", ({ raw }) => {
  const vector = read(raw);
  const bytes = Buffer.concat([imageHeader(vector.sequence), vector.values, imageTrailer(vector.images)]);
  expect(bytes.toString("hex")).toBe(vector.bytes.toString("hex"));
  expect(createHash("sha256").update(bytes).digest("hex")).toBe(vector.sha256);
  expect(hashed(vector, Math.max(vector.values.length, 1))).toBe(vector.sha256);
});

test.each([1, 3, 4, 5, 16, 17])("gives the same hash whatever pieces the values arrive in: %i byte(s) at a time", (piece) => {
  for (const vector of vectors()) {
    expect(hashed(vector, piece), vector.name).toBe(vector.sha256);
  }
});

test("hashes the worked example of the specification", () => {
  const values = new Uint8Array(16);
  const view = new DataView(values.buffer);
  for (let index = 0; index < 4; index += 1) {
    view.setFloat32(4 * index, 1, true);
  }
  const hasher = new ImageHasher({ rate: [30_000, 1001], width: 1, height: 1, encoding: 1 });
  hasher.update(values);
  expect(hasher.digest(1n)).toBe("14fcb3f12d773b2c2b208fe6aba27217e69e6b296ae0383e96fa611a98831dd4");
});

test("refuses a digest of values that are not exactly the images declared, one byte short or over", () => {
  const short = new ImageHasher(sequence(2, 1));
  short.update(new Uint8Array(31));
  expect(() => short.digest(1n)).toThrow(new RangeError("31 bytes of values are not 1 image(s) of 32 bytes"));
  const over = new ImageHasher(sequence(2, 1));
  over.update(new Uint8Array(33));
  expect(() => over.digest(1n)).toThrow(new RangeError("33 bytes of values are not 1 image(s) of 32 bytes"));
  const none = new ImageHasher(sequence(1, 3));
  expect(() => none.digest(2n)).toThrow(new RangeError("0 bytes of values are not 2 image(s) of 48 bytes"));
  const two = new ImageHasher(sequence(1, 3));
  two.update(new Uint8Array(48));
  two.update(new Uint8Array(48));
  expect(two.digest(2n)).toMatch(/^[0-9a-f]{64}$/);
});

test.each([
  ["rate's numerator", { ...sequence(1, 1), rate: [-1, 1] }, -1],
  ["rate's denominator", { ...sequence(1, 1), rate: [1, 2 ** 32] }, 2 ** 32],
  ["width", sequence(1.5, 1), 1.5],
  ["height", sequence(1, Number.NaN), Number.NaN],
  ["encoding", { ...sequence(1, 1), encoding: -0.5 }, -0.5],
] as const)("refuses a header whose %s is not an unsigned 32-bit integer", (name, refused, value) => {
  expect(() => imageHeader(refused)).toThrow(new RangeError(`the ${name} must be an unsigned 32-bit integer, not ${String(value)}`));
  expect(() => new ImageHasher(refused)).toThrow(new RangeError(`the ${name} must be an unsigned 32-bit integer, not ${String(value)}`));
});

test("writes every field of a header at its bounds, little-endian", () => {
  const largest = 0xffff_ffff;
  const header = imageHeader({ rate: [largest, 0], width: largest, height: 1, encoding: 0 });
  expect(Buffer.from(header).toString("hex")).toBe(`${Buffer.from("image-hash/1").toString("hex")}ffffffff00000000ffffffff0100000000000000`);
});

test("writes the number of images at its bounds and refuses one outside them", () => {
  expect(Buffer.from(imageTrailer(0n)).toString("hex")).toBe("0000000000000000");
  expect(Buffer.from(imageTrailer((1n << 64n) - 1n)).toString("hex")).toBe("ffffffffffffffff");
  expect(Buffer.from(imageTrailer(0x0102n)).toString("hex")).toBe("0201000000000000");
  expect(() => imageTrailer(-1n)).toThrow(new RangeError("the number of images must be an unsigned 64-bit integer, not -1"));
  expect(() => imageTrailer(1n << 64n)).toThrow(new RangeError("the number of images must be an unsigned 64-bit integer, not 18446744073709551616"));
  expect(() => new ImageHasher(sequence(1, 1)).digest(-1n)).toThrow(new RangeError("the number of images must be an unsigned 64-bit integer, not -1"));
});
