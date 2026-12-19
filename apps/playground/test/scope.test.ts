import { describe, expect, test } from "vitest";
import { HISTORY_SECONDS } from "../src/settings.ts";
import { WINDOW_SECONDS } from "../src/Oscilloscope.tsx";
import { crossingSpan, frequency, MAX_FREQUENCY_RATIO, MIN_PERIODS, MIN_SPAN_SECONDS, peak, risingCrossings, scopeScene } from "../src/scope.ts";
import { SAMPLE_RATES } from "./matrix.ts";

/**
 * `count` samples of a sine at `hertz`, sampled at `rate`. Written into the array in a
 * loop: the same values as `Float32Array.from` with a mapping function, several times
 * faster, which matters to the tests that generate a whole history for every rate,
 * frequency and phase.
 */
function sine(hertz: number, rate: number, count: number, phase = 0): Float32Array {
  const samples = new Float32Array(count);
  for (let index = 0; index < count; index += 1) {
    samples[index] = Math.sin(phase + (2 * Math.PI * hertz * index) / rate);
  }
  return samples;
}

/**
 * The timeout of the tests over every rate of the matrix: a fixed amount of work (a whole
 * history per rate, frequency and phase), which no part of what they prove lets them skip.
 * Plain, each took from 0.2 to 0.9 s on a loaded 10-core Mac, alone or beside the
 * package's other files; Stryker's instrumentation of the estimator multiplies that, and
 * Vitest's default of 5 s failed Stryker's initial run on the first of them, on a loaded
 * machine. 60 s leaves a margin of more than 60 times the slowest plain run.
 */
const MATRIX_TIMEOUT = 60_000;

describe("risingCrossings", () => {
  test("finds upward zero crossings, interpolated", () => {
    expect(risingCrossings(new Float32Array([-1, 1, 2, -2, -1, 3]))).toStrictEqual([0.5, 4.25]);
  });

  test("counts a start at zero, and not a downward crossing", () => {
    expect(risingCrossings(new Float32Array([0, 1, 0, -1, 0]))).toStrictEqual([0]);
  });

  test("never counts the first sample as a crossing", () => {
    expect(risingCrossings(new Float32Array([1, -1, 1]))).toStrictEqual([1.5]);
  });

  test("finds nothing in silence or a single sample", () => {
    expect(risingCrossings(new Float32Array(8))).toStrictEqual([]);
    expect(risingCrossings(new Float32Array([1]))).toStrictEqual([]);
    expect(risingCrossings(new Float32Array())).toStrictEqual([]);
  });
});

describe("crossingSpan", () => {
  test.each([
    [[-1, 1, 2, -2, -1, 3], 1, 3.75],
    [[0, 1, 0, -1, 0], 0, 0],
    [[1, -1, 1], 0, 0],
    [[-1, 1, -1, 1, -1, 1], 2, 4],
    [[], -1, 0],
  ])("counts the periods between the first and last rising crossings of %o, and their span", (samples, periods, span) => {
    expect(crossingSpan(new Float32Array(samples))).toStrictEqual({ periods, span });
  });

  test("agrees with the rising crossings, at every rate of the matrix", () => {
    for (const rate of SAMPLE_RATES) {
      const crossings = risingCrossings(sine(440, rate, Math.round(HISTORY_SECONDS * rate), 0.3));
      expect(crossingSpan(sine(440, rate, Math.round(HISTORY_SECONDS * rate), 0.3))).toStrictEqual({
        periods: crossings.length - 1,
        span: (crossings.at(-1) ?? Number.NaN) - (crossings[0] ?? Number.NaN),
      });
    }
  });
});

