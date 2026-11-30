/**
 * The square as `spec/visual-design.md` (sections 4 and 6) defines it, computed again from
 * that text alone, in exact integers: where it stands in each image, and the bits every
 * pixel of a row must hold. The oracle compares the images the renderer exported with these,
 * value by value, so that a renderer and its own reference cannot agree on the same mistake.
 */

import { PIXEL_BYTES, VALUE_BYTES } from "./image-hash.ts";
import { FULL_SIDE, type VisualCase } from "./visual-inputs.ts";

/** Subpixel units per pixel side (`spec/visual-design.md`, section 4). */
export const SUBPIXELS = 4096;

/** The coverage of a whole pixel: 4096², the denominator of every intensity. */
const FULL_COVERAGE = SUBPIXELS * SUBPIXELS;

/** Where the square stands in one image, in subpixel units: whole numbers of at most 2²⁶, exact as numbers. */
export interface Placement {
  /** Its left edge, from the image's left edge. */
  readonly left: number;
  /** Its top edge, from the image's top edge. */
  readonly top: number;
  /** Its side. */
  readonly side: number;
}

/**
 * Where the square of `declared` stands in image `index`: for an image rate `p / q`, a cycle
 * of `a / b` seconds, an image `W` × `H` subpixel units and a side `s` (the case's side times
 * `H`, over 65 536, rounded down), the remainder `r = index q b mod p a`, the left edge
 * `⌊r max(W − s, 0) / (p a)⌋` and the top edge `⌊(H − s) / 2⌋`. Computed in big integers:
 * `index q b` exceeds 2⁵³ (it stays below 2¹²⁸), and every result is at most 2²⁶, so it fits a
 * number exactly.
 */
export function placement(declared: VisualCase, index: bigint): Placement {
  const [images, seconds] = declared.rate;
  const [cycleSeconds, cycles] = declared.square.cycle;
  const width = BigInt(declared.width) * BigInt(SUBPIXELS);
  const height = BigInt(declared.height) * BigInt(SUBPIXELS);
  const side = (BigInt(declared.square.side) * height) / BigInt(FULL_SIDE);
  // p a and index q b: the rate is p / q images per second, a cycle a / b seconds.
  const period = BigInt(images) * BigInt(cycleSeconds);
  const remainder = (index * BigInt(seconds) * BigInt(cycles)) % period;
  // W − s, at most 2²⁶ either way: exact as a number.
  const travel = BigInt(Math.max(Number(width - side), 0));
  return { left: Number((remainder * travel) / period), top: Number((height - side) / 2n), side: Number(side) };
}

/** How much of the span `[from, from + SUBPIXELS)` the span `[start, end)` covers, in subpixel units. */
function overlap(from: number, start: number, end: number): number {
  return Math.max(0, Math.min(end, from + SUBPIXELS) - Math.max(start, from));
}

/**
 * Writes into `into` the bytes row `row` of an image must hold, the square at `where`, one
 * pixel per {@link PIXEL_BYTES} of it (its length a whole number of pixels, the image's width): every pixel's red, green and blue the exact area of it
 * the square covers over 4096² (`coverage / 2²⁴`, a float with no rounding), and its alpha 1,
 * white on opaque black; each value's bits little-endian, as the exported file holds them.
 * Every byte of `into` is rewritten, whatever it held, so that one buffer serves every row
 * of a check without a row allocated per row.
 */
export function writeExpectedRow(into: Uint8Array, where: Placement, row: number): void {
  const view = new DataView(into.buffer, into.byteOffset, into.byteLength);
  const tall = overlap(row * SUBPIXELS, where.top, where.top + where.side);
  for (let at = 0; at < into.byteLength; at += PIXEL_BYTES) {
    const column = at / PIXEL_BYTES;
    const intensity = (tall * overlap(column * SUBPIXELS, where.left, where.left + where.side)) / FULL_COVERAGE;
    view.setFloat32(at, intensity, true);
    view.setFloat32(at + VALUE_BYTES, intensity, true);
    view.setFloat32(at + 2 * VALUE_BYTES, intensity, true);
    view.setFloat32(at + 3 * VALUE_BYTES, 1, true);
  }
}
