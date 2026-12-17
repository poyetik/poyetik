// The levels of `measure` checked by another algorithm: projections read from a discrete
// Fourier transform at coherent sampling, where the fit's least squares and the transform's
// bins agree exactly (`spec/measurements.md`, "Independence of the checks").
import { describe, expect, test, vi } from "vitest";
import { HARMONICS, measure, type Harmonics, MeasureError } from "../src/measure.ts";
import { dyadic, fixed, ln, LN_ERROR, PRECISION, TERMS } from "./exact.ts";
import { TAU_ERROR } from "./fixtures.ts";
import { splitMix } from "./split-mix.ts";

/** Frames of every signal: a power of two, so that `m·n mod N` and the division by N are exact. */
const FRAMES = 4096;
/** The sample rate, in hertz. */
const RATE = 48_000;
/** The fundamental's bin: 64 cycles over the signal, 750 Hz; its tenth harmonic, bin 640, lies below Nyquist (bin 2048). */
const BIN = 64;
/** The fundamental, in hertz: `BIN · RATE / FRAMES`, exact. */
const FUNDAMENTAL = (BIN * RATE) / FRAMES;
/** The harmonic fit's highest order: `HARMONICS` of the measurements, held equal to it below. */
const HIGHEST = 10;
/** The unit roundoff of binary64. */
const UNIT = 2 ** -53;

/*
 * The platform's mathematical functions, as V8 12.4.254.21 (Node 22.23.4's) implements them:
 * `Math.log10` and `**` are ports of fdlibm (`src/base/ieee754.cc`, `log10` and `pow`), whose
 * sources state no bound but "nearly rounded"; so each credit below is `2u` relative (one ulp
 * at the least, nearly two at the most, as a result's ulp lies between `u` and `2u` of it), measured at
 * every input the tests reach (the tests "measures … at every input"), not assumed. `Math.hypot`
 * is a Torque builtin (`src/builtins/math.tq`, `MathHypot`), whose bound is derived from its
 * code and measured the same way.
 */

/** The relative error credited to `Math.log10`: `2u` of the result, measured where used. */
const LOG10_CREDIT = 2 * UNIT;

/** The relative error credited to `**`: `2u` of the result, measured where used. */
const POW_CREDIT = 2 * UNIT;

/**
 * The relative error of `Math.hypot(a, b)` for finite `a`, `b` with no overflow or underflow:
 * `MathHypot` divides each by the larger magnitude (the larger to exactly 1, the smaller within
 * `u`), squares them (the smaller's square within `3u`), adds them in a Kahan loop whose
 * compensation is exactly zero for two terms (one rounding, the sum within `1.5u` of `1 + t²`
 * from the square's `3u · t²/(1 + t²)` and `u` of its own, `2.5u`), takes the square root (half
 * of that, `1.25u`, and `u`) and multiplies by the larger magnitude (`u`): `3.25u`. The ×2 and
 * the division by N around it are exact, N a power of two.
 */
const HYPOT_CREDIT = 3.25 * UNIT;

/**
 * The rounding counts of the comparisons, in units of `u`, each derived from the steps it
 * covers, each step within `u` of its exact result (first order; the factor `1 + 2^-40` the
 * comparisons apply covers the rest), a sum of `n` positive terms within `(n - 1)u` and its
 * products within `u` each:
 * - `fitted`, THD+N's fit side: the measurements' `√(2·P)` (its square within `2u` of `2P`),
 *   their quotient of the residual power by `P`, and the test's `F·F` and product by the ratio;
 *   `P` cancels: 5;
 * - `thd`: the measurements' harmonic power (`2(H - 1)` positive terms, each `0.5 · c · c`, the
 *   half exact), their fundamental's (two terms, 2) and the quotient, `2H + 1`; the test's
 *   harmonic power (`H - 1` squares), fundamental (`F·F`) and quotient, `H + 1`;
 * - `snr`: the measurements' fundamental power (2) and quotient (1), the test's `F·F` and
 *   quotient (2): 5.
 */
const ROUNDINGS = { fitted: 5, thd: 3 * HIGHEST + 2, snr: 5 } as const;