describe("frequency", () => {
  test("measures a history of any length without throwing: 300,000 samples crossing every other one", () => {
    // Far above a twentieth of the rate: no measurement, but no RangeError from spreading
    // 150,000 crossings into the arguments of a call either.
    const alternating = Float32Array.from({ length: 300_000 }, (_empty, index) => (index % 2 === 0 ? -1 : 1));
    expect(frequency(alternating, 384_000)).toBeUndefined();
  });

  test.each([440, 1000, 55.5])("measures a %f Hz sine to a hundredth of a hertz", (hertz) => {
    const measured = frequency(sine(hertz, 48_000, 4096, 0.3), 48_000);
    expect(measured).toBeDefined();
    expect(Math.abs((measured ?? 0) - hertz)).toBeLessThan(0.01);
  });

  test("scales with the sample rate", () => {
    // One rising crossing every 40 samples, four periods.
    const square = Float32Array.from({ length: 161 }, (_empty, index) => (index % 40 < 20 ? -1 : 1));
    expect(frequency(square, 4000)).toBe(100);
    expect(frequency(square, 8000)).toBe(200);
  });

  test("needs three periods", () => {
    expect(MIN_PERIODS).toBe(3);
    // A square of period 40 samples: three crossings are two periods, four are three.
    const periods = (count: number): Float32Array => Float32Array.from({ length: count * 40 + 21 }, (_empty, index) => (index % 40 < 20 ? -1 : 1));
    expect(frequency(periods(2), 4000)).toBeUndefined();
    expect(frequency(periods(3), 4000)).toBe(100);
    expect(frequency(new Float32Array(16), 48_000)).toBeUndefined();
  });

  test("measures nothing above a twentieth of the rate", () => {
    expect(MAX_FREQUENCY_RATIO).toBe(1 / 20);
    const at = (hertz: number): number | undefined => frequency(sine(hertz, 48_000, 4096, 0.3), 48_000);
    expect(at(2399)).toBeDefined();
    expect(at(2401)).toBeUndefined();
    // Exactly a twentieth (a square of period 20 samples at 48 kHz, ten periods: 200
    // samples, past the shortest span of 192) is still measured.
    const edge = Float32Array.from({ length: 221 }, (_empty, index) => (index % 20 < 10 ? -1 : 1));
    expect(frequency(edge, 48_000)).toBe(2400);
  });

  test("measures over exactly the shortest span", () => {
    // Three periods of 20 samples at 15 kHz, a twentieth of the rate: crossings at 9.5,
    // 29.5, 49.5 and 69.5, 60 samples apart, exactly 4 ms.
    expect(15_000 * MIN_SPAN_SECONDS).toBe(60);
    const shortest = Float32Array.from({ length: 71 }, (_empty, index) => (index % 20 < 10 ? -1 : 1));
    expect(crossingSpan(shortest)).toStrictEqual({ periods: 3, span: 60 });
    expect(frequency(shortest, 15_000)).toBe(750);
  });

  /** 64 phases spread over a whole period, in radians: a domain claim holds at every phase, not a few. */
  const PHASES = Array.from({ length: 64 }, (_empty, index) => (2 * Math.PI * index) / 64);

  /**
   * The lowest frequency measured at every phase, at `rate`: four rising crossings (three
   * periods) must fit in the span of the history after its first sample, which can never
   * be a crossing, so four periods in `count - 1` samples.
   */
  const floor = (rate: number): number => ((MIN_PERIODS + 1) * rate) / (Math.round(HISTORY_SECONDS * rate) - 1);

  test("is within 0.05 Hz everywhere in its domain, at every rate of the matrix", () => {
    // The readout rounds to a tenth of a hertz: from an estimate within 0.05 Hz, it shows
    // a value within 0.1 Hz of the truth (the rounding adds at most 0.05 Hz). Over a whole
    // history the estimator is far more precise: its span is the history less at most a
    // period, and the bound of MIN_SPAN_SECONDS's derivation falls with the span.
    // Measured: 1.93e-3 Hz at worst, over 45 frequencies from the floor to a twentieth of
    // the rate, 256 phases and every rate of the matrix. The shortest span is tested below.
    for (const rate of SAMPLE_RATES) {
      const count = Math.round(HISTORY_SECONDS * rate);
      for (const hertz of [floor(rate) * 1.001, 100, 440, 1000, rate * MAX_FREQUENCY_RATIO * 0.99].filter((candidate) => candidate <= rate * MAX_FREQUENCY_RATIO)) {
        for (const phase of PHASES) {
          const measured = frequency(sine(hertz, rate, count, phase), rate);
          expect(measured, `${String(hertz)} Hz at ${String(rate)} Hz, phase ${String(phase)}`).toBeDefined();
          expect(Math.abs((measured ?? 0) - hertz)).toBeLessThan(0.05);
        }
      }
    }
  }, MATRIX_TIMEOUT);

  /**
   * The bound of MIN_SPAN_SECONDS's derivation on the error of `frequency`, in hertz, for a
   * sine at `ratio` of the rate whose first and last rising crossings are `seconds` apart:
   * `√3 h² r / (54 T)`, with `h = 2π r`. Written here from the derivation, not read from
   * the code.
   */
  const bound = (ratio: number, seconds: number): number => {
    const radians = 2 * Math.PI * ratio;
    return (Math.sqrt(3) * radians * radians * ratio) / (54 * seconds);
  };

  /**
   * A sine of `periods` periods at `rate` whose first and last rising crossings fall where
   * linear interpolation misplaces them most, in opposite directions: the first at a
   * fraction `1/2 - 1/√12` of a sample past sample 1, the last at `1/2 + 1/√12` past an
   * integer `whole` samples later, so `periods` periods last `whole + 1/√3` samples. Ends
   * one sample after the last crossing, so it holds no other rising crossing.
   */
  const worstSine = (whole: number, periods: number): { readonly samples: Float32Array; readonly period: number } => {
    const period = (whole + 1 / Math.sqrt(3)) / periods;
    const first = 1 + 1 / 2 - 1 / Math.sqrt(12);
    const count = Math.ceil(first + periods * period) + 1;
    const samples = new Float32Array(count);
    for (let index = 0; index < count; index += 1) {
      samples[index] = Math.sin((2 * Math.PI * (index - first)) / period);
    }
    return { samples, period };
  };

  test("states the figures of its derivation as the constants give them", () => {
    expect(MIN_SPAN_SECONDS * 1000).toBe(4);
    expect(bound(MAX_FREQUENCY_RATIO, 1).toExponential(2)).toBe("1.58e-4");
    expect(((bound(MAX_FREQUENCY_RATIO, 1) / 0.05) * 1000).toFixed(2)).toBe("3.17");
    expect(bound(MAX_FREQUENCY_RATIO, MIN_SPAN_SECONDS).toFixed(3)).toBe("0.040");
    const threePeriods = MIN_PERIODS / (MAX_FREQUENCY_RATIO * 48_000);
    expect((threePeriods * 1000).toFixed(2)).toBe("1.25");
    expect(bound(MAX_FREQUENCY_RATIO, threePeriods).toFixed(3)).toBe("0.127");
  });

  test("is within 0.05 Hz at its shortest span where interpolation errs most, and the bound holds there to 1%, at every rate of the matrix", () => {
    for (const rate of SAMPLE_RATES) {
      // The fewest whole samples past the shortest span, at least MIN_PERIODS periods of
      // at least 20 samples (a twentieth of the rate at most), with as many periods as
      // fit in it at 20 samples each: the highest ratio at the shortest span.
      const whole = Math.max(Math.ceil(rate * MIN_SPAN_SECONDS - 1 / Math.sqrt(3)), MIN_PERIODS * 20);
      const periods = Math.max(MIN_PERIODS, Math.floor((whole + 1 / Math.sqrt(3)) / 20));
      const { samples, period } = worstSine(whole, periods);
      expect(period).toBeGreaterThanOrEqual(20);
      expect(risingCrossings(samples)).toHaveLength(periods + 1);
      const truth = rate / period;
      const measured = frequency(samples, rate);
      expect(measured, `${String(rate)} Hz`).toBeDefined();
      const error = (measured ?? 0) - truth;
      expect(error).toBeLessThan(0.05);
      // The worst case reached: the error is the bound, which the next order exceeds by
      // 0.41% to 0.49% at these spans and ratios (measured over the matrix), under 1%.
      const predicted = bound(1 / period, (periods * period) / rate);
      expect(error).toBeGreaterThanOrEqual(predicted);
      expect(error).toBeLessThan(predicted * 1.01);
    }
  });

  test("measures nothing over a span shorter than 4 ms, at every rate of the matrix", () => {
    // At the rates where MIN_PERIODS periods at a twentieth of the rate (60 samples) last
    // 4 ms or more, the periods bind first and the span never does: the others are tested.
    const spanBinds = SAMPLE_RATES.filter((rate) => rate * MIN_SPAN_SECONDS > MIN_PERIODS * 20);
    expect(spanBinds.length).toBeGreaterThan(0);
    for (const rate of spanBinds) {
      // One sample short of the shortest span, as many periods as fit at 20 samples each.
      const whole = Math.ceil(rate * MIN_SPAN_SECONDS - 1 / Math.sqrt(3)) - 1;
      const periods = Math.floor((whole + 1 / Math.sqrt(3)) / 20);
      expect(periods).toBeGreaterThanOrEqual(MIN_PERIODS);
      const { samples } = worstSine(whole, periods);
      expect(risingCrossings(samples)).toHaveLength(periods + 1);
      expect(frequency(samples, rate), `${String(rate)} Hz`).toBeUndefined();
    }
  });

  test("measures nothing over three periods at a twentieth of 48 kHz, where the error reaches 0.12 Hz", () => {
    // Three periods of 20.19 samples: 1.26 ms, under the shortest span.
    const { samples, period } = worstSine(60, MIN_PERIODS);
    const { periods, span } = crossingSpan(samples);
    expect(periods).toBe(MIN_PERIODS);
    // Without the shortest span, the estimate would be off by more than the readout allows.
    expect((periods * 48_000) / span - 48_000 / period).toBeGreaterThan(0.12);
    expect(frequency(samples, 48_000)).toBeUndefined();
  });

  test("measures from about 47.1 Hz, the floor of the history (47.13 Hz at 8 kHz), and never at three periods per history (35.29 Hz) or fewer", () => {
    expect(SAMPLE_RATES.map((rate) => floor(rate).toFixed(2))).toContain("47.13");
    expect((MIN_PERIODS / HISTORY_SECONDS).toFixed(2)).toBe("35.29");
    for (const rate of SAMPLE_RATES) {
      expect(floor(rate)).toBeGreaterThan(47.05);
      expect(floor(rate)).toBeLessThan(47.13);
      // Three periods per history (35.29 Hz) or fewer leave at most three crossings in it.
      for (const periods of [MIN_PERIODS, MIN_PERIODS * 0.99, MIN_PERIODS / 2]) {
        for (const phase of PHASES) {
          expect(frequency(sine(periods / HISTORY_SECONDS, rate, Math.round(HISTORY_SECONDS * rate), phase), rate)).toBeUndefined();
        }
      }
    }
  }, MATRIX_TIMEOUT);
});

