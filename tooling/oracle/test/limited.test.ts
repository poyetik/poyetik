import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import { RENDER_FORMATS, type RenderFormat } from "../src/format.ts";
import type { ProtectedOutput } from "../src/inputs.ts";
import {
  aboveCeiling,
  afterStages,
  ceiling,
  heldExcessOf,
  heldIsZero,
  largestEstimateError,
  lowestCeiling,
  BS1770,
  CEILING_DBTP,
  interpolatorOf,
  needMargin,
  peakCeiling,
  RELEASE_MS,
  responseError,
  SCAN,
  allowance,
  besselI0,
  controlError,
  delayOf,
  estimateError,
  fastKeep,
  fastRelease,
  framesOf,
  holdLimited,
  judgeLimited,
  kaiser,
  latency,
  limitedError,
  keep,
  limitedPlan,
  LANES,
  range,
  reductionRoundings,
  releaseRemainder,
  released,
  riseFrames,
  riseShare,
  slowFallKeep,
  slowKeep,
  slowStall,
  spread,
  towardZero32,
  TREE_LEVELS,
  phaseResponse,
  underRead,
  type Detector,
  type Interpolator,
  type LimitedPlan,
} from "../src/limited.ts";
import { MAX_FRAMES, measure, sineBounds } from "../src/measure.ts";
import { cablesOf, ideal, type Sine } from "../src/signal.ts";
import { limit } from "./limiter-model.ts";
import { LOOKAHEADS } from "../src/settling.ts";
import { inCheckout } from "@poyetik/config/checkout";
import { testMatrix } from "@poyetik/config/matrix";

/** The protected output of the oracle's cases: the standard detector, 1.5 ms. */
const OUTPUT = { mode: "protected", lookahead: 1.5, detector: "standard" } as const;

/** 10^(-1/20): the default ceiling as an amplitude, computed apart. */
const CEILING = 0.891_250_938_133_745_6;

/** The largest binary32 at or below 10^(-1/20), computed apart: the ceiling of a render given in binary32. */
const CEILING32 = 0.891_250_908_374_786_4;

/**
 * Frames of every rendered sine: many periods to measure past the latency and the two
 * windows. What the judge decides does not depend on it, the floor of its measurements
 * included, while their cost grows with it, many times over under Stryker's
 * instrumentation, whose initial run times every test.
 */
const FRAMES = 2048;

/** The problems of a verdict, one per line; empty when it passed. */
function problemsOf(verdict: ReturnType<typeof holdLimited>): string {
  return "problems" in verdict ? verdict.problems.join("\n") : "";
}

/** `frames` frames at 48 kHz of `frequency` hertz: `silence` frames of silence, then `amplitude · sin(2π f n / rate)`, plus `wobble(n)`. */
function render(frames: number, amplitude: number, silence = 78, wobble: (frame: number) => number = () => 0, frequency = 1000): number[] {
  return Array.from({ length: frames }, (_value, frame) => (frame < silence ? 0 : amplitude * Math.sin((2 * Math.PI * frequency * frame) / 48_000) + wobble(frame)));
}

describe("the standard detector's under-read", () => {
  test("holds the standard's table and the facts derived from it", () => {
    expect(BS1770).toHaveLength(12);
    expect(BS1770[5]).toStrictEqual([0.1373291015625, 0.465087890625, 0.77978515625, 0.97216796875]);
    expect(CEILING_DBTP).toBe(-1);
    expect(SCAN).toBe(4000);
  });

  test.each([
    // Computed apart (the same scan, written in Python): R lowered by its scan error, and G.
    [0.1, 0.999153265747489, 1.022160300599261],
    [0.3, 0.9823070689777499, 1],
    [0.45, 0.7780685528902791, 1],
    // Where the interval's own samples decide, every sign of the candidates matters.
    [0.49, 0.183082949592645, 1],
    // Where the interval's later end decides.
    [0.1892, 0.978_492_891_919_088, 1.002_970_559_938_670_2],
    [1000 / 48_000, 0.9996831277349645, 1.0010159769025224],
  ])("reads a sine at %f of the rate low by its computed worst case", (share, low, high) => {
    const read = underRead(2 * Math.PI * share, interpolatorOf("standard"));
    expect(read.low).toBeCloseTo(low, 9);
    expect(read.high).toBeCloseTo(high, 9);
  });

  test("gives the range of a limited sine from its under-read", () => {
    const omega = (2 * Math.PI * 1000) / 48_000;
    expect(range(underRead(omega, interpolatorOf("standard")), 1).lowest).toBeCloseTo(CEILING / 1.0010159769025224, 9);
    expect(range(underRead(omega, interpolatorOf("standard")), -1).highest).toBeCloseTo(CEILING / 0.9996831277349645, 9);
  });

  test("counts its frames and its latency as the limiter does", () => {
    expect(framesOf(1.5, 48_000)).toBe(72);
    expect(framesOf(0.5, 8000)).toBe(4);
    expect(framesOf(1 / 96, 48_000)).toBe(1);
    expect(framesOf(0.001, 8000)).toBe(1);
    expect(latency(OUTPUT, 48_000)).toBe(78);
    expect(latency({ ...OUTPUT, detector: "precise" }, 48_000)).toBe(88);
    expect(latency({ ...OUTPUT, detector: "mastering" }, 96_000)).toBe(208);
  });
});

describe("the windowed detectors", () => {
  test.each([
    // I0 from published tables, as the nearest binary64.
    [0, 1],
    [1, 1.266_065_877_752_008_4],
    [5, 27.239_871_823_604_442],
    [10, 2815.716_628_466_254_4],
  ])("sums I0(%f) to the precision of binary64", (x, expected) => {
    expect(Math.abs(besselI0(x) - expected)).toBeLessThanOrEqual(4 * Number.EPSILON * expected);
  });

  test("delays each detector by half its taps", () => {
    expect([delayOf(interpolatorOf("standard")), delayOf(interpolatorOf("precise")), delayOf(interpolatorOf("mastering"))]).toStrictEqual([6, 16, 64]);
    expect(interpolatorOf("standard").phases).toHaveLength(4);
    expect(interpolatorOf("standard").phases[3]).toStrictEqual(BS1770.map(([, , , fourth]) => fourth));
  });

  test("windows the precise and the mastering detectors with their own Kaiser parameters", () => {
    expect(interpolatorOf("precise")).toStrictEqual(kaiser(4, 32, 2.5));
    expect(interpolatorOf("mastering")).toStrictEqual(kaiser(8, 128, 5));
    expect(interpolatorOf("standard").phases.map((phase) => phase[0])).toStrictEqual(BS1770[0]);
  });

  test.each<[string, number, number, number, number, number]>([
    // Computed apart, in 60-digit decimal arithmetic (sin and I0 by their series): phase, tap, coefficient.
    ["precise", 0, 0, -0.002_337_656_472_999_305_5, 4, 32],
    ["precise", 0, 15, 0.139_122_943_038_199_72, 4, 32],
    ["precise", 0, 16, 0.976_637_344_266_209_4, 4, 32],
    ["precise", 3, 0, -0.002_820_208_509_173_462, 4, 32],
    ["precise", 3, 31, -0.002_337_656_472_999_305_5, 4, 32],
    ["mastering", 0, 0, -0.000_035_656_639_766_639_76, 8, 128],
    ["mastering", 0, 63, 0.066_209_650_614_578_85, 8, 128],
    ["mastering", 0, 64, 0.993_619_669_188_794_9, 8, 128],
    ["mastering", 7, 0, -0.000_042_559_165_446_621_81, 8, 128],
    ["mastering", 7, 127, -0.000_035_656_639_766_639_76, 8, 128],
  ])("computes the %s interpolator's phase %i, tap %i, as its definition", (detector, phase, tap, expected, phases, taps) => {
    const interpolator = detector === "precise" ? interpolatorOf("precise") : interpolatorOf("mastering");
    expect(interpolator.phases).toHaveLength(phases);
    expect(interpolator.taps).toBe(taps);
    interpolator.phases.forEach((coefficients) => {
      expect(coefficients).toHaveLength(taps);
    });
    // Within (taps + 14) · 2^-53 of it, as the doc of `kaiser` derives.
    expect(Math.abs((interpolator.phases[phase]?.[tap] ?? 0) - expected)).toBeLessThanOrEqual((taps + 14) * 2 ** -53);
  });

  test("windows the sinc over every point, from one end to the other", () => {
    // Two phases of two taps (β 1): points at -1.5, -0.5, 0.5, 1.5 from the centre, r = ±1 at the ends.
    const ends = Math.sin(0.75 * Math.PI) / (0.75 * Math.PI);
    const inner = (Math.sin(0.25 * Math.PI) / (0.25 * Math.PI)) * besselI0(Math.sqrt(1 - 1 / 9));
    const tiny = kaiser(2, 2, 1);
    expect(tiny.taps).toBe(2);
    expect(tiny.phases[0]?.[0]).toBeCloseTo(ends / (ends + inner), 15);
    expect(tiny.phases[0]?.[1]).toBeCloseTo(inner / (ends + inner), 15);
    expect(tiny.phases[1]?.[0]).toBeCloseTo(inner / (ends + inner), 15);
  });

  test.each<[string, number, number, number]>([
    // Computed apart (the same scan, written in Python, its own Kaiser window): R lowered by its scan error, and G.
    ["precise", 0.1, 1.000_582_933_384_771_3, 1.009_938_710_539_364],
    ["precise", 0.45, 0.987_287_357_129_571_3, 1.021_096_010_289_353_4],
    ["precise", 0.49, 0.443_634_000_870_577_97, 1],
    ["precise", 997 / 44_100, 1.007_593_495_792_693_3, 1.009_020_038_294_543_8],
    ["mastering", 0.3, 0.996_594_160_400_176_9, 1.000_126_249_552_488],
    ["mastering", 0.49, 0.940_792_781_564_091, 1],
    ["mastering", 30_011 / 96_000, 0.994_776_652_325_753_6, 1],
  ])("reads a sine at %s %f of the rate low by its computed worst case", (detector, share, low, high) => {
    const read = underRead(2 * Math.PI * share, detector === "precise" ? interpolatorOf("precise") : interpolatorOf("mastering"));
    expect(read.low).toBeCloseTo(low, 9);
    expect(read.high).toBeCloseTo(high, 9);
  });
});

describe("the bounds of a limited sine", () => {
  /** The measurements of a 1 kHz sine of `amplitude` at 48 kHz, {@link FRAMES} frames. */
  const measured = (amplitude: number): ReturnType<typeof measure> => measure(Float64Array.from(render(FRAMES, amplitude, 0)), 48_000, 1000);
  /** No allowance at all. */
  const NONE = { below: 0, above: 0 };

  test("holds the fundamental to the range at its ends, within the fit's floor", () => {
    const sine = measured(0.89);
    const floor = sine.sine.floor;
    const at = (lowest: number, highest: number): boolean => !("problems" in holdLimited(sine, { lowest, highest }, NONE));
    expect(at(sine.fundamental - floor - 0.01, sine.fundamental - floor)).toBe(true);
    expect(at(sine.fundamental + floor, sine.fundamental + floor + 0.01)).toBe(true);
    expect(problemsOf(holdLimited(sine, { lowest: sine.fundamental - floor - 0.02, highest: sine.fundamental - floor - 0.01 }, NONE))).toMatch(/^fundamental 0\.8\d+, not between/);
    expect(at(sine.fundamental + floor + 0.01, sine.fundamental + floor + 0.02)).toBe(false);
  });

  test("moves each end by its side of the allowance, as the sine fit carries it", () => {
    const sine = measured(0.89);
    const carried = Math.sqrt(2 * (1 + sine.sine.conditioning)) / (1 - sine.sine.conditioning);
    const passes = (within: { lowest: number; highest: number }, allowed: { below: number; above: number }): boolean => !("problems" in holdLimited(sine, within, allowed));
    // The fundamental 0.004 below the range: an allowance below of 0.004 / carried, and the floor, reach it.
    const above = { lowest: sine.fundamental + 0.004, highest: sine.fundamental + 0.01 };
    expect(passes(above, { below: (0.004 * 1.001) / carried, above: 0 })).toBe(true);
    expect(passes(above, { below: (0.004 * 0.999) / carried, above: 0.1 })).toBe(false);
    const below = { lowest: sine.fundamental - 0.01, highest: sine.fundamental - 0.004 };
    expect(passes(below, { below: 0, above: (0.004 * 1.001) / carried })).toBe(true);
    expect(passes(below, { below: 0.1, above: (0.004 * 0.999) / carried })).toBe(false);
  });

  test("holds THD+N to the bound of the range, and refuses a range too wide to bound it", () => {
    const sine = measured(0.89);
    const within = { lowest: 0.88, highest: 0.9 };
    const allowed = { below: 1e-3, above: 2e-3 };
    expect(holdLimited(sine, within, allowed)).toStrictEqual({ fundamental: sine.fundamental, thdPlusN: sine.thdPlusN });
    // Exactly at its bound, a THD+N passes; the bound takes the larger side of the allowance.
    const bound = sineBounds((within.highest + within.lowest) / 2, limitedError(within, allowed), sine)?.thdPlusN ?? 0;
    expect(holdLimited({ ...sine, thdPlusN: bound }, within, allowed)).toStrictEqual({ fundamental: sine.fundamental, thdPlusN: bound });
    expect(holdLimited({ ...sine, thdPlusN: bound }, within, { below: 2e-3, above: 1e-3 })).toStrictEqual({ fundamental: sine.fundamental, thdPlusN: bound });
    expect(problemsOf(holdLimited({ ...sine, thdPlusN: bound + 1e-9 }, within, allowed))).toMatch(/^THD\+N /);
    const tight = { lowest: sine.fundamental, highest: sine.fundamental };
    expect(problemsOf(holdLimited({ ...sine, thdPlusN: -100 }, tight, NONE))).toMatch(/THD\+N -100 dB, above -\d+/);
    expect(problemsOf(holdLimited({ ...sine, thdPlusN: Number.NaN }, within, NONE))).toMatch(/^THD\+N NaN dB/);
    expect(problemsOf(holdLimited(sine, { lowest: 0, highest: 50 }, NONE))).toBe("its range leaves the fundamental no margin to be measured");
  });

  test("allows each sample half the range and the larger side of its allowance", () => {
    expect(limitedError({ lowest: 0.5, highest: 0.75 }, { below: 1e-6, above: 3e-6 })).toBe(0.125 + 3e-6);
    expect(limitedError({ lowest: 0.5, highest: 0.75 }, { below: 3e-6, above: 1e-6 })).toBe(0.125 + 3e-6);
  });
});

