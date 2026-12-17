// Builds WAV files for the tests, field by field, with any field overridable.

import { RENDER_FORMATS, type RenderFormat } from "../src/format.ts";
import { renderHash, STRICT } from "../src/hash.ts";
import { ImageHasher, LINEAR_RGBA_F32, PIXEL_BYTES } from "../src/image-hash.ts";
import { placement, writeExpectedRow, type Placement } from "../src/square.ts";
import type { Pieces } from "../src/visual-oracle.ts";
import type { VisualCase } from "../src/visual-inputs.ts";
import { parseWav } from "../src/wav.ts";

/** Fields of a 32- or 64-bit float WAV file, all overridable to build invalid files. */
export interface WavFields {
  /** Sample rate written in the format chunk, in hertz. */
  readonly rate: number;
  /** Number of channels written in the format chunk; the samples are split among them. */
  readonly channels: number;
  /** Interleaved samples. */
  readonly samples: readonly number[];
  /** Format tag; 3 (IEEE float) by default. */
  readonly format?: number;
  /** Bits per sample; 32 by default. The samples are written as binary64 when it is 64, else as binary32. */
  readonly bits?: number;
  /** Bytes per frame; computed from the channels by default. */
  readonly blockAlign?: number;
  /** Bytes per second; computed from the rate and the block size by default. */
  readonly byteRate?: number;
  /** Frame count of the `fact` chunk; the real count by default. */
  readonly factFrames?: number;
  /** Declared size of the format chunk; 18 by default. */
  readonly fmtSize?: number;
  /** Extra bytes after the data chunk. */
  readonly trailer?: readonly number[];
  /** Replaces the computed RIFF size. */
  readonly riffSize?: number;
}

/** Builds the bytes of a WAV file. */
export function makeWav(fields: WavFields): Uint8Array {
  const fmtSize = fields.fmtSize ?? 18;
  const bytesPerSample = fields.bits === 64 ? 8 : 4;
  const dataSize = fields.samples.length * bytesPerSample;
  const trailer = fields.trailer ?? [];
  const size = 12 + 8 + fmtSize + 12 + 8 + dataSize + trailer.length;
  const bytes = new Uint8Array(size);
  const view = new DataView(bytes.buffer);
  const ascii = (at: number, text: string): void => {
    bytes.set(new TextEncoder().encode(text), at);
  };
  ascii(0, "RIFF");
  view.setUint32(4, fields.riffSize ?? size - 8, true);
  ascii(8, "WAVE");
  ascii(12, "fmt ");
  view.setUint32(16, fmtSize, true);
  const blockAlign = fields.blockAlign ?? fields.channels * bytesPerSample;
  if (fmtSize >= 16) {
    view.setUint16(20, fields.format ?? 3, true);
    view.setUint16(22, fields.channels, true);
    view.setUint32(24, fields.rate, true);
    view.setUint32(28, fields.byteRate ?? fields.rate * blockAlign, true);
    view.setUint16(32, blockAlign, true);
    view.setUint16(34, fields.bits ?? 32, true);
  }
  let offset = 20 + fmtSize;
  ascii(offset, "fact");
  view.setUint32(offset + 4, 4, true);
  view.setUint32(offset + 8, fields.factFrames ?? (fields.channels === 0 ? 0 : fields.samples.length / fields.channels), true);
  offset += 12;
  ascii(offset, "data");
  view.setUint32(offset + 4, dataSize, true);
  fields.samples.forEach((sample, index) => {
    if (bytesPerSample === 8) {
      view.setFloat64(offset + 8 + index * 8, sample, true);
    } else {
      view.setFloat32(offset + 8 + index * 4, sample, true);
    }
  });
  bytes.set(trailer, offset + 8 + dataSize);
  return bytes;
}

/** `frames` frames of a sine, the same on every channel, interleaved. */
export function sineSamples(channels: number, frames: number, rate: number, frequency: number): number[] {
  return Array.from({ length: frames * channels }, (_empty, index) => Math.fround(Math.sin((2 * Math.PI * frequency * Math.floor(index / channels)) / rate)));
}

/** `frames` frames of a sine in binary64, the same on every channel, interleaved. */
export function sineSamples64(channels: number, frames: number, rate: number, frequency: number): number[] {
  return Array.from({ length: frames * channels }, (_empty, index) => Math.sin((2 * Math.PI * frequency * Math.floor(index / channels)) / rate));
}

/** The three renders of a sine case, one WAV file per render format, and their hashes. */
export interface Renders {
  /** The WAV file of each render format. */
  readonly wavs: ReadonlyMap<RenderFormat, Uint8Array>;
  /** The reference hashes, as `references.json` holds them for one case. */
  readonly hashes: Readonly<Record<RenderFormat, string>>;
}

