import { expect, test } from "vitest";
import { RENDER_FORMATS } from "../src/format.ts";
import { amplitudeOf, cablesOf, channel, ideal, inputErrorBound, isCables, MAX_CABLES, MAX_EXACT_FRAMES, sineError, sineErrorBound, summedSineErrorBound } from "../src/signal.ts";
import { splitMix } from "./split-mix.ts";
import { parseWav } from "../src/wav.ts";
import { makeWav, sineSamples, TWO_PI_LOW } from "./fixtures.ts";

/** The render format the engine's binary32 samples of a binary64 sine have: what `oscillator` below produces. */
const GIVEN = "binary64-as-binary32";

/** A 1 kHz sine of unit amplitude and zero phase, which `sineSamples` produces. */
const SINE = { frequency: 1000, amplitude: 1, phase: 0 };

test("reads each channel of interleaved samples", () => {
  const wav = parseWav(makeWav({ rate: 8, channels: 2, samples: [1, 2, 3, 4, 5, 6] }));
  expect(channel(wav, 0)).toStrictEqual([1, 3, 5]);
  expect(channel(wav, 1)).toStrictEqual([2, 4, 6]);
});

test("reads each channel of interleaved 64-bit samples", () => {
  const wav = parseWav(makeWav({ rate: 8, channels: 2, samples: [0.1, 0.2, 0.3, 0.4], bits: 64 }));
  expect(channel(wav, 0)).toStrictEqual([0.1, 0.3]);
  expect(channel(wav, 1)).toStrictEqual([0.2, 0.4]);
});

test("derives the error bound of each render format term by term", () => {
  const accumulated = (frames: number): number => 2 * Math.PI * frames * 2 ** -52 + 2 ** -48;
  expect(sineErrorBound(1, 0, "binary64")).toBe(2 ** -54 + 2 ** -48);
  expect(sineErrorBound(1, 1000, "binary64")).toBe(2 ** -54 + accumulated(1000));
  expect(sineErrorBound(-0.75, 10, "binary64")).toBe(2 ** -54 + 0.75 * accumulated(10));
  // Below 2^-968, the flush of values below 2^-1022 dominates the rounding.
  expect(sineErrorBound(1e-300, 0, "binary64")).toBe(2 ** -1022 + 1e-300 * 2 ** -48);
  expect(sineErrorBound(2 ** -968, 0, "binary64")).toBe(2 ** -1022 + 2 ** -968 * 2 ** -48);
  expect(sineErrorBound(2 ** -967, 0, "binary64")).toBe(2 ** -1021 + 2 ** -967 * 2 ** -48);
  expect(sineErrorBound(1, 0, "binary32")).toBe(2 ** -25 + (2 ** -22 + 2 ** -25 + 2 ** -33 + 2 ** -48));
  expect(sineErrorBound(-0.5, 8192, "binary32")).toBe(2 ** -26 + 0.5 * (2 ** -22 + 2 ** -25 + 2 ** -33 + accumulated(8192)));
  // Below 2^-101, the flush of values below 2^-126 in magnitude dominates the rounding.
  expect(sineErrorBound(2 ** -116, 0, "binary32")).toBe(2 ** -126 + 2 ** -116 * (2 ** -22 + 2 ** -25 + 2 ** -33 + 2 ** -48));
  expect(sineErrorBound(2 ** -100, 0, "binary32")).toBe(2 ** -125 + 2 ** -100 * (2 ** -22 + 2 ** -25 + 2 ** -33 + 2 ** -48));
  // A gain that is not a power of two: the sine rounded, then the product rounded again.
  expect(sineErrorBound(0.75, 0, "binary32")).toBe(2 ** -25 + 0.75 * (2 ** -22 + 2 ** -25 + 2 ** -33 + 2 ** -48));
  for (const format of ["binary64", "binary64-as-binary32", "binary32"] as const) {
    expect(sineErrorBound(0, 1000, format)).toBe(0);
  }
});

test("measures the distance to the ideal sine", () => {
  const samples = sineSamples(1, 480, 48_000, 1000);
  const error = sineError(samples, 48_000, SINE);
  expect(error).toBeGreaterThan(0);
  expect(error).toBeLessThan(1e-7);
  expect(sineError([0, 0.25], 4000, SINE)).toBe(0.75);
});