/**
 * The rounding count of the transform's residual `ms - dc² - Σ` over `terms` powers, in units of
 * `u · ms`: the powers' sum within `terms · u` of it, the DC's square within `u` of it, both
 * together at most `ms` (Parseval, held by each comparison), and the two subtractions within `u`
 * of a result at most `ms` each: `terms + 2`.
 */
function residualRoundings(terms: number): number {
  return terms + 2;
}

/** The factor that covers the second-order terms of every first-order count above. */
const SECOND_ORDER = 1 + 2 ** -40;
/** A sum of binary64 terms, compensated (Neumaier, 1974): within `2u` of the sum plus `N²u²` of the sum of magnitudes. */
class Compensated {
  /** The running sum. */
  #sum = 0;
  /** The running correction. */
  #correction = 0;

  /**
   * Adds `term`.
   * @param term The term.
   */
  add(term: number): void {
    const total = this.#sum + term;
    this.#correction += Math.abs(this.#sum) >= Math.abs(term) ? this.#sum - total + term : term - total + this.#sum;
    this.#sum = total;
  }

  /** The sum. */
  value(): number {
    return this.#sum + this.#correction;
  }
}

/** A test signal: a DC offset, harmonics of the fundamental (order, amplitude, phase), and uniform noise of a step from a seed. */
interface Signal {
  /** What it is, named in the test's title. */
  readonly name: string;
  /** The DC offset. */
  readonly dc: number;
  /** Each harmonic: its order, amplitude and phase (radians). */
  readonly tones: readonly (readonly [order: number, amplitude: number, phase: number])[];
  /** The step of the uniform noise, 0 for none. */
  readonly noise: number;
  /** The noise's seed. */
  readonly seed: bigint;
}

/** The angle of bin `bin` at frame `frame`: `2π · ((bin · frame) mod N) / N`, the turns reduced exactly. */
function angle(bin: number, frame: number): number {
  return (2 * Math.PI * ((bin * frame) % FRAMES)) / FRAMES;
}

/** The samples of `signal`. */
function samplesOf(signal: Signal): Float64Array {
  const draw = splitMix(signal.seed);
  return Float64Array.from({ length: FRAMES }, (_empty, frame) => {
    const tones = signal.tones.reduce((total, [order, amplitude, phase]) => total + amplitude * Math.cos(angle(order * BIN, frame) + phase), 0);
    return signal.dc + tones + signal.noise * (draw() - 0.5);
  });
}

/** What the transform reads of `samples`: the amplitude at a bin, the DC, the mean square, the peak, and the sum of magnitudes the error bounds scale with. */
interface Spectral {
  /** The amplitude of the component at `bin`: `2|X[bin]|/N`. */
  readonly amplitude: (bin: number) => number;
  /** The cosine's and the sine's coefficients of the component at `bin`, a bin strictly between 0 and N/2: `2·Re X[bin]/N` and `−2·Im X[bin]/N`. */
  readonly coefficients: (bin: number) => readonly [number, number];
  /** The largest absolute sample. */
  readonly peak: number;
  /** The mean, `X[0]/N`. */
  readonly dc: number;
  /** The mean square, the power of the whole signal (Parseval). */
  readonly meanSquare: number;
  /** The sum of the samples' magnitudes. */
  readonly magnitudes: number;
}

/** The direct transform of `samples` at the bins it is asked, each component a compensated sum (`X[m] = Σ x[n] e^(−2πimn/N)`). */
function spectral(samples: Float64Array): Spectral {
  const component = (bin: number): [number, number] => {
    const [re, im] = [new Compensated(), new Compensated()];
    samples.forEach((sample, frame) => {
      re.add(sample * Math.cos(angle(bin, frame)));
      im.add(-sample * Math.sin(angle(bin, frame)));
    });
    return [re.value(), im.value()];
  };
  const squares = new Compensated();
  const magnitudes = new Compensated();
  samples.forEach((sample) => {
    squares.add(sample * sample);
    magnitudes.add(Math.abs(sample));
  });
  return {
    amplitude: (bin) => {
      const [re, im] = component(bin);
      return (2 * Math.hypot(re, im)) / FRAMES;
    },
    coefficients: (bin) => {
      const [re, im] = component(bin);
      return [(2 * re) / FRAMES, (-2 * im) / FRAMES];
    },
    peak: samples.reduce((largest, sample) => Math.max(largest, Math.abs(sample)), 0),
    dc: component(0)[0] / FRAMES,
    meanSquare: squares.value() / FRAMES,
    magnitudes: magnitudes.value(),
  };
}

