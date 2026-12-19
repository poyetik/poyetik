import { readdirSync, readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { placement, SUBPIXELS, writeExpectedRow, type Placement } from "../src/square.ts";
import { parseVisualCase, type VisualCase } from "../src/visual-inputs.ts";
import { expectedRow, imageHashOf } from "./fixtures.ts";
import { inCheckout } from "@poyetik/config/checkout";

/**
 * The visual conformance corpus, found by walking up from this file: the tests also run from
 * a copy of the package (mutation testing sandbox), deeper in the repository.
 */
function corpus(): URL {
  return new URL("./", inCheckout("conformance/visual/references.json", new URL(import.meta.url)));
}

/** The most pixels a case of the corpus may render to be checked here: the larger ones are the oracle's run on exported files. */
const CHECKED_PIXELS = 1 << 20;

/** A case `width` × `height` pixels at `rate`, its square of `side` sweeping once per `cycle`. */
function squareCase(width: number, height: number, side: number, rate: readonly [number, number] = [60, 1], cycle: readonly [number, number] = [1, 1]): VisualCase {
  return { rate, width, height, first: 0n, images: 1, square: { side, cycle } };
}

/** The values of `row`, read back as floats: four per pixel, red, green, blue, alpha. */
function floats(row: Uint8Array): number[] {
  const view = new DataView(row.buffer);
  return Array.from({ length: row.length / 4 }, (_value, index) => view.getFloat32(4 * index, true));
}

/** The bits of the values of `row`, as unsigned 32-bit integers. */
function bits(row: Uint8Array): number[] {
  const view = new DataView(row.buffer);
  return Array.from({ length: row.length / 4 }, (_value, index) => view.getUint32(4 * index, true));
}

test("places a square of half the height sweeping a 4 × 2 image once a second at 60 images per second, worked by hand", () => {
  // H = 8192 and W = 16 384 subpixel units, s = 32 768 × 8192 / 65 536 = 4096, so the left
  // edge travels 12 288 units over a period p a = 60: ⌊r × 12 288 / 60⌋ = ⌊204.8 r⌋.
  const square = squareCase(4, 2, 32_768);
  expect(placement(square, 0n)).toStrictEqual({ left: 0, top: 2048, side: 4096 });
  expect(placement(square, 1n)).toStrictEqual({ left: 204, top: 2048, side: 4096 });
  expect(placement(square, 59n)).toStrictEqual({ left: 12_083, top: 2048, side: 4096 });
  expect(placement(square, 60n)).toStrictEqual({ left: 0, top: 2048, side: 4096 });
  expect(placement(square, 61n)).toStrictEqual({ left: 204, top: 2048, side: 4096 });
});

test("reads the rate and the cycle as fractions, each term where the definition puts it", () => {
  // r = n q b mod p a, left = ⌊r × 12 288 / (p a)⌋: at 30 000 / 1001 images per second and a
  // cycle of 3 / 2 seconds, p a = 90 000 and image 7 gives r = 7 × 1001 × 2 = 14 014.
  const square = squareCase(4, 2, 32_768, [30_000, 1001], [3, 2]);
  expect(placement(square, 7n).left).toBe(Math.floor((14_014 * 12_288) / 90_000));
  // Swapping the terms of either fraction moves the square elsewhere.
  expect(placement(squareCase(4, 2, 32_768, [1001, 30_000], [3, 2]), 7n).left).not.toBe(placement(square, 7n).left);
  expect(placement(squareCase(4, 2, 32_768, [30_000, 1001], [2, 3]), 7n).left).not.toBe(placement(square, 7n).left);
});

test("rounds the side down to a subpixel unit and the top edge down, for an odd height", () => {
  // H = 3 × 4096 = 12 288, s = ⌊12 288 × 21 845 / 65 536⌋ = 4095, top = ⌊(12 288 − 4095) / 2⌋ = 4096.
  expect(placement(squareCase(2, 3, 21_845), 0n)).toStrictEqual({ left: 0, top: 4096, side: 4095 });
  // s = ⌊4096 × 3 / 65 536⌋ = 0: a square too small for one subpixel unit has no side.
  expect(placement(squareCase(1, 1, 3), 0n)).toStrictEqual({ left: 0, top: 2048, side: 0 });
});

test("keeps a square as wide as the image or wider still, clipped on the right", () => {
  // A full-height square in a 1 × 4 image is 16 384 units wide, wider than the 4096 of the image.
  expect(placement(squareCase(1, 4, 65_536), 37n)).toStrictEqual({ left: 0, top: 0, side: 16_384 });
  // At its extreme, a full-height side of the tallest image: 16 384 rows of 4096 subpixels, 2²⁶.
  expect(placement(squareCase(1, 16_384, 65_536), 5n)).toStrictEqual({ left: 0, top: 0, side: 2 ** 26 });
  // Exactly as wide: nothing to travel.
  expect(placement(squareCase(1, 1, 65_536), 13n)).toStrictEqual({ left: 0, top: 0, side: 4096 });
});

test("places the square of the last index exactly, its product with the terms far beyond a number's precision", () => {
  const last = (1n << 64n) - 1n;
  const square = squareCase(16_384, 1, 1, [1000, 1], [0xffff_ffff, 0xffff_fffe]);
  // Worked out once in Python's big integers from the definition, not from this code: p a =
  // 1000 × 4294967295, r = (2⁶⁴ − 1) × 1 × 4294967294 mod p a = 1365799599810, a side of
  // 1 × 4096 / 65536 = 0 subpixels, so a travel of 16384 × 4096 = 2²⁶, and ⌊r × 2²⁶ / (p a)⌋ =
  // 21340618; the top edge is ⌊(4096 − 0) / 2⌋ = 2048. The corpus case square-last-images-at-extreme-terms checks such terms on the
  // renderer's exported images.
  expect(placement(square, last)).toStrictEqual({ left: 21_340_618, top: 2048, side: 0 });
});

test("writes a row's exact coverage as each pixel's red, green and blue, and an alpha of 1", () => {
  const where: Placement = { left: 204, top: 2048, side: 4096 };
  // Each row covers 2048 units of the square's height; columns 0 and 1 cover 3892 and 204 of its width.
  const expected = [(2048 * 3892) / 2 ** 24, (2048 * 204) / 2 ** 24, 0, 0];
  for (const row of [0, 1]) {
    expect(floats(expectedRow(where, 4, row))).toStrictEqual(expected.flatMap((value) => [value, value, value, 1]));
  }
  expect(floats(expectedRow(where, 4, 2))).toStrictEqual([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1]);
});

test("rewrites every byte of the row it is given, whatever it held and wherever it starts", () => {
  const first: Placement = { left: 204, top: 2048, side: 4096 };
  const second: Placement = { left: 9000, top: 4096, side: 2048 };
  // 16 bytes a pixel (4 channels of 4 bytes). A row of 3 pixels inside a larger buffer, at a
  // byte offset, every byte first set to 0xff (a NaN pattern no row holds), then written for one
  // placement and again for another: each time it must hold exactly a fresh row's bytes, and
  // the bytes around it stay untouched.
  const whole = new Uint8Array(3 * 16 + 8).fill(0xff);
  const into = whole.subarray(4, 4 + 3 * 16);
  writeExpectedRow(into, first, 0);
  expect(Array.from(into)).toStrictEqual(Array.from(expectedRow(first, 3, 0)));
  writeExpectedRow(into, second, 1);
  expect(Array.from(into)).toStrictEqual(Array.from(expectedRow(second, 3, 1)));
  expect(Array.from(expectedRow(second, 3, 1))).not.toStrictEqual(Array.from(expectedRow(first, 3, 0)));
  expect([...whole.subarray(0, 4), ...whole.subarray(4 + 3 * 16)]).toStrictEqual(Array<number>(8).fill(0xff));
});

test("writes an empty pixel as +0 and a covered one as the float of its coverage, little-endian", () => {
  const row = expectedRow({ left: 0, top: 0, side: SUBPIXELS }, 2, 0);
  expect(bits(row)).toStrictEqual([0x3f80_0000, 0x3f80_0000, 0x3f80_0000, 0x3f80_0000, 0, 0, 0, 0x3f80_0000]);
  expect(Array.from(row.subarray(0, 4))).toStrictEqual([0, 0, 0x80, 0x3f]);
  // The smallest coverage, one subpixel unit squared: 2⁻²⁴, a normal float.
  expect(floats(expectedRow({ left: 4095, top: 4095, side: 1 }, 1, 0))).toStrictEqual([2 ** -24, 2 ** -24, 2 ** -24, 1]);
});

test("covers, summed over an image, exactly the area of the square inside it, for squares at every edge", () => {
  const cases: readonly [Placement, number, number][] = [
    [{ left: 0, top: 0, side: 0 }, 3, 2],
    [{ left: 1, top: 4095, side: 8191 }, 3, 3],
    [{ left: 5000, top: 17, side: 4096 * 3 }, 3, 4],
    [{ left: 0, top: 0, side: 4096 * 5 }, 2, 5],
    [{ left: 12_287, top: 6143, side: 1 }, 3, 2],
  ];
  for (const [where, width, height] of cases) {
    let covered = 0;
    for (let row = 0; row < height; row += 1) {
      const values = floats(expectedRow(where, width, row));
      for (let pixel = 0; pixel < width; pixel += 1) {
        covered += (values[4 * pixel] ?? Number.NaN) * 2 ** 24;
      }
    }
    const across = Math.min(where.left + where.side, width * SUBPIXELS) - where.left;
    const down = Math.min(where.top + where.side, height * SUBPIXELS) - where.top;
    expect(covered, JSON.stringify(where)).toBe(Math.max(across, 0) * Math.max(down, 0));
  }
});

test("renders, from the definition alone, the reference hash of every case of the corpus up to a million pixels", () => {
  const references: unknown = JSON.parse(readFileSync(new URL("references.json", corpus()), "utf8"));
  const names = readdirSync(new URL("cases/", corpus())).filter((file) => file.endsWith(".json"));
  const left: string[] = [];
  for (const file of names) {
    const name = file.slice(0, -".json".length);
    const declared = parseVisualCase(readFileSync(new URL(`cases/${file}`, corpus()), "utf8"), name);
    if (declared.width * declared.height * declared.images <= CHECKED_PIXELS) {
      expect(imageHashOf(declared), name).toBe(typeof references === "object" && references !== null ? Reflect.get(references, name) : undefined);
    } else {
      left.push(name);
    }
  }
  // Every case but the two over a million pixels (120 images of 320 × 180, and one of
  // 8192 × 4096), which the oracle checks on the exported files instead.
  expect(left.toSorted()).toStrictEqual(["square-320x180-at-60", "square-largest-image-at-50"]);
});