test("uses the frequency, the amplitude and the phase", () => {
  const samples = sineSamples(1, 48, 48_000, 1000);
  expect(sineError(samples, 48_000, { ...SINE, frequency: 1001 })).toBeGreaterThan(1e-3);
  expect(sineError(samples, 24_000, SINE)).toBeGreaterThan(0.1);
  expect(sineError(samples, 48_000, { ...SINE, amplitude: 0.5 })).toBeCloseTo(0.5, 2);
  expect(sineError(samples, 48_000, { ...SINE, phase: Math.PI })).toBeCloseTo(2, 2);
});

test("adds the phase", () => {
  const cosine = Array.from({ length: 48 }, (_empty, index) => Math.cos((2 * Math.PI * 1000 * index) / 48_000));
  expect(sineError(cosine, 48_000, { ...SINE, phase: Math.PI / 2 })).toBeLessThan(1e-12);
});

test("is infinite on a sample that is not finite, wherever it is", () => {
  expect(sineError([Number.NaN, 0], 4000, SINE)).toBe(Number.POSITIVE_INFINITY);
  expect(sineError([0, Number.POSITIVE_INFINITY], 4000, SINE)).toBe(Number.POSITIVE_INFINITY);
});

test("is zero for no samples", () => {
  expect(sineError([], 4000, SINE)).toBe(0);
});

test("reduces the phase exactly, however far into the case", () => {
  // 1 kHz at 8 kHz: every sample is a multiple of π/4. Far into a case, the unreduced
  // argument 2π × 1000 × n / 8000 has lost the low bits of the phase; the reduced one
  // has not.
  const last = MAX_EXACT_FRAMES - 1;
  expect(ideal(SINE, 8000, last)).toBe(Math.sin((2 * Math.PI * 7) / 8));
  expect(Math.abs(ideal(SINE, 8000, last) - Math.sin((2 * Math.PI * 1000 * last) / 8000))).toBeGreaterThan(1e-9);
  expect(ideal({ frequency: 1000, amplitude: 2, phase: 1 }, 8000, 2)).toBe(2 * Math.sin((2 * Math.PI * 2000) / 8000 + 1));
});

test("reduces the phase exactly up to the longest case, not beyond", () => {
  // A frequency with all 24 significant bits of a binary32 value: f = m × 2^-15.
  const frequency = Math.fround(440.1);
  const significand = BigInt(frequency * 2 ** 15);
  const rate = 44_100;
  const exact = (index: number): number => Number((significand * BigInt(index)) % (BigInt(rate) << 15n)) / 2 ** 15;
  const last = MAX_EXACT_FRAMES - 1;
  expect((frequency * last) % rate).toBe(exact(last));
  expect(ideal({ frequency, amplitude: 1, phase: 0 }, rate, last)).toBe(Math.sin((2 * Math.PI * exact(last)) / rate));
  // With one more bit of index the product needs 54 bits and rounds, although it is
  // about 2^39, far below 2^53: the width of the significands is the limit, not the size.
  const beyond = 2 ** 30 + 1;
  expect((frequency * beyond) % rate).not.toBe(exact(beyond));
});

test("derives the error bound term by term", () => {
  expect(sineErrorBound(1, 0, GIVEN)).toBe(2 ** -25 + 2 ** -48);
  expect(sineErrorBound(-1, 0, GIVEN)).toBe(sineErrorBound(1, 0, GIVEN));
  expect(sineErrorBound(0.75, 0, GIVEN)).toBe(2 ** -25 + 0.75 * 2 ** -48);
  expect(sineErrorBound(1.5, 0, GIVEN)).toBe(2 ** -24 + 1.5 * 2 ** -48);
  expect(sineErrorBound(0, 1000, GIVEN)).toBe(0);
  // Below 2^-126, samples rounded to binary32 are subnormal, which delivery flushes to zero:
  // an error up to 2^-126, however small the amplitude; from 2^-100 on, half an ulp again.
  expect(sineErrorBound(2 ** -125, 0, GIVEN)).toBe(2 ** -126 + 2 ** -125 * 2 ** -48);
  expect(sineErrorBound(2 ** -140, 0, GIVEN)).toBe(2 ** -126 + 2 ** -140 * 2 ** -48);
  expect(sineErrorBound(2 ** -101, 0, GIVEN)).toBe(2 ** -126 + 2 ** -101 * 2 ** -48);
  expect(sineErrorBound(2 ** -100, 0, GIVEN)).toBe(2 ** -125 + 2 ** -100 * 2 ** -48);
  expect(sineErrorBound(1, 2 ** 29, GIVEN) - sineErrorBound(1, 0, GIVEN)).toBeCloseTo(2 * Math.PI * 2 ** -23, 20);
});

