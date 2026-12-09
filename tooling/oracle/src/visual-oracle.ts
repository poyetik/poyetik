/**
 * The verdict of the oracle on the visual conformance corpus: for every case, the images
 * `visual-cli export` wrote (`<case>.rgba32f`) must be exactly as many bytes as the case
 * declares, hold in every value the bits the definition of the square gives
 * (`square.ts`), and hash (`image-hash/1`) to the case's reference. A file is read row by
 * row, never whole, so that the largest case the limits allow (2²⁸ pixels, 4 GiB of values)
 * costs one row of memory.
 */

import { ImageHasher, LINEAR_RGBA_F32, PIXEL_BYTES, VALUE_BYTES } from "./image-hash.ts";
import { InputError } from "./inputs.ts";
import { isSha256, Lines, notBlessed, type Verdict } from "./verdict.ts";
import { placement, writeExpectedRow } from "./square.ts";
import { parseVisualCase, type VisualCase } from "./visual-inputs.ts";

/** The extension of a file of exported images, `<case>.rgba32f`. */
export const IMAGES_EXTENSION = ".rgba32f";

/** The channel of the value `offset` bytes into its pixel, in the order of a pixel's values. */
function channel(offset: number): string {
  if (offset === 0) {
    return "red";
  }
  if (offset === VALUE_BYTES) {
    return "green";
  }
  return offset === 2 * VALUE_BYTES ? "blue" : "alpha";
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
  /** The text of `references.json`, as its file holds it (a byte order mark kept). */
  readonly references: string;
  /** The names of the cases with an exported file, `<case>.rgba32f` without its extension. */
  readonly exported: ReadonlySet<string>;
  /**
   * Runs `check` on the exported file of the case `name`, open for the time of the call
   * and closed after it, whatever `check` does. Throws when the file cannot be opened, is
   * not a regular file, or cannot be read (the message names it).
   */
  readonly withImages: <T>(name: string, check: (pieces: Pieces) => T) => T;
  /** The directory of the case files, as a remedy names a case file in it. */
  readonly casesDir: string;
  /** The commands a remedy names, runnable from where the oracle runs. */
  readonly commands: VisualCommands;
}

/** The commands the visual verdict's remedies name, for the directories the oracle judges. */
export interface VisualCommands {
  /** Exports the images of every case again (`visual-cli export`). */
  readonly export: string;
  /** Rewrites the references (`visual-cli bless`), for a new case only. */
  readonly bless: string;
  /** Shows how visual-cli reads the case file at a path (`visual-cli read`). */
  readonly read: (path: string) => string;
  /** Restores the case file at a path from the last commit. */
  readonly restore: (path: string) => string;
}


/**
 * The text `visual-cli bless` writes for `hashes`: one name and its hash a line, two spaces in,
 * the names in the order of their UTF-8 bytes, then a final newline; written again here from
 * what bless writes, so that the oracle shares no code with it.
 */
function blessedText(hashes: ReadonlyMap<string, string>): string {
  const lines = [...hashes]
    .sort(([one], [other]) => Buffer.compare(Buffer.from(one), Buffer.from(other)))
    .map(([name, hash]) => `  ${JSON.stringify(name)}: ${JSON.stringify(hash)}`);
  return `{\n${lines.join(",\n")}\n}\n`;
}

/**
 * Reads the text of `references.json`: case name → its image hash, 64 lowercase hexadecimal
 * digits, only exactly as `visual-cli bless` writes it, as visual-cli reads it: a file of another
 * layout, order or spacing, a name written twice (where JSON keeps the last), a leading byte
 * order mark or no case at all is refused, never read as holding what it seems to.
 * @throws {InputError} When it is not JSON, not an object, names a hash that is not one or a
 * name that is not well-formed Unicode (a lone surrogate, which JSON writes back unchanged but
 * visual-cli refuses), names no case, or is not as bless writes it.
 */
export function parseImageReferences(text: string): Map<string, string> {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch (error) {
    throw new InputError(`references.json is not JSON (${String(error)})`);
  }
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new InputError("references.json is not an object");
  }
  const hashes = new Map(
    Object.entries(value).map(([name, hash]) => {
      if (!isSha256(hash)) {
        throw new InputError(`references.json: ${name} is not a SHA-256 hash`);
      }
      if (/\p{Cs}/u.test(name)) {
        throw new InputError("references.json: a name is not well-formed Unicode");
      }
      return [name, hash];
    }),
  );
  if (hashes.size === 0) {
    throw new InputError("references.json names no case");
  }
  if (text !== blessedText(hashes)) {
    throw new InputError("references.json is not as visual-cli bless writes it (names sorted, one a line, two spaces in, a final newline)");
  }
  return hashes;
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

