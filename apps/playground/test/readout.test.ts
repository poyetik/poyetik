import { expect, test } from "vitest";
import { INFINITE_PEAK, NONE, NOT_A_NUMBER, SILENT_PEAK, formatFrequency, formatPeak, formatRate, peakTenths } from "../src/readout.ts";

/** A sine of `hertz` at 48 kHz, over 4096 samples. */
function sine(hertz: number): { samples: Float32Array; rate: number } {
  return { samples: Float32Array.from({ length: 4096 }, (_empty, index) => Math.sin(0.3 + (2 * Math.PI * hertz * index) / 48_000)), rate: 48_000 };
}

test("shows the frequency to a tenth of a hertz, within its domain only", () => {
  expect(formatFrequency(sine(440.5))).toBe("440.5 Hz");
  expect(formatFrequency(sine(19_000))).toBe(NONE);
  expect(formatFrequency({ samples: new Float32Array(4), rate: 48_000 })).toBe(NONE);
  expect(formatFrequency(undefined)).toBe(NONE);
});

test("shows the peak in dBFS to a tenth of a decibel, from its largest absolute sample", () => {
  expect(formatPeak({ samples: new Float32Array([0.25, -0.5]), rate: 1 })).toBe("-6.0 dBFS");
  expect(formatPeak({ samples: new Float32Array([0.1]), rate: 1 })).toBe("-20.0 dBFS");
  expect(formatPeak({ samples: new Float32Array([-1]), rate: 1 })).toBe("0.0 dBFS");
  // -1 dB, the playground's ceiling: 10^(-1/20) is 0.8913, rounded to binary32.
  expect(formatPeak({ samples: new Float32Array([0.8913]), rate: 1 })).toBe("-1.0 dBFS");
  // Above full scale the level is positive.
  expect(formatPeak({ samples: new Float32Array([2]), rate: 1 })).toBe("6.0 dBFS");
  expect(formatPeak({ samples: new Float32Array(), rate: 1 })).toBe(NONE);
  expect(formatPeak(undefined)).toBe(NONE);
});

test("shows a peak just under full scale as 0.0 dBFS, never -0.0", () => {
  // 0.999 is -0.0087 dB: it rounds to a negative zero.
  expect(formatPeak({ samples: new Float32Array([0.999]), rate: 1 })).toBe("0.0 dBFS");
  // 0.994 is -0.052 dB: a tenth below.
  expect(formatPeak({ samples: new Float32Array([0.994]), rate: 1 })).toBe("-0.1 dBFS");
});

test("shows a silent signal as minus infinity", () => {
  expect(SILENT_PEAK).toBe("-∞ dBFS");
  expect(formatPeak({ samples: new Float32Array(16), rate: 1 })).toBe(SILENT_PEAK);
  // Negative zeros are silent too.
  expect(formatPeak({ samples: new Float32Array([-0, 0]), rate: 1 })).toBe(SILENT_PEAK);
});

test("shows the sample rate", () => {
  expect(formatRate({ samples: new Float32Array(), rate: 44_100 })).toBe("44100 Hz");
  expect(formatRate(undefined)).toBe(NONE);
});

test("shows a dash when there is nothing", () => {
  expect(NONE).toBe("—");
});

test("shows a peak that is no number, or infinite, in words of its own, never as a number", () => {
  expect([NOT_A_NUMBER, INFINITE_PEAK]).toStrictEqual(["not a number", "+∞ dBFS"]);
  expect(formatPeak({ samples: new Float32Array([0.5, Number.NaN, 0.25]), rate: 1 })).toBe(NOT_A_NUMBER);
  // A NaN is not hidden by a larger sample after it, nor by an infinite one.
  expect(formatPeak({ samples: new Float32Array([Number.NaN, 2, Number.POSITIVE_INFINITY]), rate: 1 })).toBe(NOT_A_NUMBER);
  expect(formatPeak({ samples: new Float32Array([0.5, Number.NEGATIVE_INFINITY]), rate: 1 })).toBe(INFINITE_PEAK);
  expect(formatPeak({ samples: new Float32Array([Number.POSITIVE_INFINITY]), rate: 1 })).toBe(INFINITE_PEAK);
});

test("shows a rate that is no number, or infinite, in words of its own, and measures no frequency at it", () => {
  const samples = sine(440.5).samples;
  expect([Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY].map((rate) => [formatRate({ samples, rate }), formatFrequency({ samples, rate })])).toStrictEqual([
    [NOT_A_NUMBER, NONE],
    ["∞ Hz", NONE],
    ["-∞ Hz", NONE],
  ]);
});

test("reaches no exact tie of a tenth of a decibel in the binary32 levels around every half-tenth from -60 to 0 dB, and shows each as its tenths round", () => {
  // The doc of formatPeak states that no level of this grid reaches a tie: held here on 513
  // neighbors of each half-tenth level, through the tenths formatPeak rounds.
  const bits = new Uint32Array(1);
  const level = new Float32Array(bits.buffer);
  const ties: number[] = [];
  const shown: string[] = [];
  // A tie is a level of (2k + 1) / 20 dB, that is 10^((2k + 1) / 400) of full scale.
  for (let odd = -1199; odd <= -1; odd += 2) {
    // The tie in binary64, finer than a binary32 step by about 2^29: each level is on one side of it.
    const tie = 10 ** (odd / 400);
    level[0] = tie;
    const [center = 0] = bits;
    for (let step = -256; step <= 256; step += 1) {
      bits[0] = center + step;
      const [value = 0] = level;
      const tenths = peakTenths(value);
      if (tenths - Math.floor(tenths) === 0.5) {
        ties.push(value);
      }
      // Each side of the half-tenth shows its own tenth: the one below it, or the one above.
      const expected = `${((value < tie ? Math.floor(tenths) : Math.ceil(tenths)) / 10).toFixed(1)} dBFS`;
      if (formatPeak({ samples: new Float32Array([value]), rate: 1 }) !== expected) {
        shown.push(`${String(value)}: ${expected}`);
      }
    }
  }
  expect([ties, shown]).toStrictEqual([[], []]);
});

test("gives a level's tenths of a decibel unrounded, at exact levels", () => {
  expect([1, 0.1, 0.01, 10].map(peakTenths)).toStrictEqual([0, -200, -400, 200]);
});