/**
 * The renders of a sine on `channels` channels, as the engine gives them: binary64 samples
 * for `binary64`, and the same sine rounded to binary32 for both binary32 formats (within
 * the bound of each).
 */
export function renders(channels: number, frames: number, rate: number, frequency: number): Renders {
  const wavs = new Map<RenderFormat, Uint8Array>(
    RENDER_FORMATS.map((format) => [
      format,
      format === "binary64"
        ? makeWav({ rate, channels, samples: sineSamples64(channels, frames, rate, frequency), bits: 64 })
        : makeWav({ rate, channels, samples: sineSamples(channels, frames, rate, frequency) }),
    ]),
  );
  const hash = (format: RenderFormat): string => {
    const bytes = wavs.get(format);
    if (bytes === undefined) {
      throw new Error(`no ${format} render`);
    }
    return renderHash(parseWav(bytes), format, STRICT);
  };
  return {
    wavs,
    hashes: { binary64: hash("binary64"), "binary64-as-binary32": hash("binary64-as-binary32"), binary32: hash("binary32") },
  };
}

/**
 * `make`, called once, on first use: a fixture computed at a test file's top level would run
 * while the module loads, before any test, so Stryker could not tell which tests use the code
 * it calls and would run every test, reloading the modules, for each of its mutants.
 */
export function once<T>(make: () => T): () => T {
  let made: { readonly value: T } | undefined;
  return () => {
    made ??= { value: make() };
    return made.value;
  };
}

/**
 * The text `visual-cli bless` writes for `hashes`, as the visual references hold them: one name
 * and its hash a line, two spaces in, in the order of the names' UTF-8 bytes, a final newline.
 * Written here from bless's own form (visual-cli's `references_text`), for the tests' corpora.
 */
export function blessedReferences(hashes: Readonly<Record<string, string>>): string {
  const lines = Object.entries(hashes)
    .sort(([one], [other]) => Buffer.compare(Buffer.from(one), Buffer.from(other)))
    .map(([name, hash]) => `  ${JSON.stringify(name)}: ${JSON.stringify(hash)}`);
  return `{\n${lines.join(",\n")}\n}\n`;
}

/** Row `row` of an image `width` pixels wide, the square at `where`, in a buffer of its own. */
export function expectedRow(where: Placement, width: number, row: number): Uint8Array {
  const bytes = new Uint8Array(width * PIXEL_BYTES);
  writeExpectedRow(bytes, where, row);
  return bytes;
}

/**
 * The images of `declared` as the square's definition gives them.
 * @yields {Uint8Array} Each row, image after image, top row first.
 */
function* squareRows(declared: VisualCase): Generator<Uint8Array> {
  for (let image = 0; image < declared.images; image += 1) {
    const where = placement(declared, declared.first + BigInt(image));
    for (let row = 0; row < declared.height; row += 1) {
      yield expectedRow(where, declared.width, row);
    }
  }
}

/** The bytes `visual-cli export` writes for `declared` when it renders the square exactly. */
export function exportedImages(declared: VisualCase): Uint8Array {
  return Uint8Array.from([...squareRows(declared)].flatMap((row) => [...row]));
}

/**
 * The image hash of the images of `declared`: of `bytes` when given, else of the square's own
 * rows, hashed one row at a time so that a large case is never held whole.
 */
export function imageHashOf(declared: VisualCase, bytes?: Uint8Array): string {
  const hasher = new ImageHasher({ rate: declared.rate, width: declared.width, height: declared.height, encoding: LINEAR_RGBA_F32 });
  for (const piece of bytes === undefined ? squareRows(declared) : [bytes]) {
    hasher.update(piece);
  }
  return hasher.digest(BigInt(declared.images));
}

/**
 * `bytes` read in order, as a file of that size; `size` and `extra` say it shrank or grew while
 * read, and `asked` records the length of every read asked for.
 */
export function memoryPieces(bytes: Uint8Array, size = bytes.length, extra = new Uint8Array(0), asked: number[] = []): Pieces {
  const all = Uint8Array.from([...bytes, ...extra]);
  let at = 0;
  return {
    size,
    read: (into) => {
      asked.push(into.length);
      const piece = all.subarray(at, at + into.length);
      into.set(piece);
      at += piece.length;
      return piece.length;
    },
  };
}

/**
 * 2π less its binary64 rounding `2 * Math.PI`, to the nearest double: the low part of 2π in
 * double-double. That double lies above the difference, so it is also `|fl(2π) − 2π|` rounded
 * up ({@link TAU_ERROR}); both held exactly against 2π's digits by `measure.test.ts`.
 */
export const TWO_PI_LOW = 2.4492935982947064e-16;

/**
 * `|fl(2π) − 2π|`, rounded up: the bound the measurement tests take for the error of `2 * Math.PI`.
 * The same double as {@link TWO_PI_LOW}, the difference lying just below it.
 */
export const TAU_ERROR = TWO_PI_LOW;