describe("peak", () => {
  test("is the largest absolute value", () => {
    expect(peak(new Float32Array([0.5, -0.75, 0.25]))).toBe(0.75);
    expect(peak(new Float32Array([0.5, 0.75]))).toBe(0.75);
    expect(peak(new Float32Array())).toBe(0);
  });
});

describe("scopeScene", () => {
  test("lays the grid out at +1, 0 and -1 with a margin", () => {
    expect(scopeScene(new Float32Array(), 0, 100, 200).grid).toStrictEqual([10, 100, 190]);
  });

  test("maps samples to pixels: time across, amplitude up", () => {
    const scene = scopeScene(new Float32Array([0, 1, 0, -1, 0]), 5, 100, 200);
    expect(scene).toMatchObject({ width: 100, height: 200 });
    expect(scene.trace).toStrictEqual([
      { x: 0, y: 100 },
      { x: 25, y: 10 },
      { x: 50, y: 100 },
      { x: 75, y: 190 },
      { x: 100, y: 100 },
    ]);
  });

  test("starts at the latest rising crossing that leaves a full window", () => {
    // Rising crossings at 1 and 5 (rounded up); with 4 samples shown, 5 does not fit.
    const samples = new Float32Array([-1, 1, 0.5, -0.5, -1, 1, 0.5, -0.5]);
    expect(scopeScene(samples, 4, 3, 2).trace.map((point) => point.y)).toStrictEqual([1 - 0.9, 1 - 0.45, 1 + 0.45, 1 + 0.9]);
    expect(scopeScene(samples, 3, 2, 2).trace.map((point) => point.y)).toStrictEqual([1 - 0.9, 1 - 0.45, 1 + 0.45]);
  });

  test("prefers a crossing that ends exactly at the last sample", () => {
    // Rising crossings at 1 and 3; with 2 samples shown, 3 just fits.
    const samples = new Float32Array([-1, 1, -1, 1, 0.5]);
    expect(scopeScene(samples, 2, 1, 2).trace.map((point) => point.y)).toStrictEqual([1 - 0.9, 1 - 0.45]);
  });

  test("rounds an interpolated crossing up to the first positive sample", () => {
    const samples = new Float32Array([-1, 0.5, 1, 0.5, 0, -0.5]);
    expect(scopeScene(samples, 2, 1, 2).trace[0]?.y).toBeCloseTo(1 - 0.45);
  });

  test("shows the most recent window when nothing triggers", () => {
    const samples = new Float32Array([0.1, 0.2, 0.3, 0.4]);
    expect(scopeScene(samples, 2, 1, 2).trace.map((point) => point.y)).toStrictEqual([expect.closeTo(1 - 0.3 * 0.9), expect.closeTo(1 - 0.4 * 0.9)]);
  });

  test("shows what there is when the window is longer than the samples", () => {
    expect(scopeScene(new Float32Array([0.5]), 4, 30, 2).trace).toStrictEqual([{ x: 0, y: 1 - 0.45 }]);
  });

  test("shifts the trace so that the interpolated crossing is at the left edge", () => {
    // Crossing at 0.5: the trace starts at sample 1, half a sample to the right.
    const scene = scopeScene(new Float32Array([-1, 1, 0.5, -0.5, -1]), 4, 30, 2);
    expect(scene.trace.map((point) => point.x)).toStrictEqual([5, 15, 25, 35]);
  });

  test("triggers at every rate of the matrix: the trace is the sine from its crossing", () => {
    // Every period up to 75 ms (85 ms of history, 10 ms shown) finds a crossing, and the
    // trace, shifted by the fraction of a sample, is the sine starting at phase 0 at the
    // left edge. The crossing comes from the line through two samples h radians apart (h is `radiansPerSample`),
    // which misplaces the zero of a sine by at most √3 h³ / 108 radians to third order
    // (`scope.ts`, MIN_SPAN_SECONDS), a regime these frequencies leave (h reaches π/2 at a
    // quarter of the rate); h³/8 is allowed over both regimes, held here at 64 phases of
    // each frequency at every rate, plus the binary32 rounding of the samples (2^-24):
    // never the whole sample of jitter of an integer trigger.
    for (const rate of SAMPLE_RATES) {
      const count = Math.round(HISTORY_SECONDS * rate);
      const shown = Math.round(WINDOW_SECONDS * rate);
      const step = 900 / (shown - 1);
      for (const hertz of [13.4, 440, 5000].filter((candidate) => candidate <= rate / 4)) {
        const radiansPerSample = (2 * Math.PI * hertz) / rate;
        const bound = 135 * (radiansPerSample ** 3 / 8 + 2 ** -24);
        for (const phase of Array.from({ length: 64 }, (_empty, index) => (2 * Math.PI * index) / 64)) {
          const { trace } = scopeScene(sine(hertz, rate, count, phase), shown, 900, 300);
          expect(trace).toHaveLength(shown);
          for (const point of trace) {
            const ideal = 150 - 135 * Math.sin((2 * Math.PI * hertz * (point.x / step)) / rate);
            expect(Math.abs(point.y - ideal), `${String(hertz)} Hz at ${String(rate)} Hz, phase ${String(phase)}`).toBeLessThanOrEqual(bound);
          }
        }
      }
    }
  }, MATRIX_TIMEOUT);

  test("puts a one-sample window at the left edge", () => {
    expect(scopeScene(new Float32Array([0.5]), 1, 30, 2).trace).toStrictEqual([{ x: 0, y: 1 - 0.45 }]);
  });
});