describe("the allowance of each render format", () => {
  const within = { lowest: 0.5, highest: 0.75 };

  test.each<[RenderFormat, number, number]>([
    // Computed apart (Python, exact powers of two and 80-digit decimals, from the list of
    // rounding steps: the input sine in the computing precision, the margin below only,
    // the ceiling rounded toward zero in the format given, the gain rounded toward zero (never
    // above) and its product in the computing precision, the delivery, the flush), never from
    // `allowance`.
    ["binary64", 8.011_169_034_021_527_33e-9, 2.011_168_895_243_649e-9],
    ["binary64-as-binary32", 1.123_192_972_799_328_15e-7, 4.671_465_247_678_662e-8],
    ["binary32", 7.980_055_424_797_564_03e-7, 6.429_939_306_800_577e-7],
  ])("counts each term of %s", (format, below, above) => {
    const allowed = allowance(within, { amplitude: -2 }, 1e-9, 3e-9, 4000, format);
    expect(allowed.below / below).toBeCloseTo(1, 12);
    expect(allowed.above / above).toBeCloseTo(1, 12);
    // Silence through no limiter: the flush alone.
    const flushed = format === "binary64" ? 2 ** -1022 : 2 ** -126;
    expect(allowance({ lowest: 0, highest: 0 }, { amplitude: 0 }, 0, 0, 4000, format)).toStrictEqual({ below: flushed, above: flushed });
  });

  test("adds the engine's margin to every need: 64 units of 2^-53 per frame of the case's lookahead, its maximum too", () => {
    // Written apart: 1.5 ms at 48 kHz is 72 frames, 5 ms at 384 kHz 1,920, 0.5 ms at 8 kHz 4;
    // 64 × 2^-53 is 2^-47.
    expect(needMargin(OUTPUT, 48_000)).toBe(72 * 2 ** -47);
    expect(needMargin({ ...OUTPUT, lookahead: 5 }, 384_000)).toBe(1920 * 2 ** -47);
    expect(needMargin({ ...OUTPUT, lookahead: 0.5 }, 8000)).toBe(4 * 2 ** -47);
    // A lookahead of a fraction of a frame is one frame, as the engine counts it.
    expect(needMargin({ ...OUTPUT, lookahead: 0.5 }, 1000)).toBe(2 ** -47);
  });

  test("counts the roundings of a term of the engine's estimate in the reduction order", () => {
    // Decision 28: 16 lanes and a tree of 4 levels; a term's product, the additions of its
    // lane and the tree. Written apart: 12 taps, 1 + 0 + 4; 32, 1 + 1 + 4; 128, 1 + 7 + 4.
    expect([LANES, TREE_LEVELS]).toStrictEqual([16, 4]);
    expect([reductionRoundings(12), reductionRoundings(16), reductionRoundings(17), reductionRoundings(32), reductionRoundings(128)]).toStrictEqual([5, 5, 6, 6, 12]);
  });

  test("measures how far a phase's coefficients can move an estimate", () => {
    const spreading = BS1770.reduce((sum, row) => sum + Math.abs(row[0]), 0);
    expect(spread(interpolatorOf("standard"))).toBeCloseTo(2.0228, 4);
    expect(spread(interpolatorOf("standard"))).toBeGreaterThanOrEqual(spreading);
    expect(spread({ exact: false, taps: 2, phases: [[0.25, 0.25]] })).toBe(1);
  });

  test("errs on the estimate by each flushed product and sum, and by coefficients that are not binary32 values", () => {
    // Silence: only the flush of the 2·T products and sums below the normal range, the
    // smallest normal number of the computing precision each.
    expect(estimateError(interpolatorOf("standard"), { amplitude: 0 }, 4000, "binary32")).toBe(24 * 2 ** -126);
    expect(estimateError(interpolatorOf("standard"), { amplitude: 0 }, 4000, "binary64-as-binary32")).toBe(24 * 2 ** -1022);
    expect(estimateError(interpolatorOf("standard"), { amplitude: 0 }, 4000, "binary64")).toBe(24 * 2 ** -1022);
    // One coefficient of one phase that is not a binary32 value is enough for the
    // coefficients' rounding, 2^-24·H·A (H = 1 for both interpolators), in binary32 only.
    const exact = { exact: false, taps: 2, phases: [[0.5, 0.5], [0.5, 0.25]] };
    const mixed = { exact: false, taps: 2, phases: [[0.5, 0.5], [0.5, 0.1]] };
    expect(estimateError(mixed, { amplitude: 1 }, 4000, "binary32") - estimateError(exact, { amplitude: 1 }, 4000, "binary32")).toBe(2 ** -24);
    expect(estimateError(mixed, { amplitude: 1 }, 4000, "binary64")).toBe(estimateError(exact, { amplitude: 1 }, 4000, "binary64"));
    // A table of exact coefficients carries no coefficient error: 2·T·(T + 14)·u·A less, at
    // two taps and A = 2, 2·2·16·2^-53·2, in every format.
    for (const format of RENDER_FORMATS) {
      expect(estimateError(exact, { amplitude: 2 }, 4000, format) - estimateError({ ...exact, exact: true }, { amplitude: 2 }, 4000, format)).toBe(128 * 2 ** -53);
    }
  });

  test.each<[string, number, number, number, readonly [number, number, number]]>([
    // Computed apart (Python, exact powers of two and 80-digit decimals, each interpolator
    // from its definition, from the list of the engine's rounding steps per format: the
    // estimate in the computing precision in decision 28's order, a windowed interpolator's
    // coefficients rounded to binary32 in a binary32 render, ρ = (43L + 3)u, the slow
    // stage; the oracle's response, its angles, `G`'s root and `R`'s scan, and a computed
    // interpolator's coefficients, BS.1770's table carrying none), 4,000 frames: binary64,
    // binary64 given as binary32, binary32.
    ["standard", 48_000, 1, 72, [1.414_626_216_628_638_3e-11, 1.414_626_216_628_638_3e-11, 1.488_376_469_069_202_7e-6]],
    ["precise", 44_100, 2, 66, [3.542_305_774_818_314e-11, 3.542_305_774_818_314e-11, 4.587_707_955_720_23e-6]],
    ["mastering", 96_000, 1, 144, [2.925_685_481_019_589e-11, 2.925_685_481_019_589e-11, 4.291_875_622_746_005e-6]],
  ])("pins the need's error through the %s detector at %i Hz per format", (detector, rate, amplitude, lookahead, expected) => {
    const interpolator = detector === "standard" ? interpolatorOf("standard") : detector === "precise" ? interpolatorOf("precise") : interpolatorOf("mastering");
    RENDER_FORMATS.forEach((format, index) => {
      // The literals predate the release's remainder t = (43L + 3)u (catch-up run 10, C02),
      // and Math.hypot's credit of 3.25u, 3u when they were computed (#24 step 291): its 0.25u
      // of the response, a unit of spread, scaled by the amplitude over the ceiling. Both
      // written apart here and taken off.
      const hypot = (0.25 * 2 ** -53 * spread(interpolator) * amplitude) / CEILING;
      expect((controlError(interpolator, { amplitude }, 4000, format, lookahead, rate) - (43 * lookahead + 3) * 2 ** -53 - hypot) / (expected[index] ?? 0)).toBeCloseTo(1, 12);
    });
  });

  test("grows the control path's rounding by 43u a frame of the window, from its shortest to its longest", () => {
    // ρ = (43L + 3)u, and the release's remainder t = ρ, at L = 1 and L = 1,920 (the longest
    // window, 5 ms at 384 kHz): the need's error differs between them by 2·43·1,919 = 165,034
    // units of 2^-53 in every format, the estimate and the slow stage the same at both
    // (written apart: a literal, not the oracle's expression).
    RENDER_FORMATS.forEach((format) => {
      const shortest = controlError(interpolatorOf("precise"), { amplitude: 1 }, 4000, format, 1, 384_000);
      const longest = controlError(interpolatorOf("precise"), { amplitude: 1 }, 4000, format, 1920, 384_000);
      expect((longest - shortest) / (165_034 * 2 ** -53)).toBeCloseTo(1, 6);
    });
  });
});

