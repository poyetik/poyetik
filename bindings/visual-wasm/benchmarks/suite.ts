// The cost benchmarks of the visual library's module (spec/benchmarks.md, "Visual library"):
// the WebAssembly instructions the CPU reference executes to render one image of the square,
// to render it and encode it for display, and to render and hash it, at each size of a ladder of image sizes,
// the instructions of placing the square in an image (what a GPU drawing it asks for every
// image), and the module's size.
// Counted by the shared instrumenter (@poyetik/wasm-build), compared with
// spec/visual-benchmark-baseline.json by the shared command; the laws are the visual library's:
// the cost of an image is proportional to its pixels, and its placement's does not depend on
// its size.
import { type Benchmarks, call, countedInstance, exact, forBenchmark, type Measurement } from "@poyetik/wasm-build/bench";
import { instrument } from "@poyetik/wasm-build/instrument";
import { PACKAGE_NAME } from "../scripts/module.ts";

/** The smallest size measured, a thumbnail, the first of {@link SIZES}, where the placement at its slowest inputs is measured. */
export const SMALLEST = [64, 36] as const;

/** The largest size measured, HD, the last of {@link SIZES}, whose cost a pixel the others' are compared with. */
const LARGEST = [1280, 720] as const;

/**
 * The image sizes measured, smallest first, each four times the pixels of the one before
 * (both sides doubled, 16:9): from a thumbnail to HD, the largest an instrumented render
 * and hash measure in well under a second.
 */
export const SIZES: readonly (readonly [number, number])[] = [
  SMALLEST,
  [320, 180],
  [640, 360],
  LARGEST,
];

/**
 * The image measured, the same in every run: the work of an image may depend on where the
 * square is in it (the display encoding's does, on its edges: {@link LAW_FROM}), so that
 * the counts are those of this one image.
 */
export const IMAGE = 7;

/**
 * The square measured: 60 images a second, a side of 39 322 / 65 536 of the height (the
 * matrix's), one sweep per 1001/1000 s, so that the image holds edges, inside and outside.
 */
export const SQUARE = { rate: [60, 1], side: 39_322, cycle: [1001, 1000] } as const;

/**
 * How far the cost per pixel at a size may be from the largest size's, in percent: the cost
 * of an image is proportional to its pixels, plus what an image costs once (setting the
 * render up), which is below 1.4% of the smallest size's (measured 2026-11-16: 88.19 against
 * 87.04 instructions a pixel for the render, 1373.82 against 1369.99 for render and hash).
 */
export const LINEAR_PERCENT = 2;

/**
 * The first size of {@link SIZES} each measurement's law holds from: every size, but the
 * display encoding from the second. Its cost per pixel depends on the image: a value of 0 or
 * 1 (outside or inside the square) is encoded at once, an edge pixel's partial coverage
 * through a bucket and a comparison or two, and the edges' share of the pixels falls as
 * 1 / height (the measured costs a pixel: `spec/benchmarks.md`, "The law: an image costs its
 * pixels"; the counts: `spec/visual-benchmark-baseline.json`).
 */
export const LAW_FROM: Readonly<Record<(typeof MEASURED)[number], number>> = { render: 0, "render and display": 1, "render and hash": 0 };

/** The tolerance of the comparison with the baseline, in percent: counts have no noise, so this decides which change needs a reviewed bless (spec/benchmarks.md). */
export const TOLERANCE_PERCENT = 2;

/** The name of the module's size in the reports and the baseline. */
export const MODULE_NAME = "visual module";

/** What is measured at each size: the render alone, then with the display encoding, then with the hash. */
export const MEASURED = ["render", "render and display", "render and hash"] as const;

/** What is measured at each size besides {@link MEASURED}: the square's placement in the image, whose cost the size does not change. */
export const PLACEMENT = "placement";

/** The name of the placement measured at its slowest inputs, {@link WORST}. */
export const WORST_PLACEMENT = "placement at its worst instant";

/**
 * The placement's slowest inputs a recorded search found (`spec/benchmarks.md`, "Visual
 * library"; finding M2c-16 of the first deep review of #35 step 21): the rate 2 971 215 073 /
 * 2 971 215 072, whose numerator is the Fibonacci number F47, and the cycle 4 294 967 295 /
 * 4 294 967 291, so that the elapsed cycles' numerator spans 128 bits and their denominator
 * 64; and image 2^64 − 1 − 7 939 588 362, whose remainder modulo the rate's numerator is F46,
 * so that reducing its instant takes Euclid's most steps for terms of 32 bits, and whose share
 * of a cycle spans 63 bits. The index is given as its low and high 32 bits. Its count does not
 * depend on the image's size (the same at 1×1, 64×36, 1280×720 and 16 384×2048, 2026-12-18).
 */