/** A binary32 sine oscillator: phase accumulated in `phase` arithmetic, output rounded. */
function oscillator(frames: number, rate: number, frequency: number, step: (phase: number, increment: number) => number, gain = 1): number[] {
  const increment = Math.fround(frequency) / rate;
  let phase = 0;
  return Array.from({ length: frames }, () => {
    const sample = Math.fround(gain * Math.sin(2 * Math.PI * phase));
    phase = step(phase, increment);
    return sample;
  });
}

/** The engine's accumulation: binary64, wrapped below one cycle. */
const double = (phase: number, increment: number): number => {
  const next = phase + (increment - Math.floor(increment));
  return next >= 1 ? next - 1 : next;
};

test.each([
  // Measured worst cases: near Nyquist at 8 kHz over 1 s, and 19 999 Hz at 384 kHz over 10 s.
  [8000, 3999, 8000],
  [384_000, 19_999, 3_840_000],
  [44_100, 440.1, 44_100],
  // 2.498 cycles per sample, the regime from 2 to 4 cycles where the increment rounds by
  // up to 2^-52: the worst measured rounding (0.992 × 2^-52), over 10 s.
  [8000, 19_984, 80_000],
] as const)(
  "accepts a correct oscillator at %d Hz, %d Hz, over %d frames",
  (rate, frequency, frames) => {
    const samples = oscillator(frames, rate, frequency, double);
    const sine = { frequency: Math.fround(frequency), amplitude: 1, phase: 0 };
    expect(sineError(samples, rate, sine)).toBeLessThanOrEqual(sineErrorBound(1, frames, GIVEN));
  },
  // The 10 s case is a fixed amount of work, 3.84 million samples through the oracle's
  // reference, which cannot be shortened (the phase drift it bounds accumulates sample by
  // sample) nor skipped ahead (each phase rounds the previous one). It takes about 2.5 s
  // plain, and several times that instrumented for mutation testing on a loaded machine:
  // Vitest's default of 5 s failed the initial run of Stryker. 60 s leaves a margin of
  // more than 20 times the plain run.
  60_000,
);

test("rejects oscillators measurably worse than the engine's", () => {
  const sine = { frequency: 440, amplitude: 1, phase: 0 };
  const single = (phase: number, increment: number): number => {
    const next = Math.fround(phase + Math.fround(increment));
    return next >= 1 ? Math.fround(next - 1) : next;
  };
  const bound = sineErrorBound(1, 48_000, GIVEN);
  expect(sineError(oscillator(48_000, 48_000, 440, single), 48_000, sine)).toBeGreaterThan(bound);
  expect(sineError(oscillator(48_000, 48_000, 440, double, 0.9999995), 48_000, sine)).toBeGreaterThan(bound);
});

test("tells a gain error of 5e-7 from a correct box up to about 3e8 frames, not beyond", () => {
  // The gain error shows at the peaks, less the output rounding of those samples (2^-25).
  expect(sineErrorBound(1, 300_000_000, GIVEN) + 2 ** -25).toBeLessThan(5e-7);
  expect(sineErrorBound(1, 337_100_000, GIVEN)).toBeGreaterThan(5e-7);
  expect(sineErrorBound(1, MAX_EXACT_FRAMES, GIVEN)).toBeCloseTo(7.79e-7, 9);
});

test("accepts a correct oscillator of a subnormal amplitude", () => {
  // Every sample is subnormal: rounding it to binary32 errs by up to 2^-150, far above
  // the 2^-165 a bound scaled by the amplitude alone would allow.
  const amplitude = 2 ** -140;
  const samples = oscillator(8000, 8000, 1000.5, double, amplitude);
  const sine = { frequency: 1000.5, amplitude, phase: 0 };
  expect(sineError(samples, 8000, sine)).toBeGreaterThan(2 ** -165);
  expect(sineError(samples, 8000, sine)).toBeLessThanOrEqual(sineErrorBound(amplitude, 8000, GIVEN));
});