/**
 * The error bounds of {@link spectral}, absolute:
 * - an amplitude: each product `x·cos θ` errs by `|x|` times the angle's error (`2π·u` for its
 *   roundings, `|fl(2π) − 2π|`) and the cosine's and the product's (`u` each: the cosine's and
 *   the sine's credited, no source stating a bound, measured by #24 step 304); the compensated sum
 *   adds `2u` of its value and `N²u²` of the magnitudes; both components so, then `hypot`
 *   ({@link HYPOT_CREDIT} of the amplitude), the ×2 and the division by N exact;
 * - a coefficient: a component's error times `2/N`, a power of two, exact;
 * - the DC: the same sum with no angle (`cos 0 = 1` exactly);
 * - the mean square: each square `u`, the sum `2u` and `N²u²`, the division exact (N a power of two).
 */
function spectralErrors(read: Spectral, amplitude: number): { amplitude: number; coefficient: number; dc: number; meanSquare: number } {
  const perTerm = 2 * Math.PI * UNIT + TAU_ERROR + 2 * UNIT;
  const summed = 2 * UNIT + FRAMES * FRAMES * UNIT * UNIT;
  const component = read.magnitudes * (perTerm + summed);
  return {
    amplitude: ((2 * Math.SQRT2) / FRAMES) * component + HYPOT_CREDIT * amplitude,
    coefficient: (2 / FRAMES) * component,
    dc: (read.magnitudes * summed) / FRAMES,
    meanSquare: (UNIT + summed) * read.meanSquare,
  };
}

/**
 * The power of a level in decibels: `10^(L/10)`, and the relative error of that round trip. The
 * measurements wrote `L = 10 · log10(r)`, `log10` within {@link LOG10_CREDIT} and the product
 * within `u`; dividing by 10 adds `u`; so `L/10` is within `(LOG10_CREDIT + 2u) · |L/10|` of
 * `log10 r`, an error `Δ` that `10^` turns into a relative `ln 10 · Δ`, and `**` adds
 * {@link POW_CREDIT}. First order, within {@link SECOND_ORDER} for `|L/10|` below `2^20`.
 */
function fromDecibels(level: number): [power: number, error: number] {
  if (!(Math.abs(level / 10) < 2 ** 20)) {
    throw new RangeError(`a level of ${String(level)} dB is beyond the round trip's derivation`);
  }
  return [10 ** (level / 10), (Math.LN10 * Math.abs(level / 10) * (LOG10_CREDIT + 2 * UNIT) + POW_CREDIT) * SECOND_ORDER];
}

/** The signals checked: a pure tone, DC and harmonics, and tones in noise loud and quiet. */
const SIGNALS: readonly Signal[] = [
  { name: "a pure tone", dc: 0, tones: [[1, 0.8, 0.7]], noise: 0, seed: 1n },
  { name: "a tone with DC and harmonics", dc: 0.01, tones: [[1, 0.5, 0.3], [2, 1e-3, 1.1], [3, 3e-4, -0.4], [7, 2e-5, 2]], noise: 0, seed: 1n },
  { name: "a tone in noise", dc: -0.02, tones: [[1, 0.6, -1.2], [3, 5e-4, 0.5]], noise: 1e-3, seed: 0x5eedn },
  { name: "a quiet tone in loud noise", dc: 0, tones: [[1, 0.05, 0.9]], noise: 0.02, seed: 42n },
];

/**
 * The largest floor a fit of the orders 0 to `highest` can give `read`'s samples, found apart
 * from the measurements: `2^-36 · (peak + Σ|c|)` (`spec/measurements.md`, "Error of the
 * measurements", its `FLOOR` written here as the spec gives it, never read from the code).
 * At coherent sampling a fit's exact coefficients are the transform's (the DC `X[0]/N`, each
 * harmonic's two `2·X/N`), each read within its error; the fit's own `K` coefficients err by `δ`
 * each, `K·δ` below the harmonic fit's residual bound, at most half of `FLOOR` of the exact
 * `peak + Σ|c|` (`measure.test.ts`, "bounds its own error by the floor, term by term"); and the
 * fit's floor rounds `K` times (its sum of the `K` coefficients from zero, `K - 1`, the peak's
 * addition, the product by `FLOOR`, a power of two, exact) and this cap `K + 4` times (its sum
 * of the coefficients from the DC's, `K - 1`, the product of the unknowns by the error, the two
 * additions, and the products by `1 + FLOOR/2` and by the rounding factor, each exact itself,
 * `FLOOR` by a power of two), `2K + 4` in all: the `2(K + 2)u` it counts, upward.
 */
