/**
 * The image hash (`image-hash/1`, specified in `spec/image-hash.md`), computed with Node's
 * own SHA-256 as a sequence is read: the header first, then the bits of every value as they
 * arrive, in any pieces, and the number of images last, so that an image sequence larger
 * than memory is hashed without being held whole.
 */

import { createHash, type Hash } from "node:crypto";

/** The code of the one color encoding so far: linear-light BT.709 RGBA, 32-bit floats, premultiplied alpha. */
export const LINEAR_RGBA_F32 = 1;

/** The ASCII tag of the scheme, without terminator. */
const TAG = "image-hash/1";

/** The bytes of one value: a 32-bit float. */
export const VALUE_BYTES = 4;

/** The values of one pixel: red, green, blue, alpha. */
export const PIXEL_VALUES = 4;

/** The bytes of one pixel: its four values. */
export const PIXEL_BYTES = PIXEL_VALUES * VALUE_BYTES;

/** The largest unsigned 32-bit integer. */
const U32_MAX = 0xffff_ffff;

/** The largest unsigned 64-bit integer. */
const U64_MAX = (1n << 64n) - 1n;

/** What the header of a sequence declares. */
export interface ImageSequence {
  /** Images per second: numerator, then denominator, each an unsigned 32-bit integer. */
  readonly rate: readonly [number, number];
  /** The width of every image, in pixels, an unsigned 32-bit integer. */
  readonly width: number;
  /** The height of every image, in pixels, an unsigned 32-bit integer. */
  readonly height: number;
  /** The color encoding, by its code, an unsigned 32-bit integer. */
  readonly encoding: number;
}

/**
 * Checks that `value`, the field `name` of a header, is an unsigned 32-bit integer.
 * @throws {RangeError} Naming the field and the value, when it is not.
 */
function u32(value: number, name: string): number {
  if (!Number.isInteger(value) || value < 0 || value > U32_MAX) {
    throw new RangeError(`the ${name} must be an unsigned 32-bit integer, not ${String(value)}`);
  }
  return value;
}

/**
 * The hashed bytes before the values: the tag, then the rate's numerator and denominator,
 * the width, the height and the encoding, each an unsigned 32-bit little-endian integer.
 * @throws {RangeError} When a field is not an unsigned 32-bit integer: a hash of a field
 * cut to 32 bits would name another sequence.
 */
export function imageHeader(sequence: ImageSequence): Uint8Array {
  const fields = [
    u32(sequence.rate[0], "rate's numerator"),
    u32(sequence.rate[1], "rate's denominator"),
    u32(sequence.width, "width"),
    u32(sequence.height, "height"),
    u32(sequence.encoding, "encoding"),
  ];
  const bytes = new Uint8Array(TAG.length + fields.length * 4);
  bytes.set(new TextEncoder().encode(TAG));
  const view = new DataView(bytes.buffer);
  fields.forEach((value, index) => {
    view.setUint32(TAG.length + index * 4, value, true);
  });
  return bytes;
}

/**
 * The hashed bytes after the values: the number of images, an unsigned 64-bit little-endian
 * integer.
 * @throws {RangeError} When `images` is not an unsigned 64-bit integer.
 */
export function imageTrailer(images: bigint): Uint8Array {
  if (images < 0n || images > U64_MAX) {
    throw new RangeError(`the number of images must be an unsigned 64-bit integer, not ${String(images)}`);
  }
  const bytes = new Uint8Array(8);
  new DataView(bytes.buffer).setBigUint64(0, images, true);
  return bytes;
}

/**
 * The image hash of one sequence, computed as its values arrive: `update` with the bytes of
 * the values (the little-endian bits of each, as a file of 32-bit floats holds them), in
 * pieces of any size, then `digest` with the number of images, once.
 */
export class ImageHasher {
  /** The SHA-256 under way, the header already in it. */
  readonly #hash: Hash;
  /** The bytes of one image: width × height × 4 values of 4 bytes. */
  readonly #imageBytes: bigint;
  /** The bytes of values hashed so far. */
  #hashed = 0n;

  /**
   * A hasher of the sequence `sequence` declares.
   * @throws {RangeError} When a field of `sequence` is not an unsigned 32-bit integer.
   */
  constructor(sequence: ImageSequence) {
    this.#hash = createHash("sha256").update(imageHeader(sequence));
    this.#imageBytes = BigInt(sequence.width) * BigInt(sequence.height) * BigInt(PIXEL_BYTES);
  }

  /** Hashes `values`, the next bytes of the values, in order. */
  update(values: Uint8Array): void {
    this.#hash.update(values);
    this.#hashed += BigInt(values.length);
  }

  /**
   * The hash, 64 lowercase hexadecimal digits, of a sequence of `images` images.
   * @throws {RangeError} When the bytes hashed are not exactly `images` images of the
   * declared size, or `images` is not an unsigned 64-bit integer: a hash of anything else
   * than what was declared would prove nothing.
   */
  digest(images: bigint): string {
    const trailer = imageTrailer(images);
    if (this.#hashed !== images * this.#imageBytes) {
      throw new RangeError(`${String(this.#hashed)} bytes of values are not ${String(images)} image(s) of ${String(this.#imageBytes)} bytes`);
    }
    return this.#hash.update(trailer).digest("hex");
  }
}