/**
 * The reference's own terms of `sineErrorBound`'s evaluation term, for |a| = 1, written as
 * derived there: 2π rounded (times a phase fraction below 1), the product by the reduced
 * phase, the division, the start phase added, `Math.sin` and the gain.
 */
const REFERENCE_TERMS = TWO_PI_LOW + 2 ** -53 * 2 * Math.PI + 2 ** -51 + 2 ** -50 + 2 ** -53 + 2 ** -53;

test("the evaluation term holds every term of its derivation, per format, with its margin", () => {
  // The terms of `sineErrorBound`'s evaluation term for |a| = 1, written as derived there.
  const reference = REFERENCE_TERMS;
  const box = TWO_PI_LOW + 2 ** -51;
  const totals = { binary64: reference + box + 2 ** -54, "binary64-as-binary32": reference + box + 2 ** -53, binary32: reference + box };
  for (const total of Object.values(totals)) {
    expect(total).toBeLessThanOrEqual(0.93 * 2 ** -48);
  }
  expect(totals.binary64).toBeCloseTo(3.24e-15, 17);
  expect(totals["binary64-as-binary32"]).toBeCloseTo(3.3e-15, 17);
  expect(totals.binary32).toBeCloseTo(3.19e-15, 17);
  // A start phase up to 4π (sums below 6π, half an ulp below 32) would break it.
  expect(totals.binary64 - 2 ** -50 + 2 ** -49).toBeGreaterThan(2 ** -48);
  expect(sineErrorBound(1, 0, "binary64") - 2 ** -54).toBe(2 ** -48);
});

/** The largest binary64 value below `value`, for a positive finite `value`. */
function below(value: number): number {
  const view = new DataView(new ArrayBuffer(8));
  view.setFloat64(0, value);
  view.setBigUint64(0, view.getBigUint64(0) - 1n);
  return view.getFloat64(0);
}

/** `left + right` as an unevaluated pair: the rounded sum and its exact error (Knuth's TwoSum). */
function twoSum(left: number, right: number): [number, number] {
  const sum = left + right;
  const part = sum - left;
  return [sum, left - (sum - part) + (right - part)];
}

/** `left × right` as an unevaluated pair, exactly (Dekker's product, Veltkamp's split: no fused multiply-add). */
function twoProduct(left: number, right: number): [number, number] {
  const split = (value: number): [number, number] => {
    const scaled = 134_217_729 * value;
    const high = scaled - (scaled - value);
    return [high, value - high];
  };
  const product = left * right;
  const [leftHigh, leftLow] = split(left);
  const [rightHigh, rightLow] = split(right);
  return [product, leftHigh * rightHigh - product + leftHigh * rightLow + leftLow * rightHigh + leftLow * rightLow];
}

/**
 * sin(2π · (rate − 1) / rate + phase) within about half an ulp of the result (its last
 * addition rounds), for a rate from 6434 Hz up (so that y, the argument less 4π, is within
 * 2^-10 of 0) and a `phase` just below 2π: y = phase − 2π (rate + 1) / rate in double-double
 * (2π as `2 * Math.PI` plus {@link TWO_PI_LOW}, the quotient corrected by its exact
 * remainder), then sin y = y − y³/6 + y⁵/120, whose next term, |y|⁷/5040, is below 2e-25.
 */
function sineNearFourPi(rate: number, phase: number): number {
  const [high, highError] = twoProduct(2 * Math.PI, rate + 1);
  const scaled = high + (highError + TWO_PI_LOW * (rate + 1));
  const quotient = scaled / rate;
  const [back, backError] = twoProduct(quotient, rate);
  const correction = (scaled - back - backError + (highError + TWO_PI_LOW * (rate + 1) - (scaled - high))) / rate;
  const [y, yError] = twoSum(phase, -quotient);
  const low = yError - correction;
  return y + (low - y ** 3 / 6 + y ** 5 / 120);
}

/**
 * sin(2π · (rate − 1) / rate + phase) at the phase just below 2π, by rate, as the nearest
 * binary64 values: computed apart, in 80-digit decimal arithmetic from 80 digits of π (the
 * script is in the body of the commit that adds them).
 */