function floorCap(read: Spectral, errors: { coefficient: number }, highest: number): number {
  const floor = 2 ** -36;
  const unknowns = 2 * highest + 1;
  const harmonics = Array.from({ length: highest }, (_empty, index) => read.coefficients((index + 1) * BIN));
  const coefficients = harmonics.reduce((total, [cosine, sine]) => total + Math.abs(cosine) + Math.abs(sine), Math.abs(read.dc));
  const exact = read.peak + coefficients + unknowns * errors.coefficient;
  return floor * exact * (1 + floor / 2) * (1 + 2 * (unknowns + 2) * UNIT);
}

/** A level of a fit against the transform's reading of it: their difference, and the bound it lies within when both read the same signal. */
interface Comparison {
  /** The absolute difference of the two readings. */
  readonly difference: number;
  /** The sum of both readings' error bounds. */
  readonly bound: number;
}

/** What both algorithms read of one signal. */
interface Readings {
  /** The fits' levels. */
  readonly measured: ReturnType<typeof measure>;
  /** The harmonic fit's levels. */
  readonly levels: Harmonics;
  /** The transform's reading. */
  readonly read: Spectral;
  /** The transform's amplitude of each harmonic, the fundamental first. */
  readonly amplitudes: readonly number[];
  /** The transform's fundamental amplitude. */
  readonly fundamental: number;
  /** The transform's error bounds. */
  readonly errors: ReturnType<typeof spectralErrors>;
}

/** What both algorithms read of `signal`. */
function readingsOf(signal: Signal): Readings {
  const samples = samplesOf(signal);
  const measured = measure(samples, RATE, FUNDAMENTAL);
  const harmonics = measured.harmonics;
  if (harmonics instanceof MeasureError) {
    throw harmonics;
  }
  const read = spectral(samples);
  const amplitudes = Array.from({ length: HIGHEST }, (_empty, index) => read.amplitude((index + 1) * BIN));
  const fundamental = amplitudes[0] ?? 0;
  return { measured, levels: harmonics, read, amplitudes, fundamental, errors: spectralErrors(read, fundamental) };
}

/**
 * THD+N: the sine fit's residual power against the transform's mean square less `read`'s DC
 * power and the fundamental's. The fit's residual root mean square is within its floor, so its
 * power within `2·r·floor + floor²`; the transform's within the sum of its terms' errors; both
 * through the round trips.
 */
function thdPlusN({ measured, fundamental, errors }: Readings, read: Spectral): Comparison {
  const floor = measured.sine.floor;
  const fundamentalPower = (fundamental * fundamental) / 2;
  const residual = read.meanSquare - read.dc * read.dc - fundamentalPower;
  const [ratio, roundTrip] = fromDecibels(measured.thdPlusN);
  const fitted = ((measured.fundamental * measured.fundamental) / 2) * ratio;
  const rms = Math.sqrt(Math.max(fitted, residual, 0));
  const fitError = 2 * rms * floor + floor * floor + fitted * (roundTrip + ROUNDINGS.fitted * UNIT * SECOND_ORDER) + measured.fundamental * floor * ratio;
  const spectralError =
    errors.meanSquare + 2 * Math.abs(read.dc) * errors.dc + errors.dc ** 2 + fundamental * errors.amplitude + errors.amplitude ** 2 + residualRoundings(1) * UNIT * read.meanSquare * SECOND_ORDER;
  return { difference: Math.abs(fitted - residual), bound: fitError + spectralError };
}

/** The error of the power of each of `amplitudes`, read within the harmonic fit's floor plus the transform's bound: `2·a·e + e²`. */
function powerErrors({ levels, errors }: Readings, amplitudes: readonly number[]): number[] {
  const each = levels.quality.floor + errors.amplitude;
  return amplitudes.map((amplitude) => 2 * amplitude * each + each ** 2);
}

