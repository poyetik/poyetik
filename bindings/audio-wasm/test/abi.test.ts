import { describe, expect, test } from "vitest";
import { MAX_STAMP, NO_HANDLE, RAMP_GIVEN, RAMP_OWN, boxId, nameFits, patchTooLarge, sampleRate, stamp } from "../ts/abi.ts";

describe("the shared rules of the C interface", () => {
  test("hold the protocol's constants: the refused handle, the ramp flags, the largest stamp", () => {
    expect([NO_HANDLE, RAMP_OWN, RAMP_GIVEN, MAX_STAMP]).toStrictEqual([2 ** 32 - 1, 0, 1, 2n ** 64n - 1n]);
  });

  test("take a stamp from 0 to 2^64 - 1, and refuse one past either end in its own words", () => {
    expect([stamp("frame", 0n), stamp("ramp", 2n ** 64n - 1n)]).toStrictEqual([0n, 2n ** 64n - 1n]);
    expect(() => stamp("frame", -1n)).toThrow(new RangeError("the frame of a change must be from 0 to 2^64 - 1, not -1"));
    expect(() => stamp("ramp", 2n ** 64n)).toThrow(new RangeError("the ramp of a change must be from 0 to 2^64 - 1, not 18446744073709551616"));
  });

  test("take a sample rate only as a whole number of hertz that fits 32 bits, which the C interface carries", () => {
    expect([sampleRate(0), sampleRate(48_000), sampleRate(2 ** 32 - 1)]).toStrictEqual([0, 48_000, 2 ** 32 - 1]);
    for (const rate of [48_000.5, -1, 2 ** 32, 2 ** 32 + 8000, Number.NaN, Number.POSITIVE_INFINITY]) {
      expect(() => sampleRate(rate)).toThrow(new RangeError(`the sample rate must be a whole number of hertz, not ${String(rate)}`));
    }
  });

  test("take a box id that fits 32 bits, and refuse one past either end or not whole", () => {
    expect([boxId(0), boxId(2 ** 32 - 1)]).toStrictEqual([0, 2 ** 32 - 1]);
    for (const box of [2 ** 32, -1, 1.5, Number.NaN, Number.POSITIVE_INFINITY]) {
      expect(() => boxId(box)).toThrow(new RangeError(`a box id must be a whole number that fits 32 bits, not ${String(box)}`));
    }
  });

  test("take a parameter name up to the longest patch, and refuse one byte more", () => {
    expect(() => {
      nameFits(4, 4);
    }).not.toThrow();
    expect(() => {
      nameFits(5, 4);
    }).toThrow(new RangeError("a parameter name must be at most 4 bytes, not 5"));
  });

  test("tell a patch longer than the longest the engine reads, and none at that length", () => {
    expect([patchTooLarge(4, 4), patchTooLarge(5, 4)]).toStrictEqual([undefined, "patch too large: 5 bytes (at most 4)"]);
  });
});
