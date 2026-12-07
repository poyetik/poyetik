/**
 * Reads 32- and 64-bit floating-point WAV files, written from the specification of the
 * format (RIFF, `fmt `, `fact`, `data` chunks), with no code shared with the engine's writer.
 */

/** A decoded WAV file. */
export interface Wav {
  /** Sample rate, in hertz. */
  readonly rate: number;
  /** Number of channels, at least 1. */
  readonly channels: number;
  /** Number of frames: samples per channel, as the data chunk holds them. */
  readonly frames: number;
  /** The width of every sample, in bits: 32 (binary32) or 64 (binary64). */
  readonly bits: 32 | 64;
  /** The samples as stored: little-endian floats of `bits` bits, channels interleaved. */
  readonly data: Uint8Array;
}

/** Thrown when a file is not a valid 32- or 64-bit float WAV file. */
export class WavError extends Error {
  /**
   * Describes what is wrong with the file.
   * @param detail What is wrong.
   */
  constructor(detail: string) {
    super(`invalid WAV file: ${detail}`);
    this.name = "WavError";
  }
}

/** `WAVE_FORMAT_IEEE_FLOAT`. */
const IEEE_FLOAT = 3;

/** The format chunk, decoded. */
interface Format {
  /** Number of channels, as declared. */
  readonly channels: number;
  /** Sample rate, in hertz, as declared. */
  readonly rate: number;
  /** Bits per sample, as declared: 32 or 64. */
  readonly bits: 32 | 64;
}

/** The sample widths read, in bits: binary32 and binary64. */
function width(bits: number): 32 | 64 | null {
  return bits === 32 || bits === 64 ? bits : null;
}

/** Reads four ASCII characters. */
function tag(view: DataView, offset: number): string {
  return String.fromCharCode(view.getUint8(offset), view.getUint8(offset + 1), view.getUint8(offset + 2), view.getUint8(offset + 3));
}

/** Decodes and checks the `fmt ` chunk. */
function format(body: DataView): Format {
  if (body.byteLength < 16) {
    throw new WavError("fmt chunk too short");
  }
  const code = body.getUint16(0, true);
  const channels = body.getUint16(2, true);
  const rate = body.getUint32(4, true);
  const byteRate = body.getUint32(8, true);
  const blockAlign = body.getUint16(12, true);
  const declared = body.getUint16(14, true);
  const bits = width(declared);
  if (code !== IEEE_FLOAT || bits === null) {
    throw new WavError(`not 32- or 64-bit float samples (format ${String(code)}, ${String(declared)} bits)`);
  }
  if (channels === 0 || rate === 0) {
    throw new WavError("no channel or no sample rate");
  }
  if (blockAlign !== (channels * bits) / 8 || byteRate !== rate * blockAlign) {
    throw new WavError("inconsistent block alignment or byte rate");
  }
  return { channels, rate, bits };
}

/**
 * Reads the chunks from `offset` to the end of the file into `chunks`, by id. A loop
 * whose every round moves forward by at least the 8 bytes of a chunk header: it ends,
 * and its depth never grows with the number of chunks (a recursion overflowed the stack
 * at about 10 000 chunks, an 80 KB file).
 */
function readChunks(view: DataView, start: number, chunks: Map<string, DataView>): void {
  let offset = start;
  while (offset < view.byteLength) {
    if (offset + 8 > view.byteLength) {
      throw new WavError("truncated chunk header");
    }
    const id = tag(view, offset);
    const size = view.getUint32(offset + 4, true);
    if (offset + 8 + size > view.byteLength) {
      throw new WavError(`chunk "${id}" extends past the end of the file`);
    }
    if (chunks.has(id)) {
      throw new WavError(`duplicate chunk "${id}"`);
    }
    chunks.set(id, new DataView(view.buffer, view.byteOffset + offset + 8, size));
    // Chunks are aligned on even offsets: an odd-sized chunk is followed by a pad byte, a
    // zero, the last one too. A chunk written without it puts the next chunk's first byte
    // (a letter of its id, never zero) where the pad byte should be; the reader cannot tell
    // that from a pad byte written wrong, so it names the byte it found.
    const end = offset + 8 + size;
    if (size % 2 === 1) {
      if (end === view.byteLength) {
        throw new WavError(`chunk "${id}" lacks its pad byte`);
      }
      const pad = view.getUint8(end);
      if (pad !== 0) {
        throw new WavError(`chunk "${id}" is followed by 0x${pad.toString(16).padStart(2, "0")} where its pad byte, a zero, should be`);
      }
    }
    offset = end + (size % 2);
  }
}

/** Reads a WAV file of 32- or 64-bit float samples, checking every size and field it relies on. */
export function parseWav(bytes: Uint8Array): Wav {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (bytes.length < 12 || tag(view, 0) !== "RIFF" || tag(view, 8) !== "WAVE") {
    throw new WavError("not a RIFF WAVE file");
  }
  if (view.getUint32(4, true) !== bytes.length - 8) {
    throw new WavError("RIFF size does not match the file size");
  }
  const chunks = new Map<string, DataView>();
  readChunks(view, 12, chunks);
  const fmt = chunks.get("fmt ");
  const fact = chunks.get("fact");
  const data = chunks.get("data");
  if (fmt === undefined || fact === undefined || data === undefined) {
    throw new WavError("missing fmt, fact or data chunk");
  }
  const { channels, rate, bits } = format(fmt);
  const frame = (channels * bits) / 8;
  if (data.byteLength % frame !== 0) {
    throw new WavError("data is not a whole number of frames");
  }
  const frames = data.byteLength / frame;
  if (fact.byteLength < 4 || fact.getUint32(0, true) !== frames) {
    throw new WavError("fact chunk does not match the data");
  }
  return { rate, channels, frames, bits, data: new Uint8Array(data.buffer, data.byteOffset, data.byteLength) };
}
