/**
 * The verdict of the oracle on the visual conformance corpus: for every case, the images
 * `visual-cli export` wrote (`<case>.rgba32f`) must be exactly as many bytes as the case
 * declares, hold in every value the bits the definition of the square gives
 * (`square.ts`), and hash (`image-hash/1`) to the case's reference. A file is read row by
 * row, never whole, so that the largest case (4 GiB of values) costs one row of memory.
 */

import { ImageHasher, LINEAR_RGBA_F32 } from "./image-hash.ts";
import { InputError } from "./inputs.ts";
import type { Verdict } from "./oracle.ts";
import { expectedRow, placement } from "./square.ts";
import { parseVisualCase, type VisualCase } from "./visual-inputs.ts";

/** The bytes of one pixel: four 32-bit floats. */
const PIXEL_BYTES = 16;

/** The channel of the value `offset` bytes into its pixel, in the order of a pixel's values. */
function channel(offset: number): string {
  if (offset === 0) {
    return "red";
  }
  if (offset === 4) {
    return "green";
  }
  return offset === 8 ? "blue" : "alpha";
}

/** A file of exported images, read from its start, in order. */
export interface Pieces {
  /** Its size, in bytes, when it was opened. */
  readonly size: number;
  /**
   * Fills `into` with the next bytes of the file; returns how many it read, fewer than
   * `into` holds only at the end of the file. Throws when the file cannot be read (the
   * message names it).
   */
  readonly read: (into: Uint8Array) => number;
}

/** Everything the visual oracle reads, as found on disk. */
export interface VisualCorpus {
  /** Case name → the text of its case file, parsed by `parseVisualCase`. */
  readonly cases: ReadonlyMap<string, string>;
  /** The parsed JSON of `references.json`. */
  readonly references: unknown;
  /** The names of the cases with an exported file, `<case>.rgba32f` without its extension. */
  readonly exported: ReadonlySet<string>;
  /**
   * Runs `check` on the exported file of the case `name`, open for the time of the call
   * and closed after it, whatever `check` does. Throws when the file cannot be opened, is
   * not a regular file, or cannot be read (the message names it).
   */
  readonly withImages: <T>(name: string, check: (pieces: Pieces) => T) => T;
}

/**
 * Reads `references.json`: case name → its image hash, 64 lowercase hexadecimal digits, as
 * `visual-cli bless` writes it.
 * @throws {InputError} When it is not an object, or names a hash that is not one.
 */
export function parseImageReferences(value: unknown): Map<string, string> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new InputError("references.json is not an object");
  }
  return new Map(
    Object.entries(value).map(([name, hash]) => {
      if (typeof hash !== "string" || !/^[0-9a-f]{64}$/.test(hash)) {
        throw new InputError(`references.json: ${name} is not a SHA-256 hash`);
      }
      return [name, hash];
    }),
  );
}

/** Where the bytes of `expected` and `found` first differ, as the pixel and channel they belong to, with both values' bits. */
function firstDifference(expected: Uint8Array, found: Uint8Array): string {
  const want = new DataView(expected.buffer, expected.byteOffset, expected.length);
  const got = new DataView(found.buffer, found.byteOffset, found.length);
  let at = 0;
  while (want.getUint32(at, true) === got.getUint32(at, true)) {
    at += 4;
  }
  const hex = (bits: number): string => `0x${bits.toString(16).padStart(8, "0")}`;
  return `column ${String(Math.floor(at / PIXEL_BYTES))}, ${channel(at % PIXEL_BYTES)}: ${hex(got.getUint32(at, true))}, not ${hex(want.getUint32(at, true))}`;
}

/** Whether the bytes of `left` and `right`, of the same length, are the same. */
function same(left: Uint8Array, right: Uint8Array): boolean {
  return left.every((byte, index) => byte === right[index]);
}

/**
 * Checks the exported images of `declared` against the square's definition and `reference`:
 * returns the hash of what it read when every value is the definition's and the hash is the
 * reference, or the first problem otherwise.
 */
export function checkImages(declared: VisualCase, reference: string, pieces: Pieces): { readonly ok: string } | { readonly problem: string } {
  const rowBytes = declared.width * PIXEL_BYTES;
  const expectedSize = declared.images * declared.height * rowBytes;
  if (pieces.size !== expectedSize) {
    return { problem: `${String(pieces.size)} bytes, not the ${String(expectedSize)} of ${String(declared.images)} image(s) of ${String(declared.width)}x${String(declared.height)}` };
  }
  const hasher = new ImageHasher({ rate: declared.rate, width: declared.width, height: declared.height, encoding: LINEAR_RGBA_F32 });
  const found = new Uint8Array(rowBytes);
  for (let image = 0; image < declared.images; image += 1) {
    const index = declared.first + BigInt(image);
    const where = placement(declared, index);
    for (let row = 0; row < declared.height; row += 1) {
      const read = pieces.read(found);
      if (read !== rowBytes) {
        return { problem: `ends inside image ${String(index)}, row ${String(row)}: the file shrank while it was read` };
      }
      const expected = expectedRow(where, declared.width, row);
      if (!same(expected, found)) {
        return { problem: `image ${String(index)}, row ${String(row)}, ${firstDifference(expected, found)}` };
      }
      hasher.update(found);
    }
  }
  if (pieces.read(new Uint8Array(1)) !== 0) {
    return { problem: "goes on past its images: the file grew while it was read" };
  }
  const hash = hasher.digest(BigInt(declared.images));
  return hash === reference ? { ok: hash } : { problem: `image hash ${hash}, not the reference ${reference}` };
}

/** Judges every case of the visual corpus, sorted by name. */
export function judgeVisual(corpus: VisualCorpus): Verdict {
  const references = parseImageReferences(corpus.references);
  const lines: string[] = [];
  let failures = 0;
  const fail = (line: string): void => {
    lines.push(`FAIL     ${line}`);
    failures += 1;
  };
  const names = [...new Set([...corpus.cases.keys(), ...references.keys(), ...corpus.exported])].sort();
  if (names.length === 0) {
    // A corpus judged empty proves nothing: it is a failure, not a pass.
    return { lines: ["FAIL     the visual corpus has no case"], failures: 1 };
  }
  for (const name of names) {
    const text = corpus.cases.get(name);
    const reference = references.get(name);
    const missing = [text === undefined ? "case file" : undefined, reference === undefined ? "reference hash" : undefined, corpus.exported.has(name) ? undefined : "exported images"].filter(
      (piece) => piece !== undefined,
    );
    if (text === undefined || reference === undefined || !corpus.exported.has(name)) {
      fail(`${name}: missing ${missing.join(", ")}`);
      continue;
    }
    let declared;
    try {
      declared = parseVisualCase(text, name);
    } catch (error) {
      // `parseVisualCase` throws only an `InputError`, naming the case: a fault of the corpus,
      // said by its class and message, and the other cases are still judged.
      fail(String(error));
      continue;
    }
    const judged = corpus.withImages(name, (pieces) => checkImages(declared, reference, pieces));
    if ("ok" in judged) {
      lines.push(`ok       ${name} ${judged.ok}`);
    } else {
      fail(`${name}.rgba32f: ${judged.problem}`);
    }
  }
  return { lines, failures };
}