const EXACT_NEAR_FOUR_PI: ReadonlyMap<number, number> = new Map([
  [8000, -0.0007853980826530718],
  [44_100, -0.0001424758568247643],
  [48_000, -0.000130899693526886],
  [384_000, -1.6362461737849826e-5],
]);

test.each([8000, 44_100, 48_000, 384_000])(
  "evaluates the reference within its derived terms at the largest argument they allow, just below 4π, at %d Hz",
  (rate) => {
    // The largest start phase `parseExpectations` accepts, below 2π, on the reduced phase
    // (rate − 1) / rate of a cycle: the sum, just below 4π, is the largest argument of an
    // integer frequency, where the division and the start phase round the most (a binary32
    // frequency can reduce a little higher, in the same binade, with the same terms). A
    // phase just below 2π is the angle of one just above 0: this test holds the rounding,
    // while the tests at π and π/2 above show that the phase is used.
    const phase = below(2 * Math.PI);
    const sine = { frequency: 1, amplitude: 1, phase };
    const argument = (2 * Math.PI * (rate - 1)) / rate + phase;
    expect(argument).toBeLessThan(4 * Math.PI);
    expect(argument).toBeGreaterThan(4 * Math.PI - 2 ** -10);
    const exact = sineNearFourPi(rate, phase);
    expect(Math.abs(ideal(sine, rate, rate - 1) - exact)).toBeLessThanOrEqual(REFERENCE_TERMS);
    // The cheat it refuses: a reference whose argument is rounded to binary32 errs by
    // 2^-23.6 to 2^-21.1 at these rates, far beyond the terms.
    const rounded = Math.sin(Math.fround(argument));
    expect(Math.abs(rounded - exact)).toBeGreaterThan(REFERENCE_TERMS);
  },
);

test.each([...EXACT_NEAR_FOUR_PI])("computes the exact sine near 4π at %d Hz, as computed apart", (rate, value) => {
  // Within 2^-60 of the value computed apart, far below the terms (2.5e-15) the test above
  // holds the reference to: a helper in plain binary64, its y erring by 2π's rounding
  // (2.45e-16), the product's (2^-53 · 2π, 6.98e-16, once divided by the rate) and the
  // division's (half an ulp below 8, 2^-51), would err by up to 1.39e-15 and fail here.
  expect(Math.abs(sineNearFourPi(rate, below(2 * Math.PI)) - value)).toBeLessThan(2 ** -60);
  const plain = Math.sin(below(2 * Math.PI) - (2 * Math.PI * (rate + 1)) / rate);
  expect(Math.abs(plain - value)).toBeGreaterThan(2 ** -60);
});

/**
 * The sum of `terms` in the reduction order of `spec/engine-design.md`, decision 28, each sum
 * rounded to binary32, written literally from the rule and apart from the engine and from
 * `bindings/audio-wasm`'s copy, which this package does not read: term `k` goes to lane
 * `k mod 16`, each lane summing its terms in increasing `k` from -0; then lane `i` with lane
 * `i + 8`, then `i + 4`, `i + 2`, `i + 1`.
 */
function reductionOrder32(terms: readonly number[]): number {
  const lanes = Array.from({ length: 16 }, () => -0);
  terms.forEach((term, index) => {
    lanes[index % 16] = Math.fround((lanes[index % 16] ?? Number.NaN) + term);
  });
  for (const half of [8, 4, 2, 1]) {
    for (let lane = 0; lane < half; lane += 1) {
      lanes[lane] = Math.fround((lanes[lane] ?? Number.NaN) + (lanes[lane + half] ?? Number.NaN));
    }
  }
  return lanes[0] ?? Number.NaN;
}

/** The sum of `terms` from the first, each other added in turn, rounded to binary32: an order decision 28 rejects. */
function sequentialSum32(terms: readonly number[]): number {
  return terms.slice(1).reduce((sum, term) => Math.fround(sum + term), terms[0] ?? Number.NaN);
}

