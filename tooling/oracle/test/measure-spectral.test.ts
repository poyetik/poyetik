// The levels of `measure` checked by another algorithm: projections read from a discrete
// Fourier transform at coherent sampling, where the fit's least squares and the transform's
// bins agree exactly (`spec/measurements.md`, "Independence of the checks").
import { describe, expect, test } from "vitest";
import { HARMONICS, measure, type Harmonics, MeasureError } from "../src/measure.ts";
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

/** What the transform reads of `samples`: the amplitude at a bin, the DC, the mean square, and the sum of magnitudes the error bounds scale with. */
interface Spectral {
  /** The amplitude of the component at `bin`: `2|X[bin]|/N`. */
  readonly amplitude: (bin: number) => number;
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
    dc: component(0)[0] / FRAMES,
    meanSquare: squares.value() / FRAMES,
    magnitudes: magnitudes.value(),
  };
}

/**
 * The error bounds of {@link spectral}, absolute:
 * - an amplitude: each product `x·cos θ` errs by `|x|` times the angle's error (`2π·u` for its
 *   roundings, `|fl(2π) − 2π|`) and the cosine's and the product's (`u` each); the compensated sum
 *   adds `2u` of its value and `N²u²` of the magnitudes; both components so, then `2/N`, `hypot`
 *   and the product (`3u` of the amplitude);
 * - the DC: the same sum with no angle (`cos 0 = 1` exactly);
 * - the mean square: each square `u`, the sum `2u` and `N²u²`, the division exact (N a power of two).
 */
function spectralErrors(read: Spectral, amplitude: number): { amplitude: number; dc: number; meanSquare: number } {
  const perTerm = 2 * Math.PI * UNIT + TAU_ERROR + 2 * UNIT;
  const summed = 2 * UNIT + FRAMES * FRAMES * UNIT * UNIT;
  const component = read.magnitudes * (perTerm + summed);
  return {
    amplitude: ((2 * Math.SQRT2) / FRAMES) * component + 3 * UNIT * amplitude,
    dc: (read.magnitudes * summed) / FRAMES,
    meanSquare: (UNIT + summed) * read.meanSquare,
  };
}

/** The power of a level in decibels: `10^(dB/10)`, and the relative error of that round trip through `log10` and `10**` (each within a few ulps, times the exponent's magnitude). */
function fromDecibels(level: number): [power: number, error: number] {
  return [10 ** (level / 10), (Math.abs(level / 10) * Math.LN10 + 8) * UNIT * 2];
}

/** The signals checked: a pure tone, DC and harmonics, and tones in noise loud and quiet. */
const SIGNALS: readonly Signal[] = [
  { name: "a pure tone", dc: 0, tones: [[1, 0.8, 0.7]], noise: 0, seed: 1n },
  { name: "a tone with DC and harmonics", dc: 0.01, tones: [[1, 0.5, 0.3], [2, 1e-3, 1.1], [3, 3e-4, -0.4], [7, 2e-5, 2]], noise: 0, seed: 1n },
  { name: "a tone in noise", dc: -0.02, tones: [[1, 0.6, -1.2], [3, 5e-4, 0.5]], noise: 1e-3, seed: 0x5eedn },
  { name: "a quiet tone in loud noise", dc: 0, tones: [[1, 0.05, 0.9]], noise: 0.02, seed: 42n },
];