describe("the release from the onset", () => {
  test("keeps each stage's share a frame, moved by the engine's rounding toward its slowest return", () => {
    expect(fastRelease()).toBe(55);
    expect(keep(100, 48_000)).toBe(Math.exp(-1 / 4800));
    expect(fastKeep(48_000)).toBe(Math.exp(-1 / 2640) + 4 * 2 ** -53);
    expect(slowKeep(48_000)).toBe(Math.exp(-1 / 4800) - 4 * 2 ** -53);
    expect(slowFallKeep(48_000)).toBe(Math.exp(-1 / 4800) + 4 * 2 ** -53);
    // 2u·(τ + 1), τ = 4,800 frames: 9,602 units of 2^-53.
    expect(slowStall(48_000)).toBe(9602 * 2 ** -53);
    expect(RELEASE_MS).toBe(100);
  });

  test("needs no release when the onset needs no more than the steady sine", () => {
    expect(released(0.5, 0.5, 0.1, 48_000, 84, LOOKAHEAD, 0)).toBe(0);
    expect(released(0, 0, 0.1, 48_000, 84, LOOKAHEAD, 0)).toBe(0);
    // Even where a long settling would bring the slow stage to the onset and its error, the
    // stall's width above its room: an onset needing no more is no return to wait for.
    expect(slowFrames(0.5, 0.5, 0.1, 10_000_000, 0)).toBe(1);
    expect(released(0.5, 0.5, 0.1, 48_000, 10_000_000, LOOKAHEAD, 0)).toBe(0);
  });

  test("releases the fast stage to the steady need, with the error on both", () => {
    // To steady + ε - ρ': (1 + 0.25) over (0.5 + 0.25 - ρ').
    expect(released(1, 0.5, 0.25, 48_000, 84, LOOKAHEAD, 0)).toBe(Math.ceil(Math.log(1.25 / (0.75 - 43 * 72 * 2 ** -53)) / -Math.log(fastKeep(48_000))));
  });

  /** The lookahead of these tests: 1.5 ms at 48 kHz, 72 frames. */
  const LOOKAHEAD = 72;
  /** ρ', t and σ at 48 kHz and L, written apart: 43·L·u, (43·L + 3)·u and 2u·(4,800 + 1). */
  const [AFTER, REMAINDER, STALL] = [43 * LOOKAHEAD * 2 ** -53, (43 * LOOKAHEAD + 3) * 2 ** -53, 9602 * 2 ** -53];
  /** The slow stage's frames to fall within its room, written from the derivation apart: its excess by frame `settled - 1` over the held need, steady + D, shrunk by its slowest keep, within D_b - D + t. */
  const slowFrames = (onset: number, steady: number, error: number, settled: number, excess: number): number => {
    const above = (onset + error) * (1 - (Math.exp(-1 / 4800) - 4 * 2 ** -53) ** settled) - steady - excess;
    const room = error - AFTER - STALL - REMAINDER - excess + REMAINDER;
    return above > room ? Math.ceil(Math.log(above / room) / -Math.log(Math.exp(-1 / 4800) + 4 * 2 ** -53)) : 0;
  };
  /** The fast stage's frames, to steady + ε - ρ', written apart. */
  const fastFrames = (onset: number, steady: number, error: number): number => Math.ceil(Math.log((onset + error) / (steady + error - AFTER)) / -Math.log(Math.exp(-1 / 2640) + 4 * 2 ** -53));

  test("waits for the slow stage where the steady sine needs nothing, however small its onset", () => {
    // An onset of 1e-3 and an error of 1e-9: the slow stage, risen to about 1.7e-5 by frame 83,
    // falls to the error's room far later than the fast stage.
    const [onset, error] = [1e-3, 1e-9];
    expect(slowFrames(onset, 0, error, 84, 0)).toBeGreaterThan(fastFrames(onset, 0, error));
    expect(released(onset, 0, error, 48_000, 84, LOOKAHEAD, 0)).toBe(slowFrames(onset, 0, error, 84, 0));
  });

  test("counts the error on the onset the slow stage rises toward, to the frame", () => {
    // An onset of 0.001001120621827989 and an error of 1e-9: the slow stage decides at
    // 46,866.003 frames, rounded up to 46,867; the onset less the error would give 46,865.994,
    // 46,866: the sign of the error shows in the frame.
    const onset = 0.001001120621827989;
    expect(slowFrames(onset, 0, 1e-9, 84, 0)).toBe(46_867);
    expect(fastFrames(onset, 0, 1e-9)).toBeLessThan(46_867);
    expect(released(onset, 0, 1e-9, 48_000, 84, LOOKAHEAD, 0)).toBe(46_867);
    expect(slowFrames(onset - 2e-9, 0, 1e-9, 84, 0)).toBe(46_866);
  });

  test("refuses an error not above what the stages leave after them, its stall and the remainder, and an excess outside its range, whatever the onset", () => {
    // ρ' + σ + t at 48 kHz and 72 frames, written apart: 43·72, 9,602 and 43·72 + 3 units.
    const edge = (3096 + 9602 + 3099) * 2 ** -53;
    const refusal = (error: number, excess: number): RangeError =>
      new RangeError(`the release takes an error above ${String(edge)}, its stall and what the stages leave after them, and a held excess from 0 to ${String(error - edge)}: got ${String(error)} and ${String(excess)}`);
    for (const [onset, steady] of [[1, 0], [0.5, 0.5]] as const) {
      expect(() => released(onset, steady, edge, 48_000, 84, LOOKAHEAD, 0)).toThrow(refusal(edge, 0));
      expect(() => released(onset, steady, edge / 2, 48_000, 84, LOOKAHEAD, 0)).toThrow(refusal(edge / 2, 0));
      expect(() => released(onset, steady, Number.NaN, 48_000, 84, LOOKAHEAD, 0)).toThrow(refusal(Number.NaN, 0));
      expect(() => released(onset, steady, 1e-3, 48_000, 84, LOOKAHEAD, -1e-12)).toThrow(refusal(1e-3, -1e-12));
      expect(() => released(onset, steady, 1e-3, 48_000, 84, LOOKAHEAD, 1e-3)).toThrow(refusal(1e-3, 1e-3));
    }
    // An error an ulp above the edge, and an excess at its largest, are taken.
    const above = edge * (1 + 2 ** -52);
    expect(released(1, 0, above, 48_000, 84, LOOKAHEAD, 0)).toBe(Math.max(fastFrames(1, 0, above), slowFrames(1, 0, above, 84, 0)));
    expect(released(1, 0.5, 1e-3, 48_000, 84, LOOKAHEAD, 1e-3 - edge)).toBe(Math.max(fastFrames(1, 0.5, 1e-3), slowFrames(1, 0.5, 1e-3, 84, 1e-3 - edge)));
  });

  test("refuses an infinite error, with an infinite excess too, where the frames would be NaN", () => {
    // ρ' + σ + t at 48 kHz and 72 frames, written apart, as above.
    const edge = (3096 + 9602 + 3099) * 2 ** -53;
    const infinite = Number.POSITIVE_INFINITY;
    for (const excess of [0, infinite]) {
      expect(() => released(1, 0, infinite, 48_000, 84, LOOKAHEAD, excess)).toThrow(
        new RangeError(`the release takes an error above ${String(edge)}, its stall and what the stages leave after them, and a held excess from 0 to Infinity: got Infinity and ${String(excess)}`),
      );
    }
  });

  test("refuses a steady need that is not a finite need, rather than starting at once", () => {
    // A NaN steady need made `onset > steady` false: 0 frames, an early start with nothing
    // raised. An onset of 1 needs a release over any steady need from 0 to below 1.
    for (const steady of [Number.NaN, -1e-12, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
      expect(() => released(1, steady, 1e-3, 48_000, 84, LOOKAHEAD, 0)).toThrow(
        new RangeError(`the release takes a finite steady need of 0 or more: got ${String(steady)}`),
      );
    }
    expect(released(1, 0, 1e-3, 48_000, 84, LOOKAHEAD, 0)).toBeGreaterThan(0);
  });

  test("leaves ρ' to the Hann mean and the gain where the fast stage decides, to the frame", () => {
    // An onset of 1e-7 over a steady need of 1e-10, an error of 2e-12, one frame settled: the
    // slow stage rises to about 2e-11, below steady, and takes no frame; the fast stage's target,
    // about 1e-10, moves by ρ' by about 18 of its frames.
    const [onset, steady, error] = [1e-7, 1e-10, 2e-12];
    expect(slowFrames(onset, steady, error, 1, 0)).toBe(0);
    expect(released(onset, steady, error, 48_000, 1, LOOKAHEAD, 0)).toBe(fastFrames(onset, steady, error));
    const without = Math.ceil(Math.log((onset + error) / (steady + error + AFTER)) / -Math.log(Math.exp(-1 / 2640) + 4 * 2 ** -53));
    expect(fastFrames(onset, steady, error) - without).toBeGreaterThan(10);
  });

  test("measures the slow stage's excess above the held need, not above steady", () => {
    // An excess of 1.5·D_b above steady at frame 83, the held need at steady + D_b: the slow
    // stage decides, its excess 0.5·D_b over the held need (2.5·D_b, measured above steady plus
    // D_b's opposite, would take thousands of frames more).
    const error = 1e-9;
    const largest = error - (AFTER + STALL + REMAINDER);
    const onset = 1e-3;
    const rise = (onset + error) * (1 - (Math.exp(-1 / 4800) - 4 * 2 ** -53) ** 84);
    const steady = rise - 1.5 * largest;
    expect(slowFrames(onset, steady, error, 84, largest)).toBeGreaterThan(fastFrames(onset, steady, error));
    expect(released(onset, steady, error, 48_000, 84, LOOKAHEAD, largest)).toBe(slowFrames(onset, steady, error, 84, largest));
  });

  test("takes the held need's excess as zero only where it is provably zero, else all the need's own error", () => {
    // D_b at 48 kHz and 72 frames: the error less (3,096 + 9,602 + 3,099)·u, written apart.
    const error = 1e-9;
    const largest = error - 15_797 * 2 ** -53;
    // A steady need above zero: D_b, whatever the peak.
    expect(heldExcessOf(1e-4, 0.5, 1e-9, error, 48_000, LOOKAHEAD)).toBe(largest);
    // A steady need of zero, the peak and the error well below the ceiling: zero.
    expect(heldExcessOf(0, 0.5, 1e-9, error, 48_000, LOOKAHEAD)).toBe(0);
    // A steady need of zero but the largest error crossing the ceiling: D_b.
    const edge = ceiling() * (1 - 4 * 2 ** -53);
    expect(heldExcessOf(0, edge - 1e-12, 1e-9, error, 48_000, LOOKAHEAD)).toBe(largest);
  });

  test("takes the largest estimate error over the formats, a sum's cables counted", () => {
    const interpolator = interpolatorOf("standard");
    const one = { frequency: 1000, amplitude: 1, phase: 0 };
    const summed = { frequency: 1000, phase: 0, cables: cablesOf(4) };
    // Binary32's error is the largest; a sum of four cables is bounded as four.
    expect(largestEstimateError(interpolator, one, 4000)).toBe(estimateError(interpolator, one, 4000, "binary32"));
    expect(largestEstimateError(interpolator, one, 4000)).toBeGreaterThan(estimateError(interpolator, one, 4000, "binary64"));
    expect(largestEstimateError(interpolator, summed, 4000)).toBe(estimateError(interpolator, summed, 4000, "binary32"));
    expect(largestEstimateError(interpolator, summed, 4000)).not.toBe(estimateError(interpolator, { amplitude: 4 }, 4000, "binary32"));
  });

  test("lets the fast stage decide where the slow stage is within its room already, and only there", () => {
    // A large error: the slow stage never leaves the room, the fast stage's frames decide.
    expect(slowFrames(1, 0.5, 0.25, 84, 0)).toBe(0);
    expect(released(1, 0.5, 0.25, 48_000, 84, LOOKAHEAD, 0)).toBe(fastFrames(1, 0.5, 0.25));
    // The slow stage's excess a hair within its room needs no frame; a hair beyond, some.
    const rise = (1 - (Math.exp(-1 / 4800) - 4 * 2 ** -53) ** 84);
    const room = 1e-3 - AFTER - STALL;
    const steadyAt = (1 + 1e-3) * rise - room;
    expect(slowFrames(1, steadyAt * (1 + 1e-9), 1e-3, 84, 0)).toBe(0);
    expect(released(1, steadyAt * (1 + 1e-9), 1e-3, 48_000, 84, LOOKAHEAD, 0)).toBe(fastFrames(1, steadyAt * (1 + 1e-9), 1e-3));
    expect(slowFrames(1, steadyAt * (1 - 1e-9), 1e-3, 84, 0)).toBeGreaterThan(0);
    expect(released(1, steadyAt * (1 - 1e-9), 1e-3, 48_000, 84, LOOKAHEAD, 0)).toBe(Math.max(fastFrames(1, steadyAt * (1 - 1e-9), 1e-3), slowFrames(1, steadyAt * (1 - 1e-9), 1e-3, 84, 0)));
  });
});

describe("the release at every rate of the test matrix", () => {
  /** The rates of the test matrix. */
  const RATES = testMatrix(new URL(import.meta.url)).sampleRates;
  /**
   * At each rate, computed apart in decimal arithmetic of 60 digits and rounded once to the
   * nearest binary64: the keeps `exp(-1000/(55·rate))` (the fast release, 55 ms) and
   * `exp(-10/rate)` (the release, 100 ms); the stall `2·(rate/10 + 1)` in units of 2^-53; and
   * the frames the fast and the slow stage take from an onset of 1e-3 over a steady need of 0,
   * an error of 1e-9, 84 frames settled and a lookahead of 72 frames, rounded up (each at least
   * 0.014 of a frame from an integer, far beyond binary64's rounding of the same sums); the
   * recipe, `spec/limited-keep-vectors.json`, computes each, held below.
   */
  const AT: Readonly<Record<number, { readonly fast: number; readonly slow: number; readonly stall: number; readonly fastFrames: number; readonly slowFrames: number }>> = {
    8000: { fast: 0.997729853416463, slow: 0.9987507809245809, stall: 1602, fastFrames: 6079, slowFrames: 9209 },
    11_025: { fast: 0.9983522145852984, slow: 0.9990933817484383, stall: 2207, fastFrames: 8378, slowFrames: 12_353 },
    16_000: { fast: 0.9988642817802942, slow: 0.9993751952718163, stall: 3202, fastFrames: 12_158, slowFrames: 17_350 },
    22_050: { fast: 0.9991757676131354, slow: 0.999546588083036, stall: 4412, fastFrames: 16_756, slowFrames: 23_218 },
    44_100: { fast: 0.9995877988516744, slow: 0.9997732683378947, stall: 8822, fastFrames: 33_511, slowFrames: 43_424 },
    48_000: { fast: 0.9996212838522834, slow: 0.9997916883665486, stall: 9602, fastFrames: 36_474, slowFrames: 46_861 },
    96_000: { fast: 0.999810623994506, slow: 0.9998958387584922, stall: 19_202, fastFrames: 72_948, slowFrames: 87_120 },
    384_000: { fast: 0.9999526526360734, slow: 0.9999739586724146, stall: 76_802, fastFrames: 291_791, slowFrames: 295_616 },
  };

  /**
   * The frames of the slow stage's rise within its share at each rate,
   * `floor(ln(1 - s) / ln(k_s))`, `s = 1 - 1/c`, `c = 2 - 5/τ - 2.01·(1 - k)`, `k = e^(-1/τ)`,
   * `k_s = k - 4·2^-53`, `τ = rate/10`, computed apart in decimal arithmetic of 60 digits
   * (`spec/limited-keep-vectors.json`, its recipe).
   */
  const RISE_FRAMES: Readonly<Record<number, number>> = { 8000: 551, 11_025: 760, 16_000: 1105, 22_050: 1524, 44_100: 3053, 48_000: 3323, 96_000: 6650, 384_000: 26_613 };

  test("holds a row of values computed apart for each rate of the matrix, and no other", () => {
    expect(Object.keys(AT).map(Number)).toStrictEqual(RATES);
  });

  /** The rows of `spec/limited-keep-vectors.json`, the recipe of the values above. */
  const RECIPE: unknown = JSON.parse(readFileSync(inCheckout("spec/limited-keep-vectors.json", new URL(import.meta.url)), "utf8"));

  /** A binary64 written as its bits, `0x` and sixteen hexadecimal digits. */
  const fromBits = (written: unknown): number => {
    if (typeof written !== "string" || !/^0x[0-9a-f]{16}$/u.test(written)) {
      throw new TypeError(`not the bits of a binary64: ${JSON.stringify(written)}`);
    }
    const view = new DataView(new ArrayBuffer(8));
    view.setBigUint64(0, BigInt(written));
    return view.getFloat64(0);
  };

  test("holds the values above and the rise's frames to the recipe that computes them", () => {
    if (typeof RECIPE !== "object" || RECIPE === null || !("rates" in RECIPE) || !Array.isArray(RECIPE.rates)) {
      throw new TypeError("the recipe holds no rows");
    }
    const rows: unknown[] = RECIPE.rates;
    const read = rows.map((row) => {
      if (typeof row !== "object" || row === null || !("rate" in row) || !("fast" in row) || !("slow" in row) || !("stall" in row) || !("fast_frames" in row) || !("slow_frames" in row) || !("rise_frames" in row)) {
        throw new TypeError(`a row lacks a value: ${JSON.stringify(row)}`);
      }
      return [Number(row.rate), { fast: fromBits(row.fast), slow: fromBits(row.slow), stall: Number(row.stall), fastFrames: Number(row.fast_frames), slowFrames: Number(row.slow_frames), riseFrames: Number(row.rise_frames) }] as const;
    });
    expect(read.map(([rate]) => rate)).toStrictEqual(RATES);
    for (const [rate, values] of read) {
      const at = AT[rate];
      expect({ ...values }, `${String(rate)} Hz`).toStrictEqual({ ...at, riseFrames: RISE_FRAMES[rate] });
    }
  });

  test("lies, at its closest, 0.0057 of a frame from a whole frame for the rise, at 8 kHz, as the recipe gives it from either side", () => {
    if (typeof RECIPE !== "object" || RECIPE === null || !("rates" in RECIPE) || !Array.isArray(RECIPE.rates)) {
      throw new TypeError("the recipe holds no rows");
    }
    const rows: unknown[] = RECIPE.rates;
    const rise = rows.map((row) => {
      if (typeof row !== "object" || row === null || !("rate" in row) || !("nearest_integer" in row) || !Array.isArray(row.nearest_integer)) {
        throw new TypeError(`a row lacks its distances: ${JSON.stringify(row)}`);
      }
      const distances: unknown[] = row.nearest_integer;
      return [Number(row.rate), Number(distances[2]), distances.map(Number)] as const;
    });
    // A distance to the nearest whole frame lies within half a frame: the fractional part read
    // from one side only, as the recipe first read the rise, lies above it at five rates.
    expect(rise.filter(([, , distances]) => distances.length !== 3 || distances.some((distance) => !(distance >= 0 && distance <= 0.5))).map(([rate]) => rate)).toStrictEqual([]);
    const closest = rise.reduce((best, each) => (each[1] < best[1] ? each : best));
    expect(closest[0]).toBe(8000);
    expect(closest[1].toFixed(4)).toBe("0.0057");
  });

  /**
   * The share a stage reaches from zero in 168 frames at 8 kHz under a release of `releaseMs`,
   * `1 - (k - 4·2^-53)^168`, `k` the binary64 of `e^(-1000/(releaseMs·8000))`, as the recipe
   * computes it in decimal.
   */
  const recipeReached = (releaseMs: number): number => {
    if (typeof RECIPE !== "object" || RECIPE === null || !("shares" in RECIPE) || !Array.isArray(RECIPE.shares)) {
      throw new TypeError("the recipe holds no shares");
    }
    const rows: unknown[] = RECIPE.shares;
    const found = rows.filter((each) => typeof each === "object" && each !== null && "release_ms" in each && each.release_ms === releaseMs);
    const [row, ...others] = found;
    if (typeof row !== "object" || row === null || !("rate" in row) || !("frames" in row) || !("reached" in row) || others.length > 0) {
      throw new TypeError(`no one share of a ${String(releaseMs)} ms release: ${JSON.stringify(found)}`);
    }
    expect([row.rate, row.frames]).toStrictEqual([8000, 168]);
    return Number(row.reached);
  };

  test("refuses a recipe's binary64 written in another form", () => {
    expect(fromBits("0x3ff0000000000000")).toBe(1);
    for (const written of ["0x3FF0000000000000", "0x3ff000000000000", "3ff0000000000000", 1]) {
      expect(() => fromBits(written)).toThrow(new TypeError(`not the bits of a binary64: ${JSON.stringify(written)}`));
    }
  });

  /** Each row with its rate, the rows the test above holds to the matrix's rates. */
  const ROWS = Object.entries(AT).map(([rate, at]) => [Number(rate), at] as const);

  test.each(ROWS)("at %i Hz, keeps each stage's share a frame and stalls the slow stage as computed apart", (rate, at) => {
    // Each keep lies in [0.5, 1), where 4·2^-53 is four ulps: the shifts are exact.
    expect(fastKeep(rate)).toBe(at.fast + 4 * 2 ** -53);
    expect(slowKeep(rate)).toBe(at.slow - 4 * 2 ** -53);
    expect(slowFallKeep(rate)).toBe(at.slow + 4 * 2 ** -53);
    expect(slowStall(rate)).toBe(at.stall * 2 ** -53);
  });

  /** The share the slow stage's rise is derived within, `1 - 1/c`, `c = 2 - 5/τ - 2.01·(1 - k)`, `k = e^(-1/τ)`, for a release of `tau` frames: computed here from that formula, apart from the oracle. */
  const derivedShare = (tau: number): number => 1 - 1 / (2 - 5 / tau - 2.01 * (1 - Math.exp(-1 / tau)));

  /** The share of the need a stage of keep `kept` reaches from zero in `frames` frames, `1 - kept^frames`. */
  const reachedBy = (kept: number, frames: number): number => 1 - kept ** frames;

  /**
   * How far {@link reachedBy} may lie from the recipe's decimal value of the same share, in its
   * steps: the power `k^168`, a value p below 1, which V8 does not document as correctly
   * rounded, taken as within two units of 2^-53 of the exact power (an estimate this test
   * holds only up to the allowance's spare unit: a power error beyond about three units fails
   * it); `1 - p`, rounded once, 2^-54; and the recipe's decimal read as a binary64 (`Number`),
   * 2^-54 at most for a share below 1. Three units of 2^-53 in all, compared at four; the last
   * two steps are counted from above (at 100 ms, `1 - p` is exact by Sterbenz, p in [1/2, 1)).
   */
  const REACH_ERROR = 4 * 2 ** -53;

  test("rises within the slow stage's derived share at every rate, detector and lookahead the plans take", () => {
    // The slow stage reaches at most 1 - k_s^T1 of the onset's need by T1 = T + L (taps 12,
    // 32 and 128; L the lookahead's frames, halves up, at least one). Its rise is derived
    // (slowKeep) while it stays within 1 - 1/c of the need, c = 2 - 5/τ - 2.01·(1 - k), τ the
    // release's frames and k its keep: computed here from that formula, apart from the oracle.
    // The control: the largest share is 8 kHz, mastering, 5 ms, 1 - (k_s)^168, as the recipe
    // computes it (spec/limited-keep-vectors.json).
    let largest = 0;
    for (const rate of RATES) {
      const share = derivedShare(rate / 10);
      for (const taps of [12, 32, 128]) {
        for (const lookahead of LOOKAHEADS) {
          const reached = reachedBy(slowKeep(rate), taps + Math.max(1, Math.floor((lookahead * rate) / 1000 + 0.5)));
          expect(reached, `${String(rate)} Hz, ${String(taps)} taps, ${String(lookahead)} ms`).toBeLessThanOrEqual(share);
          largest = Math.max(largest, reached);
        }
      }
    }
    expect(Math.abs(largest - recipeReached(RELEASE_MS))).toBeLessThanOrEqual(REACH_ERROR);
  });

  /**
   * `x`, a finite binary64 of 0 or more, as an exact integer count of 2^-1074, -0 counted as 0.
   * @throws {RangeError} When `x` is negative, not finite or not a number, whose sign or
   * exponent bits the count would read as its own.
   */
  const exact = (x: number): bigint => {
    if (!(x >= 0 && Number.isFinite(x))) {
      throw new RangeError(`not a finite binary64 of 0 or more: ${String(x)}`);
    }
    // -0 passes the guard above, and its sign bit would read as the exponent's.
    if (x === 0) {
      return 0n;
    }
    const bits = new DataView(new ArrayBuffer(8));
    bits.setFloat64(0, x);
    const raw = bits.getBigUint64(0);
    const exponent = Number(raw >> 52n);
    const mantissa = raw & ((1n << 52n) - 1n);
    return exponent === 0 ? mantissa : (mantissa | (1n << 52n)) << BigInt(exponent - 1);
  };

  test("counts binary64 values exactly in units of 2^-1074", () => {
    for (const refused of [-(2 ** -1074), -1, Number.NaN, Number.POSITIVE_INFINITY]) {
      expect(() => exact(refused)).toThrow(new RangeError(`not a finite binary64 of 0 or more: ${String(refused)}`));
    }
    expect(exact(0)).toBe(0n);
    expect(exact(-0)).toBe(0n);
    expect(exact(2 ** -1074)).toBe(1n);
    expect(exact(2 ** -1022)).toBe(1n << 52n);
    expect(exact(1)).toBe(1n << 1074n);
    expect(exact(0.75)).toBe(3n << 1072n);
  });

  /**
   * The engine's approach in its strict build, planted in binary64: `step = 1 - k` (exact,
   * Sterbenz), the gap `h - s` and its product by the step each rounded to the nearest, and
   * the sum with the stage rounded to the nearest (`slowKeep`'s derivation).
   */
  const approached = (stage: number, need: number, kept: number): number => stage + (1 - kept) * (need - stage);

  /**
   * Whether the gap to `need` after one step from `stage` at the engine's keep `kept` is at
   * least `bound` times the gap before, compared exactly.
   */
  const shrinksWithin = (stage: number, need: number, kept: number, bound: number): boolean =>
    (exact(need) - exact(approached(stage, need, kept))) * (1n << 1074n) >= exact(bound) * (exact(need) - exact(stage));

  /** Whether `stage` is at most `share` of `need`, compared exactly (the product is not rounded). */
  const withinShare = (stage: number, need: number, share: number): boolean => exact(stage) * (1n << 1074n) <= exact(share) * exact(need);

  /**
   * `stage`, or the largest binary64 below it that is within `share` of `need`: the grid's
   * products and quotients round, and a rounding up can leave a stage a unit above the share.
   * @throws {RangeError} When two units down do not bring it within: the cap, so that a stage
   * the code under test corrupts (not a number, or far above) fails at once rather than walk
   * the binary64 grid down.
   */
  const intoShare = (stage: number, need: number, share: number): number => {
    const view = new DataView(new ArrayBuffer(8));
    view.setFloat64(0, stage);
    for (let step = 0; step <= 2; step++) {
      if (withinShare(view.getFloat64(0), need, share)) {
        return view.getFloat64(0);
      }
      view.setBigUint64(0, view.getBigUint64(0) - 1n);
    }
    throw new RangeError(`two units below ${String(stage)} are not within ${String(share)} of ${String(need)}`);
  };

  test("takes a stage at most two units above its share into it, and refuses one three units above or not a number", () => {
    /** `value` moved up by `units` units in the last place of binary64, through its bits. */
    const above = (value: number, units: bigint): number => {
      const view = new DataView(new ArrayBuffer(8));
      view.setFloat64(0, value);
      view.setBigUint64(0, view.getBigUint64(0) + units);
      return view.getFloat64(0);
    };
    // A share of a half of a need of 1: the stage 0.5 is within, each unit above it is not.
    expect(intoShare(0.5, 1, 0.5)).toBe(0.5);
    expect(intoShare(above(0.5, 1n), 1, 0.5)).toBe(0.5);
    expect(intoShare(above(0.5, 2n), 1, 0.5)).toBe(0.5);
    expect(() => intoShare(above(0.5, 3n), 1, 0.5)).toThrow(new RangeError(`two units below ${String(above(0.5, 3n))} are not within 0.5 of 1`));
    expect(() => intoShare(Number.NaN, 1, 0.5)).toThrow(new RangeError("not a finite binary64 of 0 or more: NaN"));
  });

  test.each(ROWS)("at %i Hz, the engine's approach planted in binary64 shrinks the gap by at least the slow keep while the stage is within its share", (rate) => {
    // The engine's keep and the oracle's are binary64 values of [1/2, 1), multiples of 2^-53,
    // within 2u + 5u/τ < 3u of each other (fastKeep's derivation, τ ≥ 800): the engine's is
    // one of the oracle's keep and its two neighbors on each side. Each is planted, at needs
    // in three binades, at stages from 0 to the share in 4,096 steps and at the share itself,
    // each the largest binary64 at or below its point of the grid within the share.
    const share = riseShare(rate);
    const oracle = keep(RELEASE_MS, rate);
    const bound = slowKeep(rate);
    let checked = 0;
    for (const shift of [-2, -1, 0, 1, 2]) {
      const kept = oracle + shift * 2 ** -53;
      for (const need of [1, 0.75, 1.3 * 2 ** -10]) {
        const stages = [...Array.from({ length: 4097 }, (_entry, j) => (need * share * j) / 4096), need * share].map((stage) => intoShare(stage, need, share));
        // The control: the last stage is the share itself, the largest binary64 within it.
        const top = stages.at(-1) ?? 0;
        const above = new DataView(new ArrayBuffer(8));
        above.setFloat64(0, top);
        above.setBigUint64(0, above.getBigUint64(0) + 1n);
        expect(withinShare(above.getFloat64(0), need, share), `${String(rate)} Hz, need ${String(need)}: above the share`).toBe(false);
        for (const stage of stages) {
          expect(shrinksWithin(stage, need, kept, bound), `${String(rate)} Hz, keep ${String(shift)}u, need ${String(need)}, stage ${String(stage)}`).toBe(true);
          checked += 1;
        }
      }
    }
    // The control: every planted case was compared.
    expect(checked).toBe(5 * 3 * 4098);
  });

  /**
   * Whether some stage between `share` of `need` and `need` itself, on a grid closing on it by
   * halving the gap from 2^-1 to 2^-52 of it, shrinks the gap by less than `bound` at `kept`.
   */
  const failsBeyond = (share: number, kept: number, bound: number): boolean =>
    Array.from({ length: 52 }, (_entry, halvings) => 1 - (1 - share) * 2 ** -(halvings + 1)).some((stage) => stage > share && !shrinksWithin(stage, 1, kept, bound));

  test.each(ROWS)("at %i Hz, the law refuses some stage beyond the share, so that it holds the share itself", (rate) => {
    // Near the need the sum's absolute rounding, u·s', is no longer small beside the gap: the
    // derivation's precondition fails, and the planted approach shows it.
    expect(failsBeyond(riseShare(rate), keep(RELEASE_MS, rate), slowKeep(rate))).toBe(true);
  });

  test("refuses, in the comparison the law makes, a gap that shrank by more than the slow keep", () => {
    // From a stage of 0 toward a need of 1, every step is exact: the gap after is the keep
    // itself. The oracle's keep shrinks it within the bound k - 4u; a keep 8u below it shrinks
    // it faster than the bound, which the comparison must see.
    const rate = 48_000;
    const kept = keep(RELEASE_MS, rate) - 8 * 2 ** -53;
    expect(shrinksWithin(0, 1, kept, slowKeep(rate))).toBe(false);
    expect(shrinksWithin(0, 1, keep(RELEASE_MS, rate), slowKeep(rate))).toBe(true);
  });

  test("refuses the share's precondition for a slow stage at a 10 ms release, the cheat it catches", () => {
    // At 8 kHz a 10 ms release keeps e^(-1/80) a frame: over the 168 frames of the tightest
    // case (mastering, 5 ms), 1 - (k - 4u)^168, about 1 - e^(-2.1) = 0.878 (the recipe's),
    // far above the share of the default release, about 0.498: the precondition bites
    // outside the release it was derived for.
    // The row compares each release's reach at those frames with the share derived for the
    // default release, the precondition the plans hold: the default release's within it, the
    // 10 ms release's beyond it, and beyond the 10 ms release's own share too. It does not run
    // the planted law on the 10 ms keep.
    const reached = reachedBy(keep(10, 8000) - 4 * 2 ** -53, 168);
    expect(Math.abs(reached - recipeReached(10))).toBeLessThanOrEqual(REACH_ERROR);
    expect(reached).toBeGreaterThan(derivedShare(800));
    expect(reached).toBeGreaterThan(derivedShare(80));
    expect(reachedBy(slowKeep(8000), 168)).toBeLessThanOrEqual(derivedShare(800));
    expect(derivedShare(800)).toBeCloseTo(0.498, 3);
    expect(riseShare(8000)).toBe(derivedShare(800));
  });

  test("counts the frames of the slow stage's rise within its share at every rate, as computed apart", () => {
    // floor(ln(1 - s) / ln(k_s)) with s = 1 - 1/c, c = 2 - 5/τ - 2.01·(1 - k), k = e^(-1/τ),
    // k_s = k - 4·2^-53 and τ = rate/10, computed apart in decimal arithmetic of 60 digits by
    // the recipe spec/limited-keep-vectors.json;
    // the closest to a whole frame, 8 kHz, is 0.0057 of a frame above it.
    expect(Object.keys(RISE_FRAMES).map(Number)).toStrictEqual(RATES);
    for (const rate of RATES) {
      expect(riseFrames(rate), `${String(rate)} Hz`).toBe(RISE_FRAMES[rate]);
    }
  });

  test("refuses a slow stage risen beyond its derived share", () => {
    // At its last frame and the first beyond, 551 and 552 frames at 8 kHz (computed apart).
    expect(released(1, 0.999, 0.01, 8000, 551, 72, 0)).toBeGreaterThan(0);
    expect(() => released(1, 0.999, 0.01, 8000, 552, 72, 0)).toThrow(new RangeError("the slow stage's rise is derived only within its share of the onset's need: 552 frames at 8000 Hz reach beyond it"));
    // 2,000 frames at 8 kHz, 2.5 time constants of the 100 ms release: 1 - e^-2.5, about 0.92
    // of the onset's need, beyond the share its rise is derived for; the plans reach 0.19.
    expect(() => released(1, 0.999, 0.01, 8000, 2000, 72, 0)).toThrow(new RangeError("the slow stage's rise is derived only within its share of the onset's need: 2000 frames at 8000 Hz reach beyond it"));
    expect(released(1, 0.999, 0.01, 8000, 168, 72, 0)).toBeGreaterThan(0);
  });

  test.each(ROWS)("at %i Hz, waits for the slow stage's return to the frame computed apart", (rate, at) => {
    // The slow stage decides at this rate: its frames, computed apart, come after the fast stage's.
    expect(at.slowFrames).toBeGreaterThan(at.fastFrames);
    expect(released(1e-3, 0, 1e-9, rate, 84, 72, 0)).toBe(at.slowFrames);
  });
});

// Each plan scans the under-read and conditions a fit: slow under Stryker's instrumentation, given its time.
test("starts after the latency at the smallest lookahead of every detector", () => {
  // The start, `max(T1, T1 - 1 + j) + L - 1` with `T1 = T - 2 + W` and `W = L + 2`, at its
  // earliest: one frame of lookahead and `j` at most 1. It is never before the latency
  // `L + T/2`; a detector of no taps meets it exactly (the control that the comparison reads
  // its edge).
  const earliest = (taps: number): number => taps - 2 + (1 + 2) - 1 + 1 + 1 - 1;
  for (const detector of ["standard", "precise", "mastering"] as const) {
    const interpolator = interpolatorOf(detector);
    expect(earliest(interpolator.taps) - (1 + delayOf(interpolator))).toBeGreaterThanOrEqual(6);
  }
  expect(earliest(0) - (1 + delayOf({ exact: false, taps: 0, phases: [] }))).toBe(0);
});

describe("the plan of a limited channel", { timeout: 60_000 }, () => {
  /** The plan of a sine at 48 kHz through the standard detector, 1.5 ms, over 4,000 frames. */
  const planOf = (frequency: number, amplitude: number, phase: number, frames = 4000, output: ProtectedOutput = OUTPUT, rate = 48_000): LimitedPlan | string =>
    limitedPlan(output, rate, frames, { frequency, amplitude, phase }, needMargin(output, rate));

  test.each<[string, number, number, number, number, number, number, number, number, ProtectedOutput]>([
    // Computed apart (Python, its own interpolators and scan): start, onset need, steady need, the range.
    ["1 kHz, phase 0", 48_000, 1000, 1, 0, 155, 0, 0.109_653_633_210_157_67, 0.890_346_366_789_842_4, OUTPUT],
    ["1 kHz, phase π/2", 48_000, 1000, 1, Math.PI / 2, 1798, 0.204_369_065_907_539_48, 0.109_653_633_210_157_67, 0.890_346_366_789_842_4, OUTPUT],
    ["15 kHz, where G = 1", 48_000, 15_000, 1, 0, 1044, 0.152_305_458_726_026, 0.108_749_061_866_254_44, CEILING, OUTPUT],
    ["47 kHz, folded to 1 kHz", 48_000, 47_000, 1, 0, 155, 0, 0.109_653_633_210_157_67, 0.890_346_366_789_842_4, OUTPUT],
    // Its peak where the onset's last estimates read it: frames 0 to 10 only.
    ["1 kHz, phase π/4", 48_000, 1000, 1, Math.PI / 4, 155, 0.101_058_492_654_074_18, 0.109_653_633_210_157_67, 0.890_346_366_789_842_4, OUTPUT],
    // Near Nyquist, where the interval's ends decide: its peak on sample 5, the later end of frame 10.
    ["0.49 of the rate", 48_000, 23_520, 1, 5.026_548_245_743_669, 2035, 0.221_691_317_975_142_13, 0.108_749_061_866_254_44, CEILING, OUTPUT],
    ["997 Hz at 44.1 kHz, precise", 44_100, 997, 2, 1, 197, 0.566_452_396_692_490_3, 0.558_358_157_267_051_3, 0.883_283_685_465_897_4, { ...OUTPUT, detector: "precise" }],
    ["30,011 Hz at 96 kHz, mastering", 96_000, 30_011, 1, 0, 2890, 0.173_792_773_894_501_9, 0.108_749_061_866_254_44, CEILING, { ...OUTPUT, detector: "mastering" }],
  ])("derives when %s has settled", (_case, rate, frequency, amplitude, phase, start, onset, steady, lowest, output) => {
    const plan = planOf(frequency, amplitude, phase, 4000, output, rate);
    expect(typeof plan === "string" ? plan : { start: plan.start, frequency: plan.frequency }).toStrictEqual({ start, frequency: frequency === 47_000 ? 1000 : frequency });
    if (typeof plan !== "string") {
      expect(plan.onset).toBeCloseTo(onset, 12);
      expect(plan.steady).toBeCloseTo(steady, 12);
      expect(plan.within.lowest).toBeCloseTo(lowest, 12);
      expect(plan.rate).toBe(rate);
    }
  });

  test("bounds the amplitude by the sine's own below the ceiling", () => {
    const plan = planOf(1000, -0.5, 0);
    expect(typeof plan === "string" ? plan : plan.within).toStrictEqual({ lowest: 0.5, highest: 0.5 });
    // Between c/G (0.89035) and c/R (0.89153): the lowest end is c/G, the highest the sine's own.
    const read = { low: 0.999_683_127_734_964_5, high: 1.001_015_976_902_522_4 };
    expect(range(read, 0.890_5)).toStrictEqual({ lowest: CEILING / read.high, highest: 0.8905 });
    expect(range(read, -2)).toStrictEqual({ lowest: CEILING / read.high, highest: CEILING / read.low });
  });

  test.each<[string, number, number, number, number, string]>([
    ["DC once folded", 48_000, 1, 0, 4000, "the sine, folded to 0 Hz, is not strictly between DC and Nyquist"],
    ["Nyquist once folded", 72_000, 1, 1, 4000, "the sine, folded to 24000 Hz, is not strictly between DC and Nyquist"],
    ["a period longer than the window", 500, 1, 0, 4000, "a period of the sine (96 frames) does not fit the limiter's window (74 frames)"],
    // An onset needing no more than the steady sine (j = 0) starts at T + 2L - 1 (step 6): 155
    // with the standard detector's 12 taps and 1.5 ms, 72 frames, at 48 kHz.
    ["a case ending where it settles", 1000, 1, 0, 155, "it cannot be measured from frame 155, where the limiter has settled: the signal has 0 frames, fewer than the 3 unknowns of the fit"],
    ["a case ending two frames later", 1000, 1, 0, 157, "it cannot be measured from frame 155, where the limiter has settled: the signal has 2 frames, fewer than the 3 unknowns of the fit"],
    ["an amplitude below its error", 1000, 2 ** -125, 0, 4000, "its range leaves the fundamental no margin to be measured"],
    // The slow stage's fall decides a start past the case's end: the case's length is the cause,
    // not the fit. The start over 4,000 frames, 89,875, derived apart by audio-testkit's plans
    // (limited_plans' plans_step_128_s_examples_at_the_starts_the_oracle_s_tests_hold).
    ["a case ending before it settles", 1000, 0.875, Math.PI / 2, 4000, "it cannot be measured from frame 89875, where the limiter has settled: the case ends at frame 4000, before it"],
  ])("refuses %s", (_case, frequency, amplitude, phase, frames, refusal) => {
    expect(planOf(frequency, amplitude, phase, frames)).toBe(refusal);
  });

  test("waits for the slow stage where the onset needs more and the steady sine nothing", () => {
    // 1 kHz from its peak at 0.875: the onset needs a reduction, the steady sine none, so the
    // slow stage's fall decides the start, far past the fast stage's; 4,000 frames are too few.
    // At the settling vector's 79,956 frames, its start and latency, which audio-testkit's
    // plans (limited_plans) derive apart.
    const plan = planOf(1000, 0.875, Math.PI / 2, 79_956);
    if (typeof plan === "string") {
      throw new Error(plan);
    }
    expect(plan.steady).toBe(0);
    expect(plan.onset).toBeGreaterThan(0);
    expect(plan.start).toBe(75_860);
    expect(plan.latency).toBe(78);
  });

  test.each<[string, number, number, boolean, number]>([
    // Step 128's own examples, accepted: 0.89, the steady sine needing nothing, and 0.8906,
    // needing a little, the slow stage falling back to it; each start computed apart by
    // audio-testkit's plans (limited_plans'
    // plans_step_128_s_examples_at_the_starts_the_oracle_s_tests_hold), never by this oracle. Over 4,000 frames, each is
    // refused as ending before its start there, which those plans derive apart too.
    ["0.89, to a steady need of zero", 0.89, 74_202, true, 90_548],
    ["0.8906, above a steady need", 0.8906, 106_898, false, 106_898],
  ])("waits for the slow stage at %s", (_case, amplitude, start, zero, shortStart) => {
    const plan = planOf(1000, amplitude, Math.PI / 2, 130_000);
    if (typeof plan === "string") {
      throw new Error(plan);
    }
    expect(plan.start).toBe(start);
    expect(plan.steady === 0).toBe(zero);
    expect(plan.onset).toBeGreaterThan(plan.steady);
    expect(planOf(1000, amplitude, Math.PI / 2, 4000)).toBe(`it cannot be measured from frame ${String(shortStart)}, where the limiter has settled: the case ends at frame 4000, before it`);
  });

  test("bounds a sine summed from cables by the sum's error in its allowances", () => {
    // Four full-scale cables at 1 kHz through the precise detector: the plan's allowances are
    // those of the sum's error, each assembled here from the exported bounds with the cables.
    const output: ProtectedOutput = { ...OUTPUT, detector: "precise" };
    const margin = needMargin(output, 48_000);
    const summed = limitedPlan(output, 48_000, 4800, { frequency: 1000, phase: 0, cables: cablesOf(4) }, margin);
    const single = limitedPlan(output, 48_000, 4800, { frequency: 1000, amplitude: 4, phase: 0 }, margin);
    if (typeof summed === "string" || typeof single === "string") {
      throw new Error("refused");
    }
    const interpolator = interpolatorOf("precise");
    for (const format of RENDER_FORMATS) {
      const error = controlError(interpolator, { cables: cablesOf(4) }, 4800, format, 72, 48_000);
      expect(summed.allowances[format]).toStrictEqual(allowance(summed.within, { cables: cablesOf(4) }, error, margin, 4800, format));
      expect(summed.allowances[format].above).toBeGreaterThan(single.allowances[format].above);
    }
  });

  test("accepts a period exactly as long as the window", () => {
    // 1.625 ms at 48 kHz: 78 frames of lookahead, a window of 80, a period of 80 at 600 Hz.
    const plan = planOf(600, 1, 0, 4000, { ...OUTPUT, lookahead: 1.625 });
    expect(typeof plan === "string" ? plan : plan.latency).toBe(84);
  });

  test("lowers the amplitude's range by the engine's margin on the need, and settles with it", () => {
    const sine = { frequency: 1000, amplitude: 1, phase: Math.PI / 2 };
    const without = limitedPlan(OUTPUT, 48_000, 4000, sine, 0);
    const margined = limitedPlan(OUTPUT, 48_000, 4000, sine, 0.01);
    if (typeof without === "string" || typeof margined === "string") {
      throw new Error("refused");
    }
    expect(margined.allowances.binary32.below - without.allowances.binary32.below).toBeCloseTo(0.01, 12);
    expect(margined.allowances.binary32.above).toBe(without.allowances.binary32.above);
    // (onset + ε) / (steady + ε) is smaller: the fast stage reaches it sooner.
    expect(margined.start).toBeLessThan(without.start);
  });

  test("settles where the slow stage's peak falls under the steady need, a little louder than 0.8906", () => {
    // A little louder than 0.8906: the slow stage's peak falls under the steady need.
    const plan = planOf(1000, 0.8925, Math.PI / 2, 20_000);
    // Computed apart (Python, its own estimates of the onset, from the smallest error).
    expect(typeof plan === "string" ? plan : plan.start).toBe(10_203);
  });

  test("starts where the limiter has settled for the smallest error, which holds for every format's", () => {
    // Near the slow stage's edge at 15 kHz, the start each format's own error derives: each
    // stage released to within the smallest error is released to within every larger one,
    // so the plan's start is the latest of them, binary64's. Sweeps the amplitudes where the
    // start moves with the error; the fast stage decides there, the slow stage in the next test.
    const margin = needMargin(OUTPUT, 48_000);
    const starts = new Set<number>();
    for (let step = 0; step <= 90; step++) {
      const amplitude = 0.8921 + step * 1e-5;
      const plan = planOf(15_000, amplitude, 0, 20_000);
      if (typeof plan === "string") {
        throw new Error(plan);
      }
      const own = RENDER_FORMATS.map((format) => {
        const error = controlError(interpolatorOf("standard"), { amplitude }, 20_000, format, 72, 48_000) + margin;
        const excess = error - afterStages(72) - slowStall(48_000) - releaseRemainder(72);
        const decayed = released(plan.onset, plan.steady, error, 48_000, 84, 72, excess);
        return Math.max(plan.latency, 83 + decayed + 71);
      });
      expect(plan.start, String(amplitude)).toBe(Math.max(...own));
      starts.add(plan.start);
    }
    // The sweep crosses starts that differ: the start follows the amplitude.
    expect(starts.size).toBeGreaterThan(1);
  });

  test("starts where the limiter has settled for the smallest error where the slow stage decides, in both of its regimes, and refuses slow frames from the largest", () => {
    // 1 kHz from its peak at 48 kHz, standard, 1.5 ms, around the slow release at 0.875: to a
    // steady need of zero, then above one, then where the fast stage decides. At each
    // amplitude the start each format's own error derives, its held excess its own; the plan's
    // start is the latest of them. A plan whose slow stage falls within the largest error's
    // room (binary32's), the fast stage still to the smallest, starts too early.
    const margin = needMargin(OUTPUT, 48_000);
    const interpolator = interpolatorOf("standard");
    const high = underRead((2 * Math.PI * 1000) / 48_000, interpolator).high;
    const regimes: string[] = [];
    let differ = 0;
    let refused = 0;
    for (let step = 0; step <= 30; step++) {
      const amplitude = 0.865 + step * 0.001;
      const sine = { frequency: 1000, amplitude, phase: Math.PI / 2 };
      const plan = limitedPlan(OUTPUT, 48_000, 120_000, sine, margin);
      if (typeof plan === "string") {
        throw new Error(plan);
      }
      const largest = largestEstimateError(interpolator, sine, 120_000);
      const errors = RENDER_FORMATS.map((format) => controlError(interpolator, { amplitude }, 120_000, format, 72, 48_000) + margin);
      const startOf = (decayed: number): number => Math.max(plan.latency, 83 + decayed + 71);
      const framesAt = (error: number): number => released(plan.onset, plan.steady, error, 48_000, 84, 72, heldExcessOf(plan.steady, amplitude * high, largest, error, 48_000, 72));
      const own = errors.map((error) => startOf(framesAt(error)));
      expect(plan.start, String(amplitude)).toBe(Math.max(...own));
      differ += new Set(own).size > 1 ? 1 : 0;
      // The fast stage's frames to the smallest error, written apart: k_f = e^(-1/2640) + 4u.
      const smallest = Math.min(...errors);
      const fast = Math.ceil(Math.log((plan.onset + smallest) / (plan.steady + smallest - 43 * 72 * 2 ** -53)) / -Math.log(Math.exp(-1 / 2640) + 4 * 2 ** -53));
      regimes.push(startOf(fast) < plan.start ? (plan.steady === 0 ? "slow to zero" : "slow above") : "fast");
      // The cheat: its slow frames from the largest error.
      const cheat = startOf(Math.max(fast, framesAt(Math.max(...errors))));
      refused += cheat === plan.start ? 0 : 1;
    }
    expect(new Set(regimes)).toStrictEqual(new Set(["slow to zero", "slow above", "fast"]));
    expect(differ).toBeGreaterThan(0);
    expect(refused).toBeGreaterThan(0);
  });

  test("pins the allowance of each format of the 15 kHz case", () => {
    // Computed apart (Python, its own scan of the under-read, R = 0.98599515926 and G = 1,
    // and the list of rounding steps, the gain never rounded above, the oracle's response by
    // each of its steps, BS.1770's table carrying no coefficient error), 3,092 frames: below,
    // then above.
    const plan = planOf(15_000, 1, 0, 1044 + FRAMES);
    if (typeof plan === "string") {
      throw new Error(plan);
    }
    for (const [format, below, above] of [
      ["binary64", 1.610_107_275_957_200_3e-11, 1.558_909_041_123_257_3e-11],
      ["binary64-as-binary32", 1.601_387_297_278_643_8e-7, 5.389_282_679_702_241e-8],
      ["binary32", 2.054_395_166_790_329_4e-6, 1.840_394_788_646_794_3e-6],
    ] as const) {
      // The literals predate the release's remainder t = (43·72 + 3)u (catch-up run 10, C02),
      // which widens both sides by A·t, A = 1, and Math.hypot's credit of 3.25u, 3u when they
      // were computed (#24 step 291), which widens both by its 0.25u of the response a unit of
      // spread, over the ceiling: written apart here and taken off.
      const remainder = 3099 * 2 ** -53 + (0.25 * 2 ** -53 * spread(interpolatorOf("standard"))) / CEILING;
      expect((plan.allowances[format].below - remainder) / below, format).toBeCloseTo(1, 12);
      expect((plan.allowances[format].above - remainder) / above, format).toBeCloseTo(1, 12);
    }
  });
});

describe("the ceiling of every sample", () => {
  test("allows each format its ceiling, the oracle's and the engine's roundings apart", () => {
    // Computed apart: 0.8912509381337456 × (1 + 6 · 2^-53), to the nearest binary64; in
    // binary32, the ceiling of a render given so.
    expect(peakCeiling("binary64")).toBe(0.891_250_938_133_746_1);
    expect(peakCeiling("binary64-as-binary32")).toBe(CEILING32);
    expect(peakCeiling("binary32")).toBe(CEILING32);
    expect(Math.fround(CEILING32)).toBe(CEILING32);
  });

  test("rounds to binary32 toward zero, from either side and either sign", () => {
    // Written apart: 0.7's nearest binary32 lies below it, 0.1's above it.
    expect(towardZero32(0.7)).toBe(0.699_999_988_079_071);
    expect(towardZero32(0.1)).toBe(0.099_999_994_039_535_52);
    expect(towardZero32(-0.1)).toBe(-0.099_999_994_039_535_52);
    expect(towardZero32(0.5)).toBe(0.5);
    expect(towardZero32(CEILING)).toBe(CEILING32);
  });

  test.each(RENDER_FORMATS)("holds every sample of %s at or below its ceiling, either sign", (format) => {
    const most = peakCeiling(format);
    // The next value above it: a binary64 step, or a binary32 one.
    const next = format === "binary64" ? most + 2 ** -53 : most + 2 ** -24;
    expect(next).toBeGreaterThan(most);
    expect(aboveCeiling([0, most, -most, 0.5], format)).toBeNull();
    expect(aboveCeiling([0, 0.5, -next], format)).toBe(`sample 2 (${String(-next)}) above the ceiling, at most ${String(most)}`);
    expect(aboveCeiling([next, 2], format)).toBe(`sample 0 (${String(next)}) above the ceiling, at most ${String(most)}`);
    expect(aboveCeiling([Number.NaN], format)).toBe(`sample 0 (NaN) above the ceiling, at most ${String(most)}`);
  });
});

// Each test renders through the model and measures: slow under Stryker's instrumentation, given its time.
describe("judgeLimited", { timeout: 60_000 }, () => {
  /** The exact render of `sine` at `rate` through the limiter model with `output`'s detector, `frames` long. */
  const rendered = (sine: Sine, frames: number, output: ProtectedOutput = OUTPUT, rate = 48_000): number[] => limit((frame) => ideal(sine, rate, frame), frames, rate, output.lookahead, interpolatorOf(output.detector).phases);
  /** The plan of `sine` at `rate` through `output`, `frames` long, which must be accepted. */
  const planned = (sine: Sine, frames: number, output: ProtectedOutput = OUTPUT, rate = 48_000): LimitedPlan => {
    const plan = limitedPlan(output, rate, frames, sine, needMargin(output, rate));
    if (typeof plan === "string") {
      throw new Error(plan);
    }
    return plan;
  };

  // The model's plans; the engine renders those of the same kind in the corpus, judged by
  // the oracle in every format (1 kHz at 48 kHz, folded at 16 kHz, 15 kHz where G = 1,
  // precise at 44.1 kHz, mastering from its onset at 48 and 96 kHz), all but a sine from its
  // peak, which `osc~` cannot start at.
  test.each<[string, Sine, ProtectedOutput, number, number]>([
    ["a 1 kHz sine", { frequency: 1000, amplitude: 1, phase: 0 }, OUTPUT, 48_000, FRAMES],
    ["a 1 kHz sine from its peak", { frequency: 1000, amplitude: 1, phase: Math.PI / 2 }, OUTPUT, 48_000, 1798 + FRAMES],
    ["a 15 kHz sine, where G = 1", { frequency: 15_000, amplitude: 1, phase: 0 }, OUTPUT, 48_000, 1044 + FRAMES],
    ["a 47 kHz sine, folded", { frequency: 47_000, amplitude: 1, phase: 0 }, OUTPUT, 48_000, FRAMES],
    ["a sine below the ceiling", { frequency: 1000, amplitude: 0.5, phase: 0 }, OUTPUT, 48_000, FRAMES],
    ["a precise render at 44.1 kHz", { frequency: 997, amplitude: 2, phase: 1 }, { ...OUTPUT, detector: "precise" }, 44_100, FRAMES],
    ["a mastering render at 96 kHz", { frequency: 30_011, amplitude: 1, phase: 0 }, { ...OUTPUT, detector: "mastering" }, 96_000, 2890 + FRAMES],
  ])("accepts the model's render of %s, in every format, its binary32 estimate read high too", (_case, sine, output, rate, frames) => {
    const plan = planned(sine, frames, output, rate);
    for (const format of RENDER_FORMATS) {
      const samples = limit((frame) => ideal(sine, rate, frame), frames, rate, output.lookahead, interpolatorOf(output.detector).phases, format);
      expect(judgeLimited(samples, plan, format), format).not.toHaveProperty("problems");
    }
    // Every product and sum of the binary32 estimate rounded toward its sign: the worst a
    // rounding can read it high.
    const outward = limit((frame) => ideal(sine, rate, frame), frames, rate, output.lookahead, interpolatorOf(output.detector).phases, "binary32", "outward");
    expect(judgeLimited(outward, plan, "binary32")).not.toHaveProperty("problems");
  });

  test.each<[string, number, number, number]>([
    // Where the slow stage decides the start: 1 kHz from its peak at 48 kHz, as the settling
    // vectors hold it, to a steady need of zero (0.875) and above one (0.890625), at the
    // vectors' frames and starts (audio-testkit's plans derive them apart), asserted before a
    // frame is rendered.
    ["to a steady need of zero", 0.875, 79_956, 75_860],
    ["above a steady need", 0.890625, 110_908, 106_812],
  ])("accepts the model's render where the slow stage decides, %s, in every format, its binary32 estimate read high too", (_case, amplitude, frames, start) => {
    const sine = { frequency: 1000, amplitude, phase: Math.PI / 2 };
    const plan = planned(sine, frames);
    expect(plan.start).toBe(start);
    const phases = interpolatorOf(OUTPUT.detector).phases;
    for (const format of RENDER_FORMATS) {
      const samples = limit((frame) => ideal(sine, 48_000, frame), frames, 48_000, OUTPUT.lookahead, phases, format);
      expect(judgeLimited(samples, plan, format), format).not.toHaveProperty("problems");
    }
    const outward = limit((frame) => ideal(sine, 48_000, frame), frames, 48_000, OUTPUT.lookahead, phases, "binary32", "outward");
    expect(judgeLimited(outward, plan, "binary32")).not.toHaveProperty("problems");
  });

  test("fails a render measured before the slow stage has fallen back", () => {
    // At 0.875 the slow stage's excess stays above the error until frame 65,781 of the model's
    // render (found by a run, 2026-12-10), about 10,000 frames before the plan's start: judged
    // from there it fails, from the plan's start it passes. A start from the fast stage alone,
    // or a slow stage falling at the fast stage's keep, comes thousands of frames earlier.
    const sine = { frequency: 1000, amplitude: 0.875, phase: Math.PI / 2 };
    const plan = planned(sine, 79_956);
    expect(plan.start).toBe(75_860);
    const samples = rendered(sine, 79_956);
    expect(judgeLimited(samples, { ...plan, start: 65_781 }, "binary64")).toHaveProperty("problems");
    expect(judgeLimited(samples, plan, "binary64")).not.toHaveProperty("problems");
  });

  test("fails a render measured before it has settled", () => {
    // From its peak, the onset's need takes the fast stage frames to release: measured from
    // where it starts in two windows after the latency (226), the gain still moves.
    const sine = { frequency: 1000, amplitude: 1, phase: Math.PI / 2 };
    const plan = planned(sine, 1798 + FRAMES);
    const samples = rendered(sine, 1798 + FRAMES);
    expect(judgeLimited(samples, { ...plan, start: 226 }, "binary64")).toHaveProperty("problems");
    expect(judgeLimited(samples, plan, "binary64")).not.toHaveProperty("problems");
  });

  test("measures from its start on, not a frame before", () => {
    const sine = { frequency: 1000, amplitude: 1, phase: 0 };
    const plan = planned(sine, FRAMES);
    const at = (frame: number): number[] => rendered(sine, FRAMES).map((sample, index) => (index === frame ? sample + 0.5 : sample));
    expect(judgeLimited(at(plan.start - 1), plan, "binary64")).not.toHaveProperty("problems");
    expect(judgeLimited(at(plan.start), plan, "binary64")).toHaveProperty("problems");
  });

  test("allows a binary32 render the rounding of its format where G = 1, and no more", () => {
    // At 15 kHz the steady output lies on the range's lowest end, c: a render below it by
    // 0.9 of its allowance as the fit carries it, plus the fit's floor, passes; by 1.1 of
    // it, it fails.
    const sine = { frequency: 15_000, amplitude: 1, phase: 0 };
    const plan = planned(sine, 1044 + FRAMES);
    const samples = rendered(sine, 1044 + FRAMES);
    const levels = measure(Float64Array.from(samples.slice(plan.start, plan.start + MAX_FRAMES)), 48_000, 15_000);
    const carried = Math.sqrt(2 * (1 + levels.sine.conditioning)) / (1 - levels.sine.conditioning);
    const reach = carried * plan.allowances.binary32.below + levels.sine.floor;
    // The allowance is the derived one, about 2.05e-6 of the ceiling (pinned above).
    expect(reach).toBeGreaterThan(2e-6);
    const below = (share: number): number[] => {
      const scale = (plan.within.lowest - share * reach) / levels.fundamental;
      return samples.map((sample) => Math.fround(sample * scale));
    };
    expect(judgeLimited(below(0.9), plan, "binary32")).not.toHaveProperty("problems");
    expect(judgeLimited(below(1.1), plan, "binary32")).toMatchObject({ problems: [expect.stringMatching(/^fundamental /)] });
  });

  test.each<[string, (samples: number[]) => number[], string]>([
    ["a sample during the latency", (samples) => samples.map((sample, frame) => (frame === 77 ? 1e-30 : sample)), "not silent over its latency, 78 frames"],
    ["a sample above the ceiling", (samples) => samples.map((sample, frame) => (frame === 100 ? 0.8912509381337462 : sample)), "sample 100 (0.8912509381337462) above the ceiling"],
    ["a fundamental above the range", (samples) => samples.map((sample) => sample * 1.01), "fundamental"],
    ["a fundamental below the range", (samples) => samples.map((sample) => sample * 0.99), "fundamental"],
    ["a distorted sine", (samples) => samples.map((sample, frame) => (frame < 78 ? 0 : sample + 0.05 * Math.sin((2 * Math.PI * 3000 * frame) / 48_000))), "THD+N"],
    ["silence", (samples) => samples.map(() => 0), "cannot be measured: MeasureError"],
  ])("refuses %s", (_case, change, problem) => {
    const sine = { frequency: 1000, amplitude: 1, phase: 0 };
    const judged = judgeLimited(change(rendered(sine, FRAMES)), planned(sine, FRAMES), "binary64");
    expect("problems" in judged ? judged.problems.join("\n") : "").toContain(problem);
  });

  test("judges every detector after its own latency", () => {
    for (const [detector, delay] of [["precise", 88], ["mastering", 136]] as const) {
      const sine = { frequency: 1000, amplitude: 1, phase: 0 };
      const output = { ...OUTPUT, detector };
      const plan = planned(sine, FRAMES, output);
      expect(plan.latency).toBe(delay);
      const early = rendered(sine, FRAMES, output).map((sample, frame) => (frame === delay - 1 ? 1e-30 : sample));
      expect(judgeLimited(early, plan, "binary64")).toStrictEqual({ problems: [`not silent over its latency, ${String(delay)} frames`] });
    }
  });
});

/** A case of the planted stages: its rate, lookahead and held need, and what the plan derives for it. */
interface Planted {
  /** The sample rate, in hertz. */
  readonly rate: number;
  /** The lookahead, in frames. */
  readonly lookahead: number;
  /** The control error ε, the margin included. */
  readonly error: number;
  /** The frame from which the window holds no onset need, T1. */
  readonly settled: number;
  /** The onset's largest need. */
  readonly onset: number;
  /** The steady sine's need. */
  readonly steady: number;
  /** The held need's excess over steady planted, D: 0 or D_b. */
  readonly excess: number;
  /** D_b, the most the held need can exceed steady. */
  readonly largest: number;
  /** Whether the released reduction plus ρ' is within steady + ε at each frame after settled - 1. */
  readonly within: readonly boolean[];
}

/**
 * Both release stages planted at their worst held need at `rate`, with a lookahead of `ms`, the
 * held need zero or `D_b` above steady: a literal model of the engine's stages (`decayed`,
 * `approached`), in binary64, from the worst each can hold at frame `settled - 1`.
 */
function planted(rate: number, ms: number, zero: boolean): Planted {
  const lookahead = Math.round((ms * rate) / 1000);
  const output: ProtectedOutput = { ...OUTPUT, lookahead: ms };
  const interpolator = interpolatorOf(output.detector);
  const settled = interpolator.taps - 2 + lookahead + 2;
  const error = controlError(interpolator, { amplitude: 1 }, 48_000, "binary64", lookahead, rate) + needMargin(output, rate);
  // The held need's excess over steady: at most D_b, what ε holds but the rounding after the
  // stages (ρ'), the slow stage's stall and the remainder t.
  const largest = error - afterStages(lookahead) - slowStall(rate) - releaseRemainder(lookahead);
  // The slow stage rises above steady in both: N01's regime (0.8906: onset 0.107, steady 0.0003).
  const [onset, steady] = zero ? [0.2, 0] : [0.2, 1e-4];
  const excess = zero ? 0 : largest;
  const held = steady + excess;
  const kFast = keep(fastRelease(), rate);
  const step = 1 - keep(RELEASE_MS, rate);
  let fast = onset + error;
  let slow = (onset + error) * (1 - (keep(RELEASE_MS, rate) - 4 * 2 ** -53) ** settled);
  const bound = steady + error - afterStages(lookahead);
  const within: boolean[] = [];
  // Sized by the release, never by released's answer: the return takes at most τ·ln(a/t),
  // a ≤ 1 + ε and t ≥ 3u, below 36τ: 40 time constants and one.
  for (let frame = 0; frame <= (40 * RELEASE_MS * rate) / 1000 + 1; frame++) {
    // The slow stage held by its worst stall, σ above its exact path (its roundings' most).
    within.push(Math.max(fast, slow + slowStall(rate)) <= bound);
    fast = Math.max(held, fast * kFast);
    slow = (held - slow) * step + slow;
  }
  return { rate, lookahead, error, settled, onset, steady, excess, largest, within };
}

describe("the zero held need", () => {
  /** `value` moved by `steps` units in the last place of binary64, through its bits. */
  const ulps = (value: number, steps: bigint): number => {
    const view = new DataView(new ArrayBuffer(8));
    view.setFloat64(0, value);
    view.setBigUint64(0, view.getBigUint64(0) + steps);
    return view.getFloat64(0);
  };

  test("is zero exactly while the steady peak plus the error stays at or below the lowest ceiling the engine holds in any format, a tie included", () => {
    // The lowest ceiling: the engine's binary64 ceiling at least the oracle's times 1 - 6u
    // (3u + 2u apart, and the product's rounding), rounded toward zero in binary32, as the
    // engine compares a binary32 render's needs (`ceiling_of`). Written apart: in [1/2, 1),
    // binary32's step is 2^-24, so rounding toward zero is a floor at that step.
    const lowest = Math.floor(ceiling() * (1 - 6 * 2 ** -53) * 2 ** 24) / 2 ** 24;
    expect(lowest).toBe(CEILING32);
    expect(heldIsZero(lowest - 1e-3, 1e-3)).toBe(true);
    expect(heldIsZero(lowest, 0)).toBe(true);
    expect(heldIsZero(ulps(lowest, 1n), 0)).toBe(false);
    expect(heldIsZero(ulps(lowest, -1n), 0)).toBe(true);
    // The error counts: the same peak, with an error that crosses the ceiling, is not zero.
    expect(heldIsZero(lowest - 1e-3, 2e-3)).toBe(false);
  });

  test("takes as its lowest ceiling the binary32 one rounded toward zero, which lies more than 6u below the oracle's ceiling and so under the engine's binary64 one too", () => {
    // Written apart: in [1/2, 1), binary32's step is 2^-24, so rounding toward zero is a floor
    // at that step. The binary64 bound, the oracle's ceiling times 1 - 6u (3u + 2u apart, and
    // the product's rounding), lies above it: the binary32 one is the lowest in every format,
    // and a factor of 1 - 6u before the rounding changes no bit of it.
    const binary32 = Math.floor(ceiling() * 2 ** 24) / 2 ** 24;
    expect(binary32).toBe(CEILING32);
    expect(binary32 < ceiling() * (1 - 6 * 2 ** -53)).toBe(true);
    expect(Math.floor(ceiling() * (1 - 6 * 2 ** -53) * 2 ** 24) / 2 ** 24).toBe(binary32);
    expect(lowestCeiling()).toBe(binary32);
  });

  test("is not zero between the binary32 ceiling and the binary64 one, where a binary32 render's need can be above zero (light review of catch-up run 10, finding L1-1)", () => {
    // The old threshold, the oracle's ceiling less 4u, and a point halfway into the window.
    const binary64 = ceiling() * (1 - 4 * 2 ** -53);
    expect(heldIsZero(binary64, 0)).toBe(false);
    expect(heldIsZero((binary64 + CEILING32) / 2, 0)).toBe(false);
  });
});

describe("both release stages, planted at their worst held need", () => {
  /** The rates of the test matrix. */
  const RATES = testMatrix(new URL(import.meta.url)).sampleRates;

  test.each(RATES.flatMap((rate) => [0.5, 1.5, 5].flatMap((ms) => [true, false].map((zero) => [rate, ms, zero] as const))))(
    "at %i Hz and %f ms, the held need zero: %s, hold the released reduction within the steady need and the error from released's frame, and 2 frames at most after the first that holds",
    (rate, ms, zero) => {
      const { lookahead, error, settled, onset, steady, excess, within } = planted(rate, ms, zero);
      const frames = released(onset, steady, error, rate, settled, lookahead, excess);
      expect(within.slice(frames).filter((ok) => !ok)).toStrictEqual([]);
      // It bites: the model's own first frame within lies at most 2 before, the rounding up and
      // the keeps' 4u (a fraction of a frame) apart.
      const first = within.indexOf(true);
      expect(first).toBeGreaterThan(0);
      expect(frames - first).toBeLessThanOrEqual(2);
    },
    60_000,
  );

  test("refuses the conditions it replaces: the slow stage falling toward steady, the fast toward steady + ε, and ρ' spent twice", () => {
    // Each cheat's frames, from released's formulas before catch-up run 10 (C02) and option A.
    const cheats: Record<string, (chosen: Planted) => number> = {
      "toward steady": (chosen) => {
        const fast = Math.ceil(Math.log((chosen.onset + chosen.error) / (chosen.steady + chosen.error)) / -Math.log(fastKeep(chosen.rate)));
        const above = (chosen.onset + chosen.error) * (1 - slowKeep(chosen.rate) ** chosen.settled) - chosen.steady;
        const room = chosen.error - slowStall(chosen.rate);
        return Math.max(fast, Math.ceil(Math.log(Math.max(above, room) / room) / -Math.log(slowFallKeep(chosen.rate))));
      },
      // The stages ending at steady + ε, as if the Hann mean and the gain rounded nothing after
      // them: ρ' spent by the stages and again after.
      "ρ' twice": (chosen) => {
        const fast = Math.ceil(Math.log((chosen.onset + chosen.error) / (chosen.steady + chosen.error)) / -Math.log(fastKeep(chosen.rate)));
        const above = (chosen.onset + chosen.error) * (1 - slowKeep(chosen.rate) ** chosen.settled) - chosen.steady - chosen.excess;
        const room = chosen.largest - chosen.excess + releaseRemainder(chosen.lookahead) + afterStages(chosen.lookahead);
        return Math.max(fast, Math.ceil(Math.log(Math.max(above, room) / room) / -Math.log(slowFallKeep(chosen.rate))));
      },
    };
    const cases = [8000, 48_000, 384_000].flatMap((rate) => [0.5, 5].flatMap((ms) => [true, false].map((zero) => planted(rate, ms, zero))));
    for (const [name, frames] of Object.entries(cheats)) {
      expect(cases.some((chosen) => chosen.within.slice(frames(chosen)).includes(false)), name).toBe(true);
    }
  }, 60_000);
});

describe("the response's error", () => {
  test("credits Math.hypot the 3.25u its code bounds, beside each other step, per unit of spread", () => {
    // The derivation of `responseError`'s doc, written apart: per unit of spread `H`, the
    // response's `T + 1` roundings, its angles' `3.4π·(T - 1)`, `G`'s Math.hypot (V8's
    // MathHypot, at most 3.25u for two arguments, measured where the spectral check uses it),
    // `R`'s 7 and `21.6π`. The spread's coefficient read as the difference of two spreads, a
    // power of two apart, so that each term is exact to a few ulps of the whole.
    const unit = 2 ** -53;
    for (const taps of [4, 31, 48]) {
      const perSpread = (responseError(taps, 4) - responseError(taps, 2)) / (2 * unit);
      const expected = taps + 1 + 3.4 * Math.PI * (taps - 1) + 3.25 + 7 + 21.6 * Math.PI;
      expect(Math.abs(perSpread - expected)).toBeLessThan(1e-9 * expected);
    }
  });
});

describe("the response error's soundness, against a response computed in double-double", () => {
  // Finding 4 of reviewer L3 in the light review of the fixes of the catch-up review of the
  // audio hardening: responseError is pinned by literals recomputed from its own list of
  // steps, which cannot see a step missing from the list. This law computes each phase's
  // response at the exact angular frequency in double-double arithmetic (about 106 bits, an
  // error near 2^-100 relative, far below the bound's 2^-53 scale), from the same
  // coefficients, apart from the oracle's code, and holds the oracle's largest gain G within
  // responseError of it.

  /** A double-double: `hi + lo`, `|lo|` at most half an ulp of `hi`. */
  type Double2 = readonly [number, number];

  /** `first + second` exactly, as a double-double (Knuth's two-sum). */
  const twoSum = (first: number, second: number): Double2 => {
    const sum = first + second;
    const virtual = sum - first;
    return [sum, first - (sum - virtual) + (second - virtual)];
  };

  /** `value` split into two halves of 26 bits (Dekker). */
  const split = (value: number): Double2 => {
    const scaled = 134_217_729 * value;
    const high = scaled - (scaled - value);
    return [high, value - high];
  };

  /** `first·second` exactly, as a double-double (Dekker's product, no fused multiply-add). */
  const twoProduct = (first: number, second: number): Double2 => {
    const product = first * second;
    const [firstHigh, firstLow] = split(first);
    const [secondHigh, secondLow] = split(second);
    return [product, firstHigh * secondHigh - product + firstHigh * secondLow + firstLow * secondHigh + firstLow * secondLow];
  };

  /** `x + y`. */
  const add = (x: Double2, y: Double2): Double2 => {
    const [sum, error] = twoSum(x[0], y[0]);
    return twoSum(sum, error + x[1] + y[1]);
  };

  /** `x·y`. */
  const multiply = (x: Double2, y: Double2): Double2 => {
    const [product, error] = twoProduct(x[0], y[0]);
    return twoSum(product, error + x[0] * y[1] + x[1] * y[0]);
  };

  /** `x / whole`, `whole` a whole number. */
  const divide = (x: Double2, whole: number): Double2 => {
    const first = x[0] / whole;
    const [product, error] = twoProduct(first, whole);
    const rest = (x[0] - product - error + x[1]) / whole;
    return twoSum(first, rest);
  };

  /** `-x`. */
  const negate = (x: Double2): Double2 => [-x[0], -x[1]];

  /** 2π as a double-double: `2·Math.PI` and the rest of 2π below it, 2.4492935982947064e-16. */
  const TWO_PI: Double2 = [2 * Math.PI, 2.449_293_598_294_706_4e-16];

  /** `sin x` and `cos x`, `x` reduced by whole turns to within π, then their Taylor series. */
  const sineCosine = (x: Double2): { readonly sin: Double2; readonly cos: Double2 } => {
    const turns = Math.round(x[0] / TWO_PI[0]);
    const reduced = add(x, negate(multiply(TWO_PI, [turns, 0])));
    let term: Double2 = [1, 0];
    let [sin, cos]: [Double2, Double2] = [[0, 0], [0, 0]];
    for (let power = 0; power < 60; power += 1) {
      // term = r^power / power!; even powers feed the cosine, odd ones the sine, with the sign
      // (-1)^⌊power/2⌋.
      const signed = Math.floor(power / 2) % 2 === 0 ? term : negate(term);
      if (power % 2 === 0) {
        cos = add(cos, signed);
      } else {
        sin = add(sin, signed);
      }
      term = divide(multiply(term, reduced), power + 1);
    }
    return { sin, cos };
  };

  /** `sqrt x`, `x` at least 0: the binary64 root, then one Newton step in double-double. */
  const root = (x: Double2): Double2 => {
    const first = Math.sqrt(x[0]);
    if (first === 0) {
      return [0, 0];
    }
    const square = multiply([first, 0], [first, 0]);
    const rest = add(x, negate(square));
    return twoSum(first, rest[0] / (2 * first));
  };

  test("computes sines, cosines and roots in double-double to within 2^-100 of known values near zero and 2^-90 at 127 turns", () => {
    // sin(π/6) = 1/2, cos(π/3) = 1/2 and sin(π/2) = 1, at angles given in double-double.
    const sixth = divide(TWO_PI, 12);
    expect(Math.abs(sineCosine(sixth).sin[0] - 0.5 + sineCosine(sixth).sin[1])).toBeLessThan(2 ** -100);
    expect(Math.abs(sineCosine(divide(TWO_PI, 6)).cos[0] - 0.5 + sineCosine(divide(TWO_PI, 6)).cos[1])).toBeLessThan(2 ** -100);
    // Far from zero: 127 turns and a quarter reduce to π/2, the reduction's 2π known to about
    // 2^-106 relative, so 2^-90 at 127 turns.
    const quarter = add(multiply(TWO_PI, [127, 0]), divide(TWO_PI, 4));
    expect(Math.abs(sineCosine(quarter).sin[0] - 1 + sineCosine(quarter).sin[1])).toBeLessThan(2 ** -90);
    // √2 squared is 2.
    const two = multiply(root([2, 0]), root([2, 0]));
    expect(Math.abs(two[0] - 2 + two[1])).toBeLessThan(2 ** -100);
  });

  /** The response of `phase` at `omega` radians per frame, its real and imaginary parts, in double-double. */
  const responseAt = (phase: readonly number[], omega: Double2): readonly [Double2, Double2] => {
    let [real, imaginary]: [Double2, Double2] = [[0, 0], [0, 0]];
    phase.forEach((coefficient, tap) => {
      const { sin, cos } = sineCosine(multiply(omega, [tap, 0]));
      real = add(real, multiply([coefficient, 0], cos));
      imaginary = add(imaginary, negate(multiply([coefficient, 0], sin)));
    });
    return [real, imaginary];
  };

  /** `x` as one binary64, the nearest to `hi + lo`. */
  const toNumber = (x: Double2): number => x[0] + x[1];

  /**
   * The double-double reading of `phases` at `frequency` and `rate`, at the exact ω: each
   * phase's gain; `G`, the largest of them and of the interval's ends, of gain 1; and `R` on
   * the oracle's grid of {@link SCAN} points over half a period (`t = π·point / SCAN`), the
   * least over the points of the largest candidate `g·|sin(t + ψ - s)|` over one period's
   * shifts `s = ω·frame` (frames 0 to `⌊rate / frequency⌋`), written
   * `|sin(t - s)·Re z + cos(t - s)·Im z|` for each candidate `z = g·e^(iψ)` (the phases and the
   * ends at `-ω·delay` and `-ω·(delay - 1)`), so that no angle is read back, lowered by the
   * scan's correction `G·π / (2·SCAN)` as the oracle lowers it.
   */
  const exactReading = (interpolator: Interpolator, frequency: number, rate: number, phases: readonly (readonly number[])[]): { readonly gains: readonly number[]; readonly high: number; readonly low: number } => {
    const omega = divide(multiply(TWO_PI, [frequency, 0]), rate);
    const delay = delayOf(interpolator);
    const responses = phases.map((phase) => responseAt(phase, omega));
    const gains = responses.map(([real, imaginary]) => toNumber(root(add(multiply(real, real), multiply(imaginary, imaginary)))));
    const ends = [delay, delay - 1].map((frames): readonly [Double2, Double2] => {
      const { sin, cos } = sineCosine(negate(multiply(omega, [frames, 0])));
      return [cos, sin];
    });
    const candidates = [...ends, ...responses];
    const half = divide(TWO_PI, 2 * SCAN);
    const points = Array.from({ length: SCAN }, (_point, point) => sineCosine(multiply(half, [point, 0])));
    const shifts = Array.from({ length: Math.floor(rate / frequency) + 1 }, (_frame, frame) => sineCosine(multiply(omega, [frame, 0])));
    const least = points.reduce((lowest, at) => {
      const largest = shifts.reduce((frameMost, shift) => {
        // sin(t - s) and cos(t - s), from t's and s's.
        const sine = add(multiply(at.sin, shift.cos), negate(multiply(at.cos, shift.sin)));
        const cosine = add(multiply(at.cos, shift.cos), multiply(at.sin, shift.sin));
        return candidates.reduce((most, [real, imaginary]) => Math.max(most, Math.abs(toNumber(add(multiply(sine, real), multiply(cosine, imaginary))))), frameMost);
      }, 0);
      return Math.min(lowest, largest);
    }, Number.POSITIVE_INFINITY);
    const high = Math.max(1, ...gains);
    return { gains, high, low: least - (high * Math.PI) / (2 * SCAN) };
  };

  /**
   * Whether the oracle's reading of `detector`'s interpolator at `frequency` and `rate`, at ω
   * as the oracle computes it (`2π·f / rate` in binary64), lies within `bound` of the
   * double-double reading of `phases` (its own phases, or planted ones):
   * each phase's own gain ({@link phaseResponse}), so that no row compares the interval's ends
   * with themselves; `G` ({@link underRead}'s `high`), which is also held to the largest of 1
   * and the oracle's phase gains, the ends apart; and `R` (its `low`). With each distance, so
   * that a control can read them.
   */
  const holds = (detector: Detector, frequency: number, rate: number, phases: readonly (readonly number[])[], bound: number): { readonly held: boolean; readonly distances: readonly number[]; readonly exact: ReturnType<typeof exactReading> } => {
    const interpolator = interpolatorOf(detector);
    const omega = (2 * Math.PI * frequency) / rate;
    const exact = exactReading(interpolator, frequency, rate, phases);
    const gains = interpolator.phases.map((phase) => phaseResponse(phase, omega)[0]);
    const read = underRead(omega, interpolator);
    const distances = [...gains.map((gain, index) => Math.abs(gain - (exact.gains[index] ?? Number.NaN))), Math.abs(read.high - exact.high), Math.abs(read.low - exact.low)];
    const ends = read.high === Math.max(1, ...gains);
    return { held: ends && distances.every((distance) => distance <= bound), distances, exact };
  };

  /**
   * The rows: each detector at 1 kHz at 48 kHz, in its passband, where its phases' gains lie
   * near 1 and some above it; at 23,999 Hz at 48 kHz, a hertz below the Nyquist frequency of
   * the rate it is read at most often, where each phase's gain lies well below 1; and at
   * 3,999 Hz at 8 kHz, the same edge at the matrix's lowest rate, whose period, just over two
   * frames, the scan reads in its fewest shifts, three (`⌊8000 / 3999⌋ + 1`).
   */
  const ROWS: readonly (readonly [Detector, number, number])[] = (["standard", "precise", "mastering"] as const).flatMap((detector) => [
    [detector, 1000, 48_000] as const,
    [detector, 23_999, 48_000] as const,
    [detector, 3999, 8000] as const,
  ]);

  /**
   * The law's slack, stated: at every row, every distance lies within a sixteenth of the bound.
   * The largest is 0.0432 of it (R, the standard detector at 23,999 Hz at 48 kHz), the phases'
   * at most 0.0041 and G's 0.00034, as the test "measures every distance over the bound at the
   * nine rows" computes them, so that a sixteenth, 0.0625, leaves the largest a factor of about
   * 1.45, which that test computes too. So the law refuses a step missing from responseError's list once it costs a sixteenth
   * of the bound, not only the whole bound (shown by the planted phase below). SLACK is
   * calibrated on these nine rows alone: a row added is measured by that test again and SLACK
   * derived again from it.
   */
  const SLACK = 16;

  test("measures every distance over the bound at the nine rows: R's largest 0.0432, at the standard detector's 23,999 Hz at 48 kHz, the phases' 0.0041 and G's 0.00034, each within the slack", () => {
    const read = ROWS.map(([detector, frequency, rate]) => {
      const interpolator = interpolatorOf(detector);
      const bound = responseError(interpolator.taps, spread(interpolator));
      const ratios = holds(detector, frequency, rate, interpolator.phases, bound).distances.map((distance) => distance / bound);
      const count = interpolator.phases.length;
      expect(ratios.length, `${detector}, ${String(frequency)} Hz`).toBe(count + 2);
      return { row: `${detector} at ${String(frequency)} Hz and ${String(rate)} Hz`, phases: Math.max(...ratios.slice(0, count)), high: ratios[count] ?? Number.NaN, low: ratios[count + 1] ?? Number.NaN };
    });
    const largest = read.reduce((best, each) => (each.low > best.low ? each : best));
    expect(largest.row).toBe("standard at 23999 Hz and 48000 Hz");
    expect(largest.low.toFixed(4)).toBe("0.0432");
    expect((1 / SLACK / largest.low).toFixed(2)).toBe("1.45");
    expect(Math.max(...read.map(({ phases }) => phases)).toFixed(4)).toBe("0.0041");
    expect(Math.max(...read.map(({ high }) => high)).toFixed(5)).toBe("0.00034");
    expect(read.filter(({ phases, high, low }) => !(Math.max(phases, high, low) < 1 / SLACK)).map(({ row }) => row)).toStrictEqual([]);
  });

  test.each(ROWS)("holds the %s detector's every phase gain, G and R at %i Hz and %i Hz within a sixteenth of responseError of the double-double reading", (detector, frequency, rate) => {
    const interpolator = interpolatorOf(detector);
    const bound = responseError(interpolator.taps, spread(interpolator));
    const { held, distances } = holds(detector, frequency, rate, interpolator.phases, bound / SLACK);
    expect(held, `${detector}, ${String(frequency)} Hz: ${distances.map(String).join(", ")} against ${String(bound / SLACK)}`).toBe(true);
  });

  test.each(ROWS)("refuses a bound of 0 for the %s detector at %i Hz and %i Hz, a phase's gain read off the exact one", (detector, frequency, rate) => {
    // The control: some phase's own distance this row reads is not 0, G's and R's apart, so
    // that the row compares a phase's gain and a bound too small fails it.
    const interpolator = interpolatorOf(detector);
    const { held, distances } = holds(detector, frequency, rate, interpolator.phases, 0);
    expect(Math.max(...distances.slice(0, interpolator.phases.length))).toBeGreaterThan(0);
    expect(held).toBe(false);
  });

  test("refuses at its slack a phase planted off by two sixteenths of the bound, which the whole bound held, and holds one off by half a sixteenth", () => {
    // The step missing from responseError's list that the slack lets the law see: the standard
    // detector's first phase scaled so that its gain at 1 kHz moves by two sixteenths of the
    // bound, refused at the law's slack and held at the whole bound, the law before its slack,
    // and by half a sixteenth, held, the honest distances lying below 0.0042 of the bound there
    // (asserted below). The plants are fractions of the bound, never of SLACK, so that
    // the law without its slack (SLACK of 1) fails this test. Twice a sixteenth, not one: at one
    // exactly, the honest distance decides on which side the row falls.
    const interpolator = interpolatorOf("standard");
    const bound = responseError(interpolator.taps, spread(interpolator));
    const sixteenth = bound / 16;
    const omega = (2 * Math.PI * 1000) / 48_000;
    const [first, ...rest] = interpolator.phases;
    const gain = phaseResponse(first ?? [], omega)[0];
    const plant = (shift: number): readonly (readonly number[])[] => [(first ?? []).map((coefficient) => coefficient * (1 + shift / gain)), ...rest];
    const honest = holds("standard", 1000, 48_000, interpolator.phases, bound / SLACK);
    const twice = holds("standard", 1000, 48_000, plant(2 * sixteenth), bound / SLACK);
    const half = holds("standard", 1000, 48_000, plant(sixteenth / 2), bound / SLACK);
    const whole = holds("standard", 1000, 48_000, plant(2 * sixteenth), bound);
    // The plants took: each phase's exact gain moved by its shift, within a tenth of a sixteenth.
    const moved = (reading: typeof honest): number => Math.abs((reading.exact.gains[0] ?? 0) - (honest.exact.gains[0] ?? 0));
    expect(Math.abs(moved(twice) - 2 * sixteenth)).toBeLessThan(sixteenth / 10);
    expect(Math.abs(moved(half) - sixteenth / 2)).toBeLessThan(sixteenth / 10);
    expect(Math.max(...honest.distances) / bound).toBeLessThan(0.0042);
    expect(honest.held).toBe(true);
    expect(twice.held).toBe(false);
    expect(half.held).toBe(true);
    expect(whole.held).toBe(true);
  });

  test("refuses a phase planted off by four times the bound, and holds it honest", () => {
    // The standard detector's first phase, each coefficient scaled by 1 + 4·bound / g, g the
    // phase's gain at 1 kHz: its gain moves by about four bounds, the size of a step missing
    // from responseError's list, not orders beyond it.
    const interpolator = interpolatorOf("standard");
    const bound = responseError(interpolator.taps, spread(interpolator));
    const omega = (2 * Math.PI * 1000) / 48_000;
    const [first, ...rest] = interpolator.phases;
    const gain = phaseResponse(first ?? [], omega)[0];
    const cheated = [(first ?? []).map((coefficient) => coefficient * (1 + (4 * bound) / gain)), ...rest];
    const honest = holds("standard", 1000, 48_000, interpolator.phases, bound);
    const cheat = holds("standard", 1000, 48_000, cheated, bound);
    // The plant took: the planted phase's exact gain moved by between three and five bounds.
    const moved = Math.abs((cheat.exact.gains[0] ?? 0) - (honest.exact.gains[0] ?? 0));
    expect(moved).toBeGreaterThan(3 * bound);
    expect(moved).toBeLessThan(5 * bound);
    expect(honest.held).toBe(true);
    expect(cheat.held).toBe(false);
  });
});