test("sums in decision 28's order, which differs from the sequential sum", () => {
  // 0.5 + 2^-24 is exact in binary32 (24 bits). Five of them, worked by hand: the lanes hold one
  // each; lane 0 with lane 4 doubles exactly (1 + 2^-23); then lane 0 with lane 2,
  // 1.5 + 3·2^-24, rounds its tie to even, up to 1.5 + 2^-22, and lane 1 with lane 3 doubles;
  // the last step, 2.5 + 3·2^-23, rounds its tie to even, up to 2.5 + 2^-21. In sequence, the
  // sum of three is the same 1.5 + 2^-22, then the sums of four and five drop their 2^-24:
  // 2.5 + 2^-22.
  const sample = 0.5 + 2 ** -24;
  expect(reductionOrder32(Array.from({ length: 5 }, () => sample))).toBe(2.5 + 2 ** -21);
  expect(sequentialSum32(Array.from({ length: 5 }, () => sample))).toBe(2.5 + 2 ** -22);
  // Past 16 cables a lane holds two terms: seventeen differ as well.
  const seventeen = Array.from({ length: 17 }, () => sample);
  expect(reductionOrder32(seventeen)).not.toBe(sequentialSum32(seventeen));
  // Lanes with one term are copied, empty ones left out: one cable is its sample, -0 included.
  expect(Object.is(reductionOrder32([-0]), -0)).toBe(true);
  expect(reductionOrder32([sample])).toBe(sample);
});

test("rounds the sum of cables in decision 28's order within its term", () => {
  // Binary32 samples in [-1, 1], as a sine box gives, k of one sample summed in decision 28's
  // order, each sum rounded to binary32; k·s is exact in binary64 (24 bits and at most
  // ⌈log2 MAX_CABLES⌉ more, within its 53, asserted first), so each distance is exact. The additions' term, `2^-24·(3 + … + k)` of a full-scale sine,
  // a majorant of every order (`summedSineErrorBound`), holds every one. The edges: ±1, the
  // zeros and the smallest normal. Controls: the sum of three already rounds, and the order
  // read differs from the sequential sum at some count and sample.
  const draw = splitMix(0x5eedn);
  const samples = [1, -1, 0, -0, 2 ** -126, -(2 ** -126), ...Array.from({ length: 4096 }, () => Math.fround(2 * draw() - 1))];
  // Every count the parser accepts, to its limit, read from the constant after it is pinned.
  expect(MAX_CABLES).toBe(64);
  expect(24 + Math.ceil(Math.log2(MAX_CABLES))).toBeLessThanOrEqual(53);
  let rounded = false;
  let ordered = false;
  for (let cables = 2; cables <= MAX_CABLES; cables++) {
    const term = 2 ** -24 * ((cables * (cables + 1)) / 2 - 3);
    for (const sample of samples) {
      const terms = Array.from({ length: cables }, () => sample);
      const sum = reductionOrder32(terms);
      const distance = Math.abs(sum - cables * sample);
      expect(distance).toBeLessThanOrEqual(term * Math.abs(sample));
      rounded ||= cables === 3 && distance > 0;
      ordered ||= sum !== sequentialSum32(terms);
    }
  }
  expect(rounded).toBe(true);
  expect(ordered).toBe(true);
  // MAX_CABLES - 1 counts of 4,102 samples, each summed in that order and bounded: 1.6 s plain (measured
  // 2026-12-13 on the maintainer's Mac, at a load near 12), slow under Stryker's instrumentation:
  // given its time.
}, 60_000);