export const WORST = { rate: [2_971_215_073, 2_971_215_072], side: SQUARE.side, cycle: [4_294_967_295, 4_294_967_291], index: [650_346_229, 4_294_967_294] } as const;

/** The name of a measurement of `what` at `width` × `height`. */
export function sizeName(what: (typeof MEASURED)[number] | typeof PLACEMENT, width: number, height: number): string {
  return `${what} ${String(width)}x${String(height)}`;
}

/**
 * A fresh counted instance of `module` with `square` set up at `width` × `height`, not counted.
 * @throws {Error} when the module refuses the square.
 */
function setUp(module: WebAssembly.Module, width: number, height: number, square: { readonly rate: readonly [number, number]; readonly side: number; readonly cycle: readonly [number, number] }): ReturnType<typeof countedInstance> {
  const instance = countedInstance(module);
  const { rate, side, cycle } = square;
  if (call(instance.exports, "visual_setup", width, height, rate[0], rate[1], side, cycle[0], cycle[1]) !== 1) {
    throw new Error("the module refused the square");
  }
  return instance;
}

/**
 * Measures the visual module `wasm`: at each size, in a fresh instance with the square set
 * up (not counted), the instructions of rendering image {@link IMAGE}, of rendering it and
 * encoding it for display, then of rendering and hashing it, then of placing the square in
 * it ({@link PLACEMENT}, `visual_placement`); and the module's size, before
 * instrumentation.
 * @throws {Error} naming the benchmark that could not be measured.
 */
export function measure(wasm: Uint8Array): Measurement[] {
  const module = new WebAssembly.Module(instrument(wasm));
  const measurements: Measurement[] = [];
  for (const [width, height] of SIZES) {
    const render = sizeName("render", width, height);
    const { exports, counted } = forBenchmark(render, () => setUp(module, width, height, SQUARE));
    const rendered = forBenchmark(render, () => exact(counted(() => call(exports, "visual_render", IMAGE, 0))));
    const displayed = forBenchmark(sizeName("render and display", width, height), () => exact(counted(() => call(exports, "visual_display", IMAGE, 0))));
    const hashed = forBenchmark(sizeName("render and hash", width, height), () => exact(counted(() => call(exports, "visual_hash", IMAGE, 0, 1))));
    const placed = forBenchmark(sizeName(PLACEMENT, width, height), () => exact(counted(() => call(exports, "visual_placement", IMAGE, 0))));
    measurements.push(
      { name: render, value: rendered, unit: "instructions" },
      { name: sizeName("render and display", width, height), value: displayed, unit: "instructions" },
      { name: sizeName("render and hash", width, height), value: hashed, unit: "instructions" },
      { name: sizeName(PLACEMENT, width, height), value: placed, unit: "instructions" },
    );
  }
  const { exports: worst, counted: countedWorst } = forBenchmark(WORST_PLACEMENT, () => setUp(module, SMALLEST[0], SMALLEST[1], WORST));
  const worstPlaced = forBenchmark(WORST_PLACEMENT, () => exact(countedWorst(() => call(worst, "visual_placement", WORST.index[0], WORST.index[1]))));
  measurements.push({ name: WORST_PLACEMENT, value: worstPlaced, unit: "instructions" }, { name: MODULE_NAME, value: wasm.length, unit: "bytes" });
  return measurements;
}

/** The largest 32-bit term: an edge of every term of the search. */
const TOP = 4_294_967_295;

/** The largest image index, 2^64 − 1. */
const LAST_INDEX = 2n ** 64n - 1n;

/** The Fibonacci numbers F46 and F47, the 32-bit pair that takes Euclid's most steps. */
const [F46, F47] = [1_836_311_903n, 2_971_215_073n] as const;

/**
 * The search that found {@link WORST} (finding M2c-16 of the first deep review of #35 step
 * 21; `spec/benchmarks.md`, "Visual library"): every rate crossed with every cycle, the
 * module refusing some pairs, each at every index; then, at WORST's rate and cycle, the first
 * {@link PLACEMENT_SEARCH}.classIndices indices of WORST's class downward from the largest.
 * The rates and cycles: the matrix's own, the Fibonacci pairs, and the 32-bit edges; the
 * indices: the matrix's edges and those whose remainder modulo a Fibonacci rate's numerator
 * is the Fibonacci number below it, as M2c-16 derived for Euclid's most steps.
 */