/**
 * THD: the harmonic fit's harmonics' power over its fundamental's, against the same ratio of
 * `amplitudes`, each power within its share of the bounds, compared as ratios; null when the
 * fit gives no THD or `amplitudes` hold no harmonic power.
 */
function thd(readings: Readings, amplitudes: readonly number[]): Comparison | null {
  const { levels, fundamental } = readings;
  const fundamentalPower = (fundamental * fundamental) / 2;
  const harmonicPower = amplitudes.slice(1).reduce((total, amplitude) => total + (amplitude * amplitude) / 2, 0);
  if (levels.thd === null || !(harmonicPower > 0)) {
    return null;
  }
  const [fundamentalError = 0, ...harmonicErrors] = powerErrors(readings, amplitudes);
  const harmonicError = harmonicErrors.reduce((total, error) => total + error, 0);
  const [measured, roundTrip] = fromDecibels(levels.thd);
  const expected = harmonicPower / fundamentalPower;
  const relative = harmonicError / harmonicPower + fundamentalError / fundamentalPower + roundTrip + ROUNDINGS.thd * UNIT * SECOND_ORDER;
  return { difference: Math.abs(measured - expected), bound: relative * expected };
}

/** SNR: the harmonic fit's residual power against `read`'s mean square less its DC's power and every harmonic's, each within its share of the bounds. */
function snr(readings: Readings, read: Spectral): Comparison {
  const { levels, amplitudes, fundamental, errors } = readings;
  const harmonicFloor = levels.quality.floor;
  const fundamentalPower = (fundamental * fundamental) / 2;
  const allHarmonics = amplitudes.reduce((total, amplitude) => total + (amplitude * amplitude) / 2, 0);
  const [fundamentalError = 0, ...harmonicErrors] = powerErrors(readings, amplitudes);
  const harmonicError = harmonicErrors.reduce((total, error) => total + error, 0);
  const harmonicResidual = read.meanSquare - read.dc * read.dc - allHarmonics;
  const [ratio, roundTrip] = fromDecibels(levels.snr);
  const fittedResidual = fundamentalPower / ratio;
  const residualError =
    2 * Math.sqrt(Math.max(fittedResidual, harmonicResidual, 0)) * harmonicFloor +
    harmonicFloor ** 2 +
    errors.meanSquare +
    2 * Math.abs(read.dc) * errors.dc +
    errors.dc ** 2 +
    harmonicError +
    fundamentalError +
    residualRoundings(HIGHEST) * UNIT * read.meanSquare * SECOND_ORDER;
  return { difference: Math.abs(fittedResidual - harmonicResidual), bound: residualError + fittedResidual * (roundTrip + fundamentalError / fundamentalPower + ROUNDINGS.snr * UNIT * SECOND_ORDER) };
}