test("bounds a sum of cables term by term, and one cable as a sine", () => {
  // Four cables over 4,096 frames, computed apart: acc = 2π·4096·2^-52 + 2^-48.
  const acc = 2 * Math.PI * 4096 * 2 ** -52 + 2 ** -48;
  const cable32 = 2 ** -22 + 2 ** -33 + 2 ** -25 + acc;
  expect(summedSineErrorBound(cablesOf(4), 4096, "binary32")).toBe(4 * cable32 + 2 ** -24 * (1 + cable32) * 7);
  const cable64 = 2 ** -54 + acc;
  expect(summedSineErrorBound(cablesOf(4), 4096, "binary64")).toBe(4 * cable64 + 2 ** -53 * (1 + cable64) * 7);
  expect(summedSineErrorBound(cablesOf(4), 4096, "binary64-as-binary32")).toBe(4 * cable64 + 2 ** -53 * (1 + cable64) * 7 + 2 ** -23);
  // The flush, below the smallest normal, lies within each absolute term: a cable's is above it.
  expect(cable64).toBeGreaterThan(2 ** -126);
  // Two cables: one exact addition, no rounded sum; given as binary32, the delivery's half ulp of
  // the binade below 2, 2^-24.
  expect(summedSineErrorBound(cablesOf(2), 4096, "binary32")).toBe(2 * cable32);
  expect(summedSineErrorBound(cablesOf(2), 4096, "binary64")).toBe(2 * cable64);
  expect(summedSineErrorBound(cablesOf(2), 4096, "binary64-as-binary32")).toBe(2 * cable64 + 2 ** -24);
  // Counts that are not a power of two, and the most, in each format: 3 + … + k is 3, 12 and
  // 2,077; the delivery, 2^(⌈log2 k⌉ − 25), is 2^-23, 2^-22 and 2^-19.
  for (const [cables, partials, delivered] of [
    [3, 3, 2 ** -23],
    [5, 12, 2 ** -22],
    [64, 2077, 2 ** -19],
  ] as const) {
    expect(summedSineErrorBound(cablesOf(cables), 4096, "binary32")).toBe(cables * cable32 + 2 ** -24 * (1 + cable32) * partials);
    expect(summedSineErrorBound(cablesOf(cables), 4096, "binary64")).toBe(cables * cable64 + 2 ** -53 * (1 + cable64) * partials);
    expect(summedSineErrorBound(cablesOf(cables), 4096, "binary64-as-binary32")).toBe(cables * cable64 + 2 ** -53 * (1 + cable64) * partials + delivered);
  }
  // The sum's bound holds a single sine of the same amplitude's in every format, at every
  // count of cables and length (the additions round more than one product), so that a sum fed
  // as one sine of its amplitude stays within its plan (`limited_settling`); but two cables in
  // binary32, whose sum's bound is two cables' and no addition (two equal sines sum exactly),
  // where one sine's credits its product by the amplitude `u·|A|/2`, a product by 2 making none:
  // that sine errs by twice a cable, the sum's bound.
  const lengths = [1, 4096, 1_000_000];
  const looser = RENDER_FORMATS.flatMap((format) =>
    Array.from({ length: MAX_CABLES - 1 }, (_unused, index) => index + 2).flatMap((count) =>
      lengths.filter((frames) => !(summedSineErrorBound(cablesOf(count), frames, format) >= sineErrorBound(count, frames, format))).map((frames) => `${format} ${String(count)} ${String(frames)}`),
    ),
  );
  expect(looser).toStrictEqual(lengths.map((frames) => `binary32 2 ${String(frames)}`));
  for (const frames of lengths) {
    expect((sineErrorBound(2, frames, "binary32") - summedSineErrorBound(cablesOf(2), frames, "binary32")) / 2 ** -24).toBeCloseTo(1, 9);
  }
  // A single sine is bounded as a sine; a sum, by its cables.
  expect(inputErrorBound({ amplitude: 0.5 }, 4096, "binary32")).toBe(sineErrorBound(0.5, 4096, "binary32"));
  expect(inputErrorBound({ cables: cablesOf(4) }, 4096, "binary64")).toBe(summedSineErrorBound(cablesOf(4), 4096, "binary64"));
});

test("takes as cables only a whole count from two to the most, through its one constructor and its guard", () => {
  expect(MAX_CABLES).toBe(64);
  for (const count of [2, 3, 64]) {
    expect(isCables(count), String(count)).toBe(true);
    expect(cablesOf(count)).toBe(count);
  }
  for (const value of [1, 65, 0, -2, 2.5, Number.NaN, Number.POSITIVE_INFINITY, "4", null, undefined]) {
    expect(isCables(value), String(value)).toBe(false);
  }
  for (const count of [1, 65, 2.5, Number.NaN]) {
    expect(() => cablesOf(count)).toThrow(new RangeError(`a sine is summed from a whole number of cables from 2 to 64: got ${String(count)}`));
  }
});

test("derives a summed sine's amplitude from its cables, and keeps a single sine's", () => {
  expect(amplitudeOf({ cables: cablesOf(4) })).toBe(4);
  expect(amplitudeOf({ amplitude: -0.5 })).toBe(-0.5);
  // The sum's bound reads its cables, never an amplitude given beside them.
  expect(inputErrorBound({ cables: cablesOf(4) }, 4096, "binary32")).toBe(summedSineErrorBound(cablesOf(4), 4096, "binary32"));
  expect(inputErrorBound({ amplitude: 4 }, 4096, "binary32")).toBe(sineErrorBound(4, 4096, "binary32"));
});
