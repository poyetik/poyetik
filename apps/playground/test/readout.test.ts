import { expect, test } from "vitest";
import { NONE, SILENT_PEAK, formatFrequency, formatPeak, formatRate } from "../src/readout.ts";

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