describe("an independent algorithm", () => {
  test("fits the harmonics to the order the measurements ship", () => {
    expect(HIGHEST).toBe(HARMONICS);
  });

  test.each(SIGNALS.map((signal) => [signal.name, signal] as const))("reads %s's levels as the transform does", (_name, signal) => {
    const readings = readingsOf(signal);
    const { measured, levels, read, fundamental, errors } = readings;

    // Both fits' floors, which every bound below scales with, within what the transform finds
    // apart from the measurements.
    expect(measured.sine.floor).toBeLessThanOrEqual(floorCap(read, errors, 1));
    expect(levels.quality.floor).toBeLessThanOrEqual(floorCap(read, errors, HIGHEST));

    // The fundamental's amplitude: the fit within its floor, the transform within its bound,
    // the whole below 10^-10 of the amplitude, the spec's figure.
    const floor = measured.sine.floor;
    expect(Math.abs(measured.fundamental - fundamental)).toBeLessThanOrEqual(floor + errors.amplitude);
    expect(floor + errors.amplitude).toBeLessThan(1e-10 * fundamental);

    // The residuals' rounding counts take the DC's and the harmonics' powers at most the mean square.
    const powers = readings.amplitudes.reduce((total, amplitude) => total + (amplitude * amplitude) / 2, read.dc * read.dc);
    expect(powers).toBeLessThanOrEqual(read.meanSquare * SECOND_ORDER);

    const levelsOf = [thdPlusN(readings, read), thd(readings, readings.amplitudes), snr(readings, read)];
    expect(levelsOf.filter((comparison) => comparison !== null && !(comparison.difference <= comparison.bound))).toStrictEqual([]);
  });

  test("bites: the floors' caps refuse a doubled floor, and the comparisons a reading that kept the DC or dropped a harmonic", () => {
    // The control: the same caps and comparisons, given a floor doubled, a transform reading
    // that forgets the DC (THD+N, SNR) or a harmonic (THD), refuse it.
    const signal = SIGNALS[1];
    if (signal === undefined) {
      throw new Error("the signal with DC and harmonics");
    }
    const readings = readingsOf(signal);
    const { measured, levels, read, errors, amplitudes } = readings;
    expect(2 * measured.sine.floor).toBeGreaterThan(floorCap(read, errors, 1));
    expect(2 * levels.quality.floor).toBeGreaterThan(floorCap(read, errors, HIGHEST));
    const withDc = thdPlusN(readings, { ...read, dc: 0 });
    expect(withDc.difference).toBeGreaterThan(withDc.bound);
    const noiseWithDc = snr(readings, { ...read, dc: 0 });
    expect(noiseWithDc.difference).toBeGreaterThan(noiseWithDc.bound);
    // The signal's harmonics are of orders 2, 3 and 7: the reading drops the seventh.
    const dropped = thd(readings, amplitudes.map((amplitude, index) => (index === 6 ? 0 : amplitude)));
    expect(dropped !== null && dropped.difference > dropped.bound).toBe(true);
  });
});

/** The fixed point's `ln 10`, and the bound of its error and of a product by it with a factor below `2^10`, in units of `2^-PRECISION`. */
const LN_10 = ln(10);
/**
 * The error of each test's reference, in units of `2^-PRECISION`: the logarithm's own
 * ({@link LN_ERROR}), {@link LN_10}'s times a factor below `2^10` (the exponent of `**`; the
 * `log10` test divides by it a logarithm below `2^10` times it, so within the same), and one
 * truncation, the shift of the product or the quotient; one more to spare.
 */
const REFERENCE = (2n ** 10n + 1n) * LN_ERROR + 2n;

/** `credit`, a multiple of `2^-55` (a quarter of `u`), as that multiple: exact, read from the constant the comparisons use. */
function quarters(credit: number): bigint {
  const count = credit * 2 ** 55;
  if (!Number.isInteger(count)) {
    throw new RangeError(`a credit of ${String(credit)} is not a whole number of quarters of u`);
  }
  return BigInt(count);
}

/** The calls `spy` saw, each its arguments and its result. */
function callsOf(spy: { mock: { calls: number[][]; results: { type: string; value: unknown }[] } }): [readonly number[], number][] {
  return spy.mock.calls.map((args, index) => {
    const result = spy.mock.results[index];
    if (result?.type !== "return" || typeof result.value !== "number") {
      throw new Error(`call ${String(index)} returned no number`);
    }
    return [args, result.value];
  });
}

