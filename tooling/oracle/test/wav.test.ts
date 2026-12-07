import { describe, expect, test } from "vitest";
import { WavError, parseWav } from "../src/wav.ts";
import { makeWav } from "./fixtures.ts";

/** Fields of a valid stereo file of two frames, which each invalid case alters by one field. */
const VALID = { rate: 48_000, channels: 2, samples: [0, 0.5, -0.5, 1] };

describe("parseWav", () => {
  test("reads the format and the raw samples", () => {
    const wav = parseWav(makeWav(VALID));
    expect(wav).toMatchObject({ rate: 48_000, channels: 2, frames: 2, bits: 32 });
    const view = new DataView(wav.data.buffer, wav.data.byteOffset, wav.data.byteLength);
    expect([0, 1, 2, 3].map((index) => view.getFloat32(index * 4, true))).toStrictEqual([0, 0.5, -0.5, 1]);
    expect(wav.data.byteLength).toBe(16);
  });

  test("reads 64-bit samples", () => {
    const wav = parseWav(makeWav({ ...VALID, samples: [0.1, -0.5, 1 / 3, 1], bits: 64 }));
    expect(wav).toMatchObject({ rate: 48_000, channels: 2, frames: 2, bits: 64 });
    const view = new DataView(wav.data.buffer, wav.data.byteOffset, wav.data.byteLength);
    expect([0, 1, 2, 3].map((index) => view.getFloat64(index * 8, true))).toStrictEqual([0.1, -0.5, 1 / 3, 1]);
    expect(wav.data.byteLength).toBe(32);
  });

  test("reads a file inside a larger buffer", () => {
    const file = makeWav(VALID);
    const padded = new Uint8Array(file.length + 3);
    padded.set(file, 3);
    expect(parseWav(padded.subarray(3)).frames).toBe(2);
  });

  test("accepts a 16-byte format chunk and skips unknown chunks, aligned on even offsets", () => {
    // A 3-byte "LIST" chunk, padded to 4, after the data.
    const trailer = [...new TextEncoder().encode("LIST"), 3, 0, 0, 0, 1, 2, 3, 0];
    expect(parseWav(makeWav({ ...VALID, fmtSize: 16, trailer })).frames).toBe(2);
    // The same chunk, followed by another: the pad byte, and only it, lies between them.
    const followed = [...trailer, ...new TextEncoder().encode("JUNK"), 1, 0, 0, 0, 9, 0];
    expect(parseWav(makeWav({ ...VALID, fmtSize: 16, trailer: followed })).frames).toBe(2);
  });

  test("needs its chunks after a valid 12-byte RIFF header", () => {
    const header = new Uint8Array([...new TextEncoder().encode("RIFF"), 4, 0, 0, 0, ...new TextEncoder().encode("WAVE")]);
    expect(() => parseWav(header)).toThrow(new WavError("missing fmt, fact or data chunk"));
  });

  test.each([
    ["too short", new Uint8Array(4), "not a RIFF WAVE file"],
    ["not RIFF", Uint8Array.from(makeWav(VALID), (byte, index) => (index === 0 ? 0x58 : byte)), "not a RIFF WAVE file"],
    ["not WAVE", Uint8Array.from(makeWav(VALID), (byte, index) => (index === 8 ? 0x58 : byte)), "not a RIFF WAVE file"],
    ["wrong RIFF size", makeWav({ ...VALID, riffSize: 1 }), "RIFF size does not match the file size"],
    ["truncated chunk header", makeWav({ ...VALID, trailer: [0x4c, 0x49, 0x53, 0x54] }), "truncated chunk header"],
    ["chunk past the end", makeWav({ ...VALID, trailer: [0x4c, 0x49, 0x53, 0x54, 9, 0, 0, 0] }), 'chunk "LIST" extends past the end of the file'],
    // The 3-byte "LIST" chunk above, without the pad byte that aligns the next chunk.
    ["last chunk unpadded", makeWav({ ...VALID, fmtSize: 16, trailer: [0x4c, 0x49, 0x53, 0x54, 3, 0, 0, 0, 1, 2, 3] }), 'chunk "LIST" lacks its pad byte'],
    // The same chunk, followed by a "JUNK" chunk that starts where its pad byte should be: the
    // reader sees a byte that is not zero, and says only that.
    [
      "middle chunk unpadded",
      makeWav({ ...VALID, fmtSize: 16, trailer: [0x4c, 0x49, 0x53, 0x54, 3, 0, 0, 0, 1, 2, 3, 0x4a, 0x55, 0x4e, 0x4b, 0, 0, 0, 0] }),
      'chunk "LIST" is followed by 0x4a where its pad byte, a zero, should be',
    ],
    // The same chunk, last, with a pad byte that is there but not zero.
    ["last chunk with a pad byte not zero", makeWav({ ...VALID, fmtSize: 16, trailer: [0x4c, 0x49, 0x53, 0x54, 3, 0, 0, 0, 1, 2, 3, 1] }), 'chunk "LIST" is followed by 0x01 where its pad byte, a zero, should be'],
    ["duplicate chunk", makeWav({ ...VALID, trailer: [0x64, 0x61, 0x74, 0x61, 0, 0, 0, 0] }), 'duplicate chunk "data"'],
    ["short fmt chunk", makeWav({ ...VALID, fmtSize: 14 }), "fmt chunk too short"],
    ["integer samples", makeWav({ ...VALID, format: 1 }), "not 32- or 64-bit float samples (format 1, 32 bits)"],
    ["integer 64-bit samples", makeWav({ ...VALID, format: 1, bits: 64 }), "not 32- or 64-bit float samples (format 1, 64 bits)"],
    ["16-bit samples", makeWav({ ...VALID, bits: 16, blockAlign: 4 }), "not 32- or 64-bit float samples (format 3, 16 bits)"],
    ["48-bit samples", makeWav({ ...VALID, bits: 48 }), "not 32- or 64-bit float samples (format 3, 48 bits)"],
    ["no channel", makeWav({ rate: 48_000, channels: 0, samples: [] }), "no channel or no sample rate"],
    ["no rate", makeWav({ ...VALID, rate: 0 }), "no channel or no sample rate"],
    ["block alignment", makeWav({ ...VALID, blockAlign: 4 }), "inconsistent block alignment or byte rate"],
    ["block alignment of 32-bit samples in a 64-bit file", makeWav({ ...VALID, bits: 64, blockAlign: 8 }), "inconsistent block alignment or byte rate"],
    ["block alignment of 64-bit samples in a 32-bit file", makeWav({ ...VALID, blockAlign: 16 }), "inconsistent block alignment or byte rate"],
    ["byte rate", makeWav({ ...VALID, byteRate: 1 }), "inconsistent block alignment or byte rate"],
    ["partial frame", makeWav({ ...VALID, samples: [0, 0.5, 1] }), "data is not a whole number of frames"],
    ["partial 64-bit frame", makeWav({ ...VALID, samples: [0, 0.5, 1], bits: 64, factFrames: 1 }), "data is not a whole number of frames"],
    ["fact mismatch", makeWav({ ...VALID, factFrames: 3 }), "fact chunk does not match the data"],
  ])("rejects a file with %s", (_defect, bytes, detail) => {
    expect(() => parseWav(bytes)).toThrow(new WavError(detail));
  });

  test("rejects a short fact chunk", () => {
    const bytes = makeWav(VALID);
    // fact chunk size field: 12 (RIFF) + 26 (fmt) + 4.
    new DataView(bytes.buffer).setUint32(42, 0, true);
    // Its 4 bytes now belong to no chunk: shift the data chunk right after it.
    const shortened = new Uint8Array([...bytes.subarray(0, 46), ...bytes.subarray(50)]);
    new DataView(shortened.buffer).setUint32(4, shortened.length - 8, true);
    expect(() => parseWav(shortened)).toThrow(new WavError("fact chunk does not match the data"));
  });

  test.each([
    ["fmt", 12],
    ["fact", 38],
    ["data", 50],
  ])("rejects a file without its %s chunk", (_chunk, offset) => {
    const bytes = makeWav(VALID);
    bytes.set(new TextEncoder().encode("JUNK"), offset);
    expect(() => parseWav(bytes)).toThrow(new WavError("missing fmt, fact or data chunk"));
  });

  test("names its errors", () => {
    expect(new WavError("x")).toMatchObject({ name: "WavError", message: "invalid WAV file: x" });
  });
});

test("reads a file of 100 000 chunks without overflowing the stack", () => {
  // 100 000 empty chunks with distinct ids, and no "fmt " chunk: a WavError, not a RangeError.
  const count = 100_000;
  const bytes = new Uint8Array(12 + 8 * count);
  const view = new DataView(bytes.buffer);
  bytes.set([0x52, 0x49, 0x46, 0x46], 0);
  view.setUint32(4, bytes.length - 8, true);
  bytes.set([0x57, 0x41, 0x56, 0x45], 8);
  for (let index = 0; index < count; index += 1) {
    // Ids made of the index, base 26 in capital letters, after an "x": all distinct.
    bytes.set([0x78, 65 + (Math.floor(index / 676) % 26), 65 + (Math.floor(index / 26) % 26), 65 + (index % 26)], 12 + 8 * index);
  }
  expect(() => parseWav(bytes)).toThrow(new WavError('duplicate chunk "xAAA"'));
});