describe("an independent algorithm", () => {
  test("fits the harmonics to the order the measurements ship", () => {
    expect(HIGHEST).toBe(HARMONICS);
  });

  test.each(SIGNALS.map((signal) => [signal.name, signal] as const))("reads %s's levels as the transform does", (_name, signal) => {
    const samples = samplesOf(signal);
    const measured = measure(samples, RATE, FUNDAMENTAL);
    const read = spectral(samples);
    const amplitudes = Array.from({ length: HIGHEST }, (_empty, index) => read.amplitude((index + 1) * BIN));
    const fundamental = amplitudes[0] ?? 0;
    const errors = spectralErrors(read, fundamental);

    // The fundamental's amplitude: the fit within its floor, the transform within its bound.
    const floor = measured.sine.floor;
    expect(Math.abs(measured.fundamental - fundamental)).toBeLessThanOrEqual(floor + errors.amplitude);
    // Tight enough to bite: the bound is below 10^-10 of the amplitude.
    expect(floor + errors.amplitude).toBeLessThan(1e-10 * fundamental);

    // THD+N: the sine fit's residual power against the mean square less the DC's and the
    // fundamental's. The fit's residual root mean square is within its floor, so its power within
    // `2·r·floor + floor²`; the transform's sum of its terms' errors; both through the round trips.
    const fundamentalPower = (fundamental * fundamental) / 2;
    const residual = read.meanSquare - read.dc * read.dc - fundamentalPower;
    const [ratio, roundTrip] = fromDecibels(measured.thdPlusN);
    const fitted = ((measured.fundamental * measured.fundamental) / 2) * ratio;
    const rms = Math.sqrt(Math.max(fitted, residual, 0));
    const fitError = 2 * rms * floor + floor * floor + fitted * (roundTrip + 6 * UNIT) + measured.fundamental * floor * ratio;
    const spectralError = errors.meanSquare + 2 * Math.abs(read.dc) * errors.dc + errors.dc ** 2 + fundamental * errors.amplitude + errors.amplitude ** 2 + 4 * UNIT * read.meanSquare;
    expect(Math.abs(fitted - residual)).toBeLessThanOrEqual(fitError + spectralError);

    // THD and SNR of the harmonic fit: its harmonics' powers and its residual, read at the
    // harmonics' bins, each power within its share of the bounds above, compared as ratios.
    const harmonics = measured.harmonics;
    if (harmonics instanceof MeasureError) {
      throw harmonics;
    }
    const levels: Harmonics = harmonics;
    const harmonicFloor = levels.quality.floor;
    const powers = amplitudes.map((amplitude) => (amplitude * amplitude) / 2);
    const harmonicPower = powers.slice(1).reduce((total, power) => total + power, 0);
    const harmonicError = amplitudes.slice(1).reduce((total, amplitude) => total + 2 * amplitude * (harmonicFloor + errors.amplitude) + (harmonicFloor + errors.amplitude) ** 2, 0);
    const fundamentalError = 2 * fundamental * (harmonicFloor + errors.amplitude) + (harmonicFloor + errors.amplitude) ** 2;
    if (levels.thd !== null && harmonicPower > 0) {
      const [thd, thdRoundTrip] = fromDecibels(levels.thd);
      const expected = harmonicPower / fundamentalPower;
      const relative = harmonicError / harmonicPower + fundamentalError / fundamentalPower + thdRoundTrip + 8 * UNIT;
      expect(Math.abs(thd - expected)).toBeLessThanOrEqual(relative * expected);
    }
    const allHarmonics = powers.reduce((total, power) => total + power, 0);
    const harmonicResidual = read.meanSquare - read.dc * read.dc - allHarmonics;
    const [snr, snrRoundTrip] = fromDecibels(levels.snr);
    const fittedResidual = fundamentalPower / snr;
    const residualError =
      2 * Math.sqrt(Math.max(fittedResidual, harmonicResidual, 0)) * harmonicFloor + harmonicFloor ** 2 + errors.meanSquare + 2 * Math.abs(read.dc) * errors.dc + harmonicError + fundamentalError + 4 * UNIT * read.meanSquare;
    expect(Math.abs(fittedResidual - harmonicResidual)).toBeLessThanOrEqual(residualError + fittedResidual * (snrRoundTrip + fundamentalError / fundamentalPower + 8 * UNIT));
  });

  test("bites: a residual that kept the DC, or dropped a harmonic, lies outside the bounds", () => {
    // The control: the same comparisons against a transform reading that forgets the DC (THD+N),
    // or a harmonic (THD), are refused; the bounds are far tighter than either difference.
    const signal = SIGNALS[1];
    if (signal === undefined) {
      throw new Error("the signal with DC and harmonics");
    }
    const samples = samplesOf(signal);
    const measured = measure(samples, RATE, FUNDAMENTAL);
    const read = spectral(samples);
    const fundamental = read.amplitude(BIN);
    const fundamentalPower = (fundamental * fundamental) / 2;
    const [ratio] = fromDecibels(measured.thdPlusN);
    const fitted = ((measured.fundamental * measured.fundamental) / 2) * ratio;
    const withDc = read.meanSquare - fundamentalPower;
    expect(Math.abs(fitted - withDc)).toBeGreaterThan(1e6 * measured.sine.floor * Math.sqrt(fitted));
    const harmonics = measured.harmonics;
    if (harmonics instanceof MeasureError || harmonics.thd === null) {
      throw new Error("the harmonic fit's levels");
    }
    const [thd] = fromDecibels(harmonics.thd);
    const dropped = (read.amplitude(2 * BIN) ** 2 / 2 + read.amplitude(3 * BIN) ** 2 / 2) / fundamentalPower;
    expect(Math.abs(thd - dropped) / thd).toBeGreaterThan(1e-6);
  });
});