describe("frequency above its domain", () => {
  test("is off by up to 1.24 Hz at 19 kHz and 48 kHz over the page's history, the worst of 64 phases, outside the third-order regime: measured nothing", () => {
    const rate = 48_000;
    const length = Math.round(HISTORY_SECONDS * rate);
    expect(length).toBe(4080);
    // h = 2π · 19/48 is 2.49 rad a sample, far from the small h the third-order bound needs.
    let worst = 0;
    for (let phase = 0; phase < 64; phase += 1) {
      const samples = Float32Array.from({ length }, (_empty, index) => Math.sin((2 * Math.PI * 19_000 * index) / rate + (2 * Math.PI * phase) / 64));
      const { periods, span } = crossingSpan(samples);
      worst = Math.max(worst, Math.abs((periods * rate) / span - 19_000));
      expect(frequency(samples, rate)).toBeUndefined();
    }
    expect(worst.toFixed(2)).toBe("1.24");
  });

  test("measures nothing at a rate that is not a finite positive number", () => {
    const samples = Float32Array.from({ length: 4096 }, (_empty, index) => Math.sin((2 * Math.PI * 440 * index) / 48_000));
    expect([48_000, Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY, 0, -0, -48_000, Number.MIN_VALUE].map((rate) => frequency(samples, rate)?.toFixed(1))).toStrictEqual([
      "440.0",
      undefined,
      undefined,
      undefined,
      undefined,
      undefined,
      undefined,
      // The least positive rate is a rate: measured, its tiny frequency rounding to 0.
      "0.0",
    ]);
  });
});