export const PLACEMENT_SEARCH = {
  rates: [[1, 1], [24_000, 1001], [25, 1], [30_000, 1001], [60, 1], [144, 1], [1000, 1], [2_971_215_073, 2_971_215_072], [1_836_311_903, 1_134_903_170], [TOP, TOP - 1], [TOP, 1], [1, TOP], [TOP - 1, TOP], [4_294_967_291, 4_294_967_279]],
  cycles: [[1001, 1000], [1, 1], [TOP, TOP - 4], [TOP, 1], [1, TOP], [TOP, TOP - 1], [4_294_967_291, 4_294_967_279]],
  indices: [0n, 1n, 2n, 59n, 1_000_000n, LAST_INDEX, LAST_INDEX - 1_997_158_216n, 2n ** 63n, 2n ** 32n - 1n, ...[F47, F46].flatMap((numerator) => [0n, 1n, 2n].map((step) => LAST_INDEX - ((LAST_INDEX - F46) % numerator) - step * numerator))],
  classIndices: 400,
} as const;

/** The slowest placement a search found: its count, how many placements it counted, and where. */
export interface SlowestPlacement {
  /** The placement's instructions there. */
  readonly count: number;
  /** How many placements the search counted. */
  readonly runs: number;
  /** The rate's numerator and denominator. */
  readonly rate: readonly [number, number];
  /** The cycle's numerator and denominator. */
  readonly cycle: readonly [number, number];
  /** The image index. */
  readonly index: bigint;
}

/**
 * The indices of {@link WORST}'s class the search counts at its rate and cycle: those whose
 * remainder modulo F47 is F46, {@link PLACEMENT_SEARCH}.classIndices of them downward from the
 * largest below 2^64.
 * @returns The indices, largest first.
 */
export function worstClassIndices(): bigint[] {
  const top = LAST_INDEX - ((LAST_INDEX - F46) % F47);
  return Array.from({ length: PLACEMENT_SEARCH.classIndices }, (_unused, step) => top - BigInt(step) * F47);
}

/**
 * Runs {@link PLACEMENT_SEARCH} on the visual module `wasm`, each placement counted in an
 * instance set up at {@link SMALLEST} with {@link WORST}'s side, not counted: the slowest
 * placement found, the first of equal counts.
 * @throws {Error} When the module sets up no rate and cycle of the search, so that it counts
 * no placement.
 */
export function slowestPlacement(wasm: Uint8Array): SlowestPlacement {
  const module = new WebAssembly.Module(instrument(wasm));
  let slowest: Omit<SlowestPlacement, "runs"> | undefined;
  let runs = 0;
  const place = (rate: readonly [number, number], cycle: readonly [number, number], indices: readonly bigint[]): void => {
    const { exports, counted } = countedInstance(module);
    if (call(exports, "visual_setup", SMALLEST[0], SMALLEST[1], rate[0], rate[1], WORST.side, cycle[0], cycle[1]) !== 1) {
      return;
    }
    for (const index of indices) {
      const count = exact(counted(() => call(exports, "visual_placement", Number(index & 0xffff_ffffn), Number(index >> 32n))));
      runs += 1;
      if (slowest === undefined || count > slowest.count) {
        slowest = { count, rate, cycle, index };
      }
    }
  };
  for (const rate of PLACEMENT_SEARCH.rates) {
    for (const cycle of PLACEMENT_SEARCH.cycles) {
      place(rate, cycle, PLACEMENT_SEARCH.indices);
    }
  }
  place(WORST.rate, WORST.cycle, worstClassIndices());
  if (slowest === undefined) {
    throw new Error("placement search: the module set up no rate and cycle");
  }
  return { ...slowest, runs };
}

/** The pixels of {@link LARGEST}, the last of {@link SIZES}, whose count `linearityProblems` takes as the largest's. */
const LARGEST_PIXELS = LARGEST[0] * LARGEST[1];

/**
 * The law of the measurements: for each of {@link MEASURED}, the cost per
 * pixel at every size from {@link LAW_FROM}'s within {@link LINEAR_PERCENT} of the largest
 * size's. One problem a size that breaks it, or a size not measured, naming only the sizes
 * missing (the largest missing, the others are compared with nothing).
 */