/** Whether the bytes of `left` and `right` are the same, compared in one native call (no callback per byte). */
function same(left: Uint8Array, right: Uint8Array): boolean {
  return Buffer.from(left.buffer, left.byteOffset, left.byteLength).equals(right);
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
  // One expected row, rewritten in full for each row read.
  const expected = new Uint8Array(rowBytes);
  for (let image = 0; image < declared.images; image += 1) {
    const index = declared.first + BigInt(image);
    const where = placement(declared, index);
    for (let row = 0; row < declared.height; row += 1) {
      const read = pieces.read(found);
      if (read !== rowBytes) {
        return { problem: `ends inside image ${String(index)}, row ${String(row)}: the file shrank while it was read` };
      }
      writeExpectedRow(expected, where, row);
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

/**
 * The remedy of a problem `checkImages` found: the export again for a file of the wrong size or
 * that changed while read, which an earlier or interrupted export leaves; a fix of a defect, never
 * a bless, for a value or a hash that differs.
 */
function imagesRemedy(problem: string, commands: VisualCommands): string {
  return problem.startsWith("image ") ? notBlessed("renderer") : `export the images again (see: ${commands.export})`;
}

/**
 * The remedy of a case that lacks a piece: when only exported images name it, that file, which
 * no export of the corpus writes, removed; else by the first piece it lacks: its case file
 * restored (or what names it removed); a new case's reference written once its images are
 * reviewed; else its images exported.
 */
function missingRemedy(hasCase: boolean, hasReference: boolean, casePath: string, commands: VisualCommands): string {
  if (!hasCase && !hasReference) {
    return `not a case of the corpus: remove its images, then export again (see: ${commands.export})`;
  }
  if (!hasCase) {
    return `restore the case file, or remove what names it (see: ${commands.restore(casePath)})`;
  }
  if (!hasReference) {
    return `a new case: review its images, then write its reference (see: ${commands.bless})`;
  }
  return `export them (see: ${commands.export})`;
}

/**
 * Judges every case of the visual corpus, sorted by name: each line names the case and, on a
 * problem, its remedy.
 * @throws {Error} When an exported file cannot be opened or read, or an error other than a case's
 * own fault occurs: the whole verdict stops on one error line, as the audio judge's does, since
 * a fault of the machine is no fault of the corpus.
 */
export function judgeVisual(corpus: VisualCorpus): Verdict {
  const references = parseImageReferences(corpus.references);
  const lines = new Lines();
  // Never empty: references naming no case are refused, since a corpus judged empty would prove
  // nothing; the frame refuses an empty verdict all the same (`Lines.judged`).
  const names = [...new Set([...corpus.cases.keys(), ...references.keys(), ...corpus.exported])].sort();
  for (const name of names) {
    const text = corpus.cases.get(name);
    const reference = references.get(name);
    const missing = [text === undefined ? "case file" : undefined, reference === undefined ? "reference hash" : undefined, corpus.exported.has(name) ? undefined : "exported images"].filter(
      (piece) => piece !== undefined,
    );
    const casePath = `${corpus.casesDir}/${name}.json`;
    if (text === undefined || reference === undefined || !corpus.exported.has(name)) {
      lines.fail(name, `missing ${missing.join(", ")}`, missingRemedy(text !== undefined, reference !== undefined, casePath, corpus.commands));
      continue;
    }
    let declared;
    try {
      declared = parseVisualCase(text, name);
    } catch (error) {
      // A case's own fault: named with its case, as the audio judge names it, and the other
      // cases still judged; any other error is no fault of the corpus, and stops the verdict.
      if (error instanceof InputError) {
        lines.fail(name, error.message, `fix the case file as visual-cli reads it (see: ${corpus.commands.read(casePath)})`);
        continue;
      }
      throw error;
    }
    const judged = corpus.withImages(name, (pieces) => checkImages(declared, reference, pieces));
    if ("ok" in judged) {
      lines.ok(name, judged.ok);
    } else {
      lines.fail(`${name}${IMAGES_EXTENSION}`, judged.problem, imagesRemedy(judged.problem, corpus.commands));
    }
  }
  return lines.judged();
}