describe("the platform's functions, measured at every input the comparisons reach", () => {
  test("holds the exact reference to ln 2, ln 3 and ln 10's digits, within its stated error", () => {
    // 8 · TERMS · 1077 below 2^20, the error the module states.
    expect(8n * BigInt(TERMS) * 1077n).toBeLessThan(LN_ERROR);
    // Each logarithm's first 60 decimal digits, truncated: `D = ⌊ln x · 10^60⌋`.
    const digits: [number, bigint][] = [
      [2, 693_147_180_559_945_309_417_232_121_458_176_568_075_500_134_360_255_254_120_680n],
      [3, 1_098_612_288_668_109_691_395_245_236_922_525_704_647_490_557_822_749_451_734_694n],
      [10, 2_302_585_092_994_045_684_017_991_454_684_364_207_601_101_488_628_772_976_033_327n],
    ];
    const ten = 10n ** 60n;
    expect(
      digits.filter(([x, truncated]) => {
        // ln x · 10^60 · 2^P lies in [D, D + 1] · 2^P: the reference, scaled by 10^60, within LN_ERROR · 10^60 of it.
        const scaled = ln(x) * ten;
        const low = truncated << PRECISION;
        const high = (truncated + 1n) << PRECISION;
        return scaled + LN_ERROR * ten < low || scaled - LN_ERROR * ten > high;
      }),
    ).toStrictEqual([]);
  });

  test("measures Math.log10 within its credit at every input the measurements give it", () => {
    const spy = vi.spyOn(Math, "log10");
    try {
      for (const signal of SIGNALS) {
        measure(samplesOf(signal), RATE, FUNDAMENTAL);
      }
      const calls = callsOf(spy);
      // THD+N, SFDR, THD and SNR for each signal: the positive control that the spy saw them.
      expect(calls).toHaveLength(4 * SIGNALS.length);
      expect(
        calls.filter(([[x = Number.NaN], y]) => {
          const reference = (ln(x) << PRECISION) / LN_10;
          // The reference's own error is under 2^-170 of a result of magnitude at least 2^-60.
          const magnitude = reference < 0n ? -reference : reference;
          const difference = fixed(y) - reference;
          const distance = difference < 0n ? -difference : difference;
          return !(magnitude > 1n << (PRECISION - 60n)) || (distance + REFERENCE) * 2n ** 55n > quarters(LOG10_CREDIT) * (magnitude - REFERENCE);
        }),
      ).toStrictEqual([]);
    } finally {
      spy.mockRestore();
    }
  });

  test("measures ** within its credit at every power the round trips take", () => {
    const levels = SIGNALS.flatMap((signal) => {
      const { measured, levels: harmonic } = readingsOf(signal);
      return [measured.thdPlusN, harmonic.thd ?? Number.NaN, harmonic.snr];
    });
    expect(levels.filter((level) => !Number.isFinite(level) || !(Math.abs(level / 10) < 2 ** 10))).toStrictEqual([]);
    expect(
      levels.filter((level) => {
        const exponent = level / 10;
        const power = 10 ** exponent;
        // ln(power) - exponent · ln 10: the relative error's logarithm, `e^δ - 1` within
        // `|δ| (1 + |δ|)`, the reference's own error within REFERENCE units.
        const delta = ln(power) - ((fixed(exponent) * LN_10) >> PRECISION);
        const distance = delta < 0n ? -delta : delta;
        // |δ| below 2^-40, so `|δ| (1 + |δ|)` within the credit when `(|δ| + error) (1 + 2^-40)` is.
        const credit = quarters(POW_CREDIT) << (PRECISION - 55n);
        return !(distance < 1n << (PRECISION - 40n)) || ((distance + REFERENCE) * (2n ** 40n + 1n)) >> 40n > credit;
      }),
    ).toStrictEqual([]);
  });

  test("measures Math.hypot within its derived credit at every amplitude the transform reads", () => {
    // The amplitudes the comparisons use, read with no spy, the same values the spy then sees.
    const unspied = SIGNALS.map((signal) => readingsOf(signal).amplitudes);
    const spy = vi.spyOn(Math, "hypot");
    try {
      expect(SIGNALS.map((signal) => readingsOf(signal).amplitudes)).toStrictEqual(unspied);
      const calls = callsOf(spy);
      // One amplitude per harmonic and signal: the positive control.
      expect(calls).toHaveLength(HIGHEST * SIGNALS.length);
      expect(
        calls.filter(([[first = Number.NaN, second = Number.NaN], y]) => {
          // y² against (a² + b²)(1 ± c)², c the credit in quarters of u over 2^55, exactly over a common exponent.
          const [ma, ea] = dyadic(first);
          const [mb, eb] = dyadic(second);
          const [my, ey] = dyadic(y);
          const low = [2n * ea, 2n * eb, 2n * ey].reduce((least, exponent) => (exponent < least ? exponent : least));
          const sum = ((ma * ma) << (2n * ea - low)) + ((mb * mb) << (2n * eb - low));
          const square = (my * my) << (2n * ey - low);
          const scale = 2n ** 55n;
          const credit = quarters(HYPOT_CREDIT);
          return !(sum > 0n) || square * scale * scale < sum * (scale - credit) ** 2n || square * scale * scale > sum * (scale + credit) ** 2n;
        }),
      ).toStrictEqual([]);
    } finally {
      spy.mockRestore();
    }
  });
});