export function linearityProblems(measurements: readonly Measurement[]): string[] {
  const values = new Map(measurements.map(({ name, value }) => [name, value]));
  const problems: string[] = [];
  for (const what of MEASURED) {
    const counts = SIZES.map(([width, height]) => values.get(sizeName(what, width, height)));
    const largest = values.get(sizeName(what, LARGEST[0], LARGEST[1]));
    SIZES.forEach(([width, height], at) => {
      const count = counts[at];
      const pixels = width * height;
      if (count === undefined) {
        problems.push(`${sizeName(what, width, height)}: not measured`);
      } else if (largest !== undefined && at >= LAW_FROM[what]) {
        // Compared exactly in integers: the same cost a pixel, the two products equal.
        const reference = BigInt(largest) * BigInt(pixels);
        const beyond = (BigInt(count) * BigInt(LARGEST_PIXELS) - reference) * 100n;
        const bound = reference * BigInt(LINEAR_PERCENT);
        if (beyond > bound || -beyond > bound) {
          problems.push(`${sizeName(what, width, height)}: ${String(count)} instructions for ${String(pixels)} pixels, ${String(largest)} for ${String(LARGEST_PIXELS)} at the largest size: not proportional to its pixels within ${String(LINEAR_PERCENT)}%`);
        }
      }
    });
  }
  return problems;
}

/**
 * The law of the placement: the square's placement in an image costs the same at every
 * size, the largest's ({@link PLACEMENT}: a few integer operations on its edges, whatever
 * the pixels; measured 2026-11-20: 681 instructions at every size of {@link SIZES} and at
 * 1×1 and 16 384×2048, for image {@link IMAGE}). One problem a size that costs otherwise, or
 * a size not measured, naming only the sizes missing.
 */
export function placementProblems(measurements: readonly Measurement[]): string[] {
  const values = new Map(measurements.map(({ name, value }) => [name, value]));
  const counts = SIZES.map(([width, height]) => values.get(sizeName(PLACEMENT, width, height)));
  const largest = counts.at(-1);
  return SIZES.flatMap(([width, height], at) => {
    const count = counts[at];
    if (count === undefined) {
      return [`${sizeName(PLACEMENT, width, height)}: not measured`];
    }
    // The largest size not measured is named once, at its own size: nothing to compare with.
    return largest === undefined || count === largest ? [] : [`${sizeName(PLACEMENT, width, height)}: ${String(count)} instructions, ${String(largest)} at the largest size: an image's placement costs the same at every size`];
  });
}

/**
 * The law of the placement at its slowest inputs ({@link WORST_PLACEMENT}): above the
 * placement's count at the largest size, so that the measurement reaches the long divisions,
 * and below rendering one column of the smallest image (its render's count over its
 * {@link SMALLEST} width, compared exactly in integers), the least work a render grows by,
 * where the placement's work is the same whatever the image. A ceiling of structure, behind
 * the baseline's ±{@link TOLERANCE_PERCENT}%, chosen after the placement's first measurement
 * at those inputs (`spec/benchmarks.md`). One problem a bound broken, or each count missing.
 */
export function worstPlacementProblems(measurements: readonly Measurement[]): string[] {
  const values = new Map(measurements.map(({ name, value }) => [name, value]));
  const worst = values.get(WORST_PLACEMENT);
  const placed = values.get(sizeName(PLACEMENT, LARGEST[0], LARGEST[1]));
  const render = values.get(sizeName("render", SMALLEST[0], SMALLEST[1]));
  const missing = [[WORST_PLACEMENT, worst], [sizeName(PLACEMENT, LARGEST[0], LARGEST[1]), placed], [sizeName("render", SMALLEST[0], SMALLEST[1]), render]] as const;
  const absent = missing.filter(([, value]) => value === undefined).map(([name]) => `${name}: not measured`);
  if (worst === undefined || placed === undefined || render === undefined) {
    return absent;
  }
  const problems: string[] = [];
  if (worst <= placed) {
    problems.push(`${WORST_PLACEMENT}: ${String(worst)} instructions, ${String(placed)} at image ${String(IMAGE)}: the slowest inputs must cost more`);
  }
  if (BigInt(worst) * BigInt(SMALLEST[0]) >= BigInt(render)) {
    problems.push(`${WORST_PLACEMENT}: ${String(worst)} instructions, not below a column of the smallest render (${String(render)} for ${String(SMALLEST[0])} columns)`);
  }
  return problems;
}

/** Every law of the visual benchmarks: {@link linearityProblems}, {@link placementProblems}, then {@link worstPlacementProblems}. */
export function visualLaws(measurements: readonly Measurement[]): string[] {
  return [...linearityProblems(measurements), ...placementProblems(measurements), ...worstPlacementProblems(measurements)];
}

/** The visual library's benchmarks, for the shared command. */
export const VISUAL_BENCHMARKS: Benchmarks = {
  baselineFile: "spec/visual-benchmark-baseline.json",
  moduleFile: "bindings/visual-wasm/dist/visual.wasm",
  packageName: PACKAGE_NAME,
  tolerancePercent: TOLERANCE_PERCENT,
  measure,
  laws: visualLaws,
};