describe("samples that are no finite number", () => {
  test("cross nowhere when no number, cross where the finite side is when infinite, and give a crossing of no number from minus infinity", () => {
    expect(risingCrossings(new Float32Array([Number.NaN, -1, 1, Number.NaN, 1]))).toStrictEqual([1.5]);
    expect(risingCrossings(new Float32Array([-1, Number.POSITIVE_INFINITY, -1, Number.POSITIVE_INFINITY]))).toStrictEqual([0, 2]);
    expect(risingCrossings(new Float32Array([Number.NEGATIVE_INFINITY, 1, -1, 1, -1, 1, -1, 1]))).toStrictEqual([Number.NaN, 2.5, 4.5, 6.5]);
  });

  test("measure no frequency when the first or the last crossing is no number", () => {
    const first = new Float32Array([Number.NEGATIVE_INFINITY, 1, -1, 1, -1, 1, -1, 1]);
    expect([crossingSpan(first), frequency(first, 100)]).toStrictEqual([{ periods: 3, span: Number.NaN }, undefined]);
    const last = new Float32Array([-1, 1, -1, 1, -1, 1, Number.NEGATIVE_INFINITY, 1]);
    expect([crossingSpan(last), frequency(last, 100)]).toStrictEqual([{ periods: 3, span: Number.NaN }, undefined]);
    // Between them, a crossing of no number counts as one, and the span runs from the first to the last.
    expect(crossingSpan(new Float32Array([-1, 1, -1, 1, Number.NEGATIVE_INFINITY, 1, -1, 1]))).toStrictEqual({ periods: 3, span: 6 });
  });

  test("leave a crossing of no number out of the scene, and draw a sample of no number at no height", () => {
    expect(scopeScene(new Float32Array([Number.NEGATIVE_INFINITY, 1, -1, 1, -1, 1]), 2, 10, 20)).toStrictEqual({
      width: 10,
      height: 20,
      grid: [1, 10, 19],
      trace: [
        { x: 5, y: 1 },
        { x: 15, y: 19 },
      ],
    });
    expect(scopeScene(new Float32Array([Number.NaN, 1]), 2, 10, 20).trace).toStrictEqual([
      { x: 0, y: Number.NaN },
      { x: 10, y: 1 },
    ]);
  });
});
