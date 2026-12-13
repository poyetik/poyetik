// The benchmarks of the engine, counted in WebAssembly instructions (spec/benchmarks.md):
// what each measures, the baseline they are compared with, the tolerance, and the law that
// building a plan grows as n log n. Pure functions over a counted module, tested.
import { PRECISIONS, givenAsBinary32, parsePrecision, type Precision } from "../ts/engine.ts";
import { CountedInstance, CountError, type Change, type CountedEngine } from "./counter.ts";

/** A patch in the patch format, before it is written as JSON. */
interface Patch {
  /** The format version. */
  readonly format: 1;
  /** The boxes. */
  readonly nodes: readonly { readonly id: number; readonly box: string; readonly params?: Readonly<Record<string, number>> }[];
  /** The cables. */
  readonly connections: readonly { readonly from: readonly [number, number]; readonly to: readonly [number, number] }[];
}

/** What every box benchmark gives, steady or driven ({@link BoxBenchmark}). */
interface BoxSetting {
  /** The box type measured, as patches name it. */
  readonly box: string;
  /** The setting, in words: parameters, rate, connections. */
  readonly setting: string;
  /** The sample rate, in hertz. */
  readonly rate: number;
  /** A patch holding the box. */
  readonly patch: Patch;
  /** The same patch without it. */
  readonly without: Patch;
}

/** A box benchmark of its steady body: no parameter of it changes while it is counted. */
export interface Steady extends BoxSetting {
  /** Its kind. */
  readonly kind: "steady";
}

/** A box benchmark of its driven body: one of its parameters driven in every block counted. */
export interface Driven extends BoxSetting {
  /** Its kind. */
  readonly kind: "driven";
  /** How the parameter is driven: a ramp stamped at frame 0, or a step in the middle of each block. */
  readonly drive: Drive;
}

/**
 * The cost of one box at one setting: the instructions of {@link BLOCKS} blocks of a
 * patch holding it, minus those of the same blocks of the same patch without it. So it
 * counts the box's `process` and what the plan does for it each block (gathering its
 * inputs, copying its outputs), which is what a patch pays for it. Steady or driven by its
 * kind: a consumer that gives each benchmark its drive does not compile without the driven
 * kind (test/types/). The type does not hold a consumer that reads the patch alone, which
 * the steady and the driven kinds share: such a consumer would time a driven setting by its
 * steady body, and each timing of the suite is held instead by its own tests, the stamp
 * control of the bench page and the exact counts of each setting.
 */
export type BoxBenchmark = Steady | Driven;

/** How a driven benchmark drives its box: a ramp or steps, by its kind. */
export type Drive = ({ readonly kind: "ramp" } & Ramp) | ({ readonly kind: "steps" } & Steps);

/**
 * A parameter stepped, with no ramp, in the middle of each block of a benchmark's render
 * (frame `b · block + block / 2` of block `b`), to each of its two values in turn, starting
 * with the first: a change inside every block, which the engine renders by the box's driven
 * body however short its ramps are.
 */
export interface Steps {
  /** The box, by its id in the patch. */
  readonly box: number;
  /** The parameter, by its name. */
  readonly name: string;
  /** The two values it steps to in turn. */
  readonly values: readonly [number, number];
}

/**
 * A parameter's ramp stamped at frame 0 of a benchmark's render, before its counted blocks:
 * a ramp longer than {@link BLOCKS} blocks drives the box in every one of them.
 */
export type Ramp = Omit<Change, "frame">;

/** Blocks rendered per box benchmark: enough for every phase of a slow sine to vary its cost. */
export const BLOCKS = 64;

/**
 * Every box benchmark: each box type of the engine at representative settings (low and
 * high rates and frequencies, a constant sine; an output fed or not), and each box type with
 * parameters by its driven body too, a parameter ramped across every block. Adding a box type
 * adds its benchmarks here (spec/benchmarks.md, "Adding a benchmark"). The patches are
 * written out whole, so that each is read as it is.
 */
export const BOX_BENCHMARKS: readonly BoxBenchmark[] = [
  {
    kind: "steady",
    box: "osc~",
    setting: "440 Hz at 48 kHz",
    rate: 48_000,
    patch: { format: 1, nodes: [{ id: 1, box: "osc~", params: { frequency: 440 } }], connections: [] },
    without: { format: 1, nodes: [], connections: [] },
  },
  {
    kind: "steady",
    box: "osc~",
    setting: "1000 Hz at 8 kHz",
    rate: 8000,
    patch: { format: 1, nodes: [{ id: 1, box: "osc~", params: { frequency: 1000 } }], connections: [] },
    without: { format: 1, nodes: [], connections: [] },
  },
  {
    kind: "steady",
    box: "osc~",
    setting: "19999 Hz at 384 kHz",
    rate: 384_000,
    patch: { format: 1, nodes: [{ id: 1, box: "osc~", params: { frequency: 19_999 } }], connections: [] },
    without: { format: 1, nodes: [], connections: [] },
  },
  {
    kind: "steady",
    box: "osc~",
    setting: "0 Hz at 44.1 kHz",
    rate: 44_100,
    patch: { format: 1, nodes: [{ id: 1, box: "osc~", params: { frequency: 0 } }], connections: [] },
    without: { format: 1, nodes: [], connections: [] },
  },
  {
    kind: "driven",
    box: "osc~",
    setting: "440 Hz ramped to 880 Hz over its blocks at 48 kHz",
    rate: 48_000,
    patch: { format: 1, nodes: [{ id: 1, box: "osc~", params: { frequency: 440 } }], connections: [] },
    without: { format: 1, nodes: [], connections: [] },
    // 100 ms, past the {@link BLOCKS} blocks of 64 frames at its rate (its test asserts it).
    drive: { kind: "ramp", box: 1, name: "frequency", value: 880, microseconds: 100_000n },
  },
  {
    kind: "driven",
    box: "osc~",
    setting: "440 Hz ramped to 0 Hz over its blocks at 48 kHz",
    rate: 48_000,
    patch: { format: 1, nodes: [{ id: 1, box: "osc~", params: { frequency: 440 } }], connections: [] },
    without: { format: 1, nodes: [], connections: [] },
    // A ramp to or from 0 Hz is linear, not exponential (spec/measurements.md): its other curve.
    drive: { kind: "ramp", box: 1, name: "frequency", value: 0, microseconds: 100_000n },
  },
  {
    kind: "driven",
    box: "osc~",
    setting: "440 Hz stepped between 220 Hz and 880 Hz in the middle of each block at 48 kHz",
    rate: 48_000,
    patch: { format: 1, nodes: [{ id: 1, box: "osc~", params: { frequency: 440 } }], connections: [] },
    without: { format: 1, nodes: [], connections: [] },
    drive: { kind: "steps", box: 1, name: "frequency", values: [220, 880] },
  },
  {
    kind: "driven",
    box: "osc~",
    setting: "1000 Hz ramped to 3000 Hz over its blocks at 8 kHz",
    rate: 8000,
    patch: { format: 1, nodes: [{ id: 1, box: "osc~", params: { frequency: 1000 } }], connections: [] },
    without: { format: 1, nodes: [], connections: [] },
    // 600 ms, past the {@link BLOCKS} blocks of 64 frames at its rate (its test asserts it).
    drive: { kind: "ramp", box: 1, name: "frequency", value: 3000, microseconds: 600_000n },
  },
  {
    kind: "steady",
    box: "dac~",
    setting: "two inlets fed at 48 kHz",
    rate: 48_000,
    patch: {
      format: 1,
      nodes: [
        { id: 1, box: "osc~", params: { frequency: 440 } },
        { id: 2, box: "dac~" },
      ],
      connections: [
        { from: [1, 0], to: [2, 0] },
        { from: [1, 0], to: [2, 1] },
      ],
    },
    without: { format: 1, nodes: [{ id: 1, box: "osc~", params: { frequency: 440 } }], connections: [] },
  },
  {
    kind: "steady",
    box: "dac~",
    setting: "unconnected at 48 kHz",
    rate: 48_000,
    patch: { format: 1, nodes: [{ id: 1, box: "dac~" }], connections: [] },
    without: { format: 1, nodes: [], connections: [] },
  },
];

/**
 * The cost of the plan's own sums at one setting: the instructions of {@link BLOCKS} blocks
 * of a patch summing several terms into one place, minus those of the same boxes summing
 * one. So it counts what the plan does per block to add the terms up (the reduction order of
 * spec/engine-design.md, decision 28), which no box benchmark measures.
 */
export interface MixBenchmark {
  /** The setting, in words: what is summed, and the rate. */
  readonly setting: string;
  /** The sample rate, in hertz. */
  readonly rate: number;
  /** A patch summing several terms. */
  readonly patch: Patch;
  /** The same boxes, summing one term where the patch sums several. */
  readonly without: Patch;
}

/**
 * A patch of `oscillators` oscillators (ids 1 to `oscillators`, at different frequencies)
 * whose first `connected` feed the left inlet of one `dac~` (id 0).
 */
export function mixPatch(oscillators: number, connected: number): Patch {
  return {
    format: 1,
    nodes: [{ id: 0, box: "dac~" }, ...Array.from({ length: oscillators }, (_entry, index) => ({ id: index + 1, box: "osc~", params: { frequency: 100 + 37 * (index + 1) } }))],
    connections: Array.from({ length: connected }, (_entry, index) => ({ from: [index + 1, 0] as const, to: [0, 0] as const })),
  };
}

/** The mixing benchmark of `cables` cables into one inlet, minus one cable there. */
function cablesIntoOneInlet(cables: number): MixBenchmark {
  return { setting: `${String(cables)} cables into one inlet at 48 kHz`, rate: 48_000, patch: mixPatch(cables, cables), without: mixPatch(cables, 1) };
}

/**
 * Every mixing benchmark: cables into one inlet in each regime of the reduction order (2:
 * one addition; 3: a partial tree; 16: the full tree; 17: a lane of two terms), and two
 * output boxes on the same channels (whose difference also holds the second box's own
 * work, which `dac~`'s box benchmark measures).
 */
export const MIX_BENCHMARKS: readonly MixBenchmark[] = [
  cablesIntoOneInlet(2),
  cablesIntoOneInlet(3),
  cablesIntoOneInlet(16),
  cablesIntoOneInlet(17),
  {
    setting: "two output boxes fed by one oscillator at 48 kHz",
    rate: 48_000,
    patch: {
      format: 1,
      nodes: [
        { id: 1, box: "osc~", params: { frequency: 440 } },
        { id: 2, box: "dac~" },
        { id: 3, box: "dac~" },
      ],
      connections: [
        { from: [1, 0], to: [2, 0] },
        { from: [1, 0], to: [3, 0] },
      ],
    },
    without: {
      format: 1,
      nodes: [
        { id: 1, box: "osc~", params: { frequency: 440 } },
        { id: 2, box: "dac~" },
      ],
      connections: [{ from: [1, 0], to: [2, 0] }],
    },
  },
];

/**
 * The cost of playing one whole patch at one setting: the instructions of {@link BLOCKS}
 * blocks of it, nothing subtracted. So it counts everything the engine does each block,
 * the work every patch pays whatever its boxes included (the engine's and the plan's own
 * per-block work outside the boxes), which every box and mixing benchmark cancels by its
 * difference.
 */
export interface PatchBenchmark {
  /** The setting, in words: what the patch holds, and the rate. */
  readonly setting: string;
  /** The sample rate, in hertz. */
  readonly rate: number;
  /** The patch. */
  readonly patch: Patch;
}

/**
 * A patch of `outputs` output boxes, each fed by `oscillators` oscillators of its own: each
 * `dac~` is followed by its oscillators (ids counted from 1 in that order, each oscillator at
 * 100 Hz plus its id), all of them into its left inlet, the first also into its right. So
 * with three oscillators each, every left inlet sums three terms, and each output channel
 * sums one term per output box.
 */
export function summingPatch(outputs: number, oscillators: number): Patch {
  const group = oscillators + 1;
  const ids = Array.from({ length: outputs * group }, (_entry, index) => index + 1);
  const outputOf = (id: number): number => id - ((id - 1) % group);
  return {
    format: 1,
    nodes: ids.map((id) => (outputOf(id) === id ? { id, box: "dac~" } : { id, box: "osc~", params: { frequency: 100 + id } })),
    connections: ids
      .filter((id) => outputOf(id) !== id)
      .flatMap((id) => [{ from: [id, 0] as const, to: [outputOf(id), 0] as const }, ...(id === outputOf(id) + 1 ? [{ from: [id, 0] as const, to: [outputOf(id), 1] as const }] : [])]),
  };
}

/**
 * Every whole-patch benchmark: the empty patch, whose count is the engine's fixed cost of a
 * block (a per-block cost that every patch pays shows there whole), and a heavy summing
 * patch, 16 output boxes each fed by 3 oscillators (16 sums of three terms into the left
 * inlets, two output channels of 16 terms each), whose count shows a cost that grows with
 * the patch, by its boxes, its cables or its sums (spec/benchmarks.md, "What is measured").
 */
export const PATCH_BENCHMARKS: readonly PatchBenchmark[] = [
  { setting: "an empty patch at 48 kHz", rate: 48_000, patch: { format: 1, nodes: [], connections: [] } },
  { setting: "16 output boxes each fed by 3 oscillators at 48 kHz", rate: 48_000, patch: summingPatch(16, 3) },
];

/**
 * The precision the plans are built in: the default, given as binary32 as in the
 * `AudioWorklet`. Building a plan does the same work in both precisions but for the size of
 * its buffers.
 */
export const PLAN_PRECISION: Precision = "binary64";

/** The sample rate the plans are built at, in hertz. */
export const PLAN_RATE = 48_000;

/** The sizes of the plans built, in oscillators: each four times the previous. */
export const PLAN_SIZES: readonly number[] = [256, 1024, 4096, 16_384];

/**
 * A patch of `size` oscillators (ids 1 to `size`, at different frequencies) feeding the
 * two inlets of one `dac~` (id 0) in turn: `size + 1` boxes and `size` cables.
 */
export function planPatch(size: number): Patch {
  return {
    format: 1,
    nodes: [{ id: 0, box: "dac~" }, ...Array.from({ length: size }, (_entry, index) => ({ id: index + 1, box: "osc~", params: { frequency: 100 + (index % 1000) } }))],
    connections: Array.from({ length: size }, (_entry, index) => ({ from: [index + 1, 0] as const, to: [0, index % 2] as const })),
  };
}

/** The bytes of a patch. */
export function patchBytes(patch: Patch): Uint8Array {
  return new TextEncoder().encode(JSON.stringify(patch));
}

/** What one run of the benchmarks measured, in the shape of the baseline. */
export interface Counts {
  /**
   * Each box benchmark in each precision: box, precision, setting, whether it is driven (a
   * box type with parameters has driven settings, which `audio-boxes` holds to its registry)
   * and instructions.
   */
  readonly boxes: readonly { readonly box: string; readonly precision: Precision; readonly setting: string; readonly driven: boolean; readonly instructions: number }[];
  /** Each mixing benchmark in each precision: precision, setting and instructions. */
  readonly mixes: readonly { readonly precision: Precision; readonly setting: string; readonly instructions: number }[];
  /** Each whole-patch benchmark in each precision: precision, setting and instructions. */
  readonly patches: readonly { readonly precision: Precision; readonly setting: string; readonly instructions: number }[];
  /** Each plan built: its size in oscillators, and the instructions of loading it. */
  readonly plans: readonly { readonly oscillators: number; readonly instructions: number }[];
  /** The size of the engine module, in bytes: what a page downloads and compiles before it plays. */
  readonly moduleBytes: number;
}

/**
 * A count as a number, which JSON can hold exactly.
 * @throws {RangeError} when it is beyond 2^53 (or below -2^53, which no count reaches).
 */
export function exact(count: bigint): number {
  const value = Number(count);
  if (!Number.isSafeInteger(value)) {
    throw new RangeError(`a count of ${String(count)} instructions cannot be stored exactly`);
  }
  return value;
}

/**
 * Runs `work`, the measurement of the benchmark `name`, so that a failure names it.
 * @throws {CountError} naming the benchmark, with the words of what `work` threw (kept as
 * its cause).
 */
export function forBenchmark<T>(name: string, work: () => T): T {
  try {
    return work();
  } catch (error) {
    throw new CountError(`${name}: ${error instanceof Error ? error.message : String(error)}`, { cause: error });
  }
}

/** The drive of `benchmark`: null for a steady one. */
export function driveOf(benchmark: BoxBenchmark): Drive | null {
  switch (benchmark.kind) {
    case "steady":
      return null;
    case "driven":
      return benchmark.drive;
  }
}

/**
 * Stamps `drive` on `instance`, uncounted: a ramp at frame 0, or each step of {@link BLOCKS}
 * blocks at once (the engine holds them pending until their frames).
 * @throws {CountError} with the engine's explanation when it refuses the parameter or a change.
 * @throws {RangeError} when a change does not fit the interface ({@link CountedInstance.ramp}).
 * @throws {ModuleError} when the module answers outside its interface.
 */
function stampDrive(instance: CountedInstance, drive: Drive): void {
  switch (drive.kind) {
    case "ramp":
      instance.ramp({ box: drive.box, name: drive.name, value: drive.value, microseconds: drive.microseconds });
      return;
    case "steps": {
      const block = BigInt(instance.blockSize);
      for (const step of Array.from({ length: BLOCKS }, (_entry, index) => index)) {
        instance.ramp({ box: drive.box, name: drive.name, value: stepValue(drive.values, step), microseconds: 0n, frame: BigInt(step) * block + block / 2n });
      }
      return;
    }
  }
}

/**
 * A fresh instance of `patch` at `rate` hertz computed in `precision` and given as binary32,
 * as the `AudioWorklet` renders it, with `drive` stamped, uncounted, unless it is null
 * ({@link stampDrive}).
 * @throws {RangeError} when the rate is not a whole number of hertz that fits 32 bits, or a
 * change does not fit the interface.
 * @throws {CountError} when the module exports no counter or a counter that is not an i64,
 * or with the engine's explanation when it refuses the patch, a parameter or a change.
 * @throws {ModuleError} when the module is not an engine module of this interface, or
 * answers outside it.
 */
function drivenInstance(module: WebAssembly.Module, patch: Patch, rate: number, precision: Precision, drive: Drive | null): CountedInstance {
  const instance = new CountedInstance(module);
  instance.load(patchBytes(patch), rate, givenAsBinary32(precision));
  if (drive !== null) {
    stampDrive(instance, drive);
  }
  return instance;
}

/**
 * The instructions of {@link BLOCKS} blocks of `patch` in a fresh instance ({@link drivenInstance}).
 * @throws {RangeError} when the rate is not a whole number of hertz that fits 32 bits, or a
 * change does not fit the interface.
 * @throws {CountError} when the module exports no counter or a counter that is not an i64,
 * or with the engine's explanation when it refuses the patch, a parameter or a change.
 * @throws {ModuleError} when the module is not an engine module of this interface, or
 * answers outside it.
 */
function blocksOf(module: WebAssembly.Module, patch: Patch, rate: number, precision: Precision, drive: Drive | null): bigint {
  return drivenInstance(module, patch, rate, precision, drive).process(BLOCKS);
}

/**
 * The least instructions a driven frame adds to the steady body: it tunes, a division and a
 * floor at least (spec/benchmarks.md, "Measured design choices"), which the steady body
 * does once a block.
 */
export const DRIVEN_FRAME_FLOOR = 2n;

/**
 * The blocks, of the {@link BLOCKS} counted one by one, in which `benchmark`'s box is not
 * rendered by its driven body: those not dearer than the costliest block of the same patch
 * steady by {@link DRIVEN_FRAME_FLOOR} instructions a frame. Empty for a benchmark whose
 * drive lasts every block; a ramp that ends early leaves its last blocks, which a total
 * over the blocks cannot see.
 * @throws {RangeError} when the rate is not a whole number of hertz that fits 32 bits, or a
 * change does not fit the interface.
 * @throws {CountError} when the module exports no counter or a counter that is not an i64,
 * or with the engine's explanation when it refuses the patch, a parameter or a change.
 * @throws {ModuleError} when the module is not an engine module of this interface, or
 * answers outside it.
 */
export function undrivenBlocks(module: WebAssembly.Module, benchmark: BoxBenchmark, precision: Precision): number[] {
  const perBlock = (instance: CountedInstance): bigint[] => Array.from({ length: BLOCKS }, () => instance.process(1));
  const steady = perBlock(drivenInstance(module, benchmark.patch, benchmark.rate, precision, null));
  const driven = drivenInstance(module, benchmark.patch, benchmark.rate, precision, driveOf(benchmark));
  return undriven(steady, perBlock(driven), driven.blockSize);
}

/**
 * The indices of the blocks of `driven` (instructions per block) below the costliest block
 * of `steady` plus {@link DRIVEN_FRAME_FLOOR} instructions for each of the `blockSize`
 * frames of a block: those not rendered by a driven body. A block exactly at that floor is
 * driven. Counts are below 2^53, so they compare exactly as numbers.
 */
export function undriven(steady: readonly bigint[], driven: readonly bigint[], blockSize: number): number[] {
  const floor = BigInt(Math.max(...steady.map(Number))) + DRIVEN_FRAME_FLOOR * BigInt(blockSize);
  return driven.flatMap((count, block) => (count < floor ? [block] : []));
}

/** The value of `values` a step takes in block `block`: the first in even blocks, the second in odd ones. */
export function stepValue(values: readonly [number, number], block: number): number {
  return block % 2 === 0 ? values[0] : values[1];
}

/**
 * The instructions of `patch` minus those of `without`, both at `rate` in `precision`: the
 * cost of the benchmark `name`.
 * @throws {CountError} naming the benchmark when counting it fails, with the words of what failed, kept as its
 * cause: a patch longer than the module reads or one the engine refuses, a parameter or a
 * change the engine refuses or the interface cannot carry (a `RangeError`), a counter that
 * is not an i64, a module answering outside its interface (a `ModuleError`).
 * @throws {RangeError} naming it when the patch without it costs more than the patch holding it.
 */
function difference(module: WebAssembly.Module, benchmark: { readonly patch: Patch; readonly without: Patch; readonly rate: number }, drive: Drive | null, precision: Precision, name: string): number {
  const [holding, without] = forBenchmark(name, () => [blocksOf(module, benchmark.patch, benchmark.rate, precision, drive), blocksOf(module, benchmark.without, benchmark.rate, precision, null)]);
  const cost = holding - without;
  if (cost < 0n) {
    throw new RangeError(`${name}: the patch without it costs ${String(-cost)} instructions more than the patch holding it`);
  }
  return exact(cost);
}

/**
 * Where `names` first repeats a name, -1 when it does not: the comparison with the baseline
 * is by name, so a second benchmark of one name would hide the first.
 */
function firstRepeat(names: readonly string[]): number {
  return names.findIndex((name, index) => names.indexOf(name) !== index);
}

/**
 * Runs the benchmarks on a counted engine module: `boxes`, `mixes` then `patches` in every
 * precision (each benchmark in binary64 then in binary32), then plans of `sizes`, and takes
 * the size of the module.
 * @throws {RangeError} when two benchmarks have one name (box and setting, mixing setting,
 * whole-patch setting, plan size), or when a box or a mix costs less than nothing (the
 * patch without it costs more), naming it.
 * @throws {CountError} naming the benchmark when counting it fails, with the words of what failed, kept as its
 * cause: a patch longer than the module reads or one the engine refuses, a parameter or a
 * change the engine refuses or the interface cannot carry (a `RangeError`), a counter that
 * is not an i64, a module answering outside its interface (a `ModuleError`).
 */
export function measure(engine: CountedEngine, boxes: readonly BoxBenchmark[], mixes: readonly MixBenchmark[], patches: readonly PatchBenchmark[], sizes: readonly number[]): Counts {
  const { module } = engine;
  const names = [
    ...boxes.map((benchmark) => `${benchmark.box} ${benchmark.setting}`),
    ...mixes.map((benchmark) => `mixing ${benchmark.setting}`),
    ...patches.map((benchmark) => `playing ${benchmark.setting}`),
    ...sizes.map(planName),
  ];
  const repeated = names[firstRepeat(names)];
  if (repeated !== undefined) {
    throw new RangeError(`${repeated} is measured twice`);
  }
  return {
    boxes: boxes.flatMap((benchmark) =>
      PRECISIONS.map((precision) => {
        const drive = driveOf(benchmark);
        const entry = { box: benchmark.box, precision, setting: benchmark.setting, driven: drive !== null };
        return { ...entry, instructions: difference(module, benchmark, drive, precision, boxName(entry)) };
      }),
    ),
    mixes: mixes.flatMap((benchmark) =>
      PRECISIONS.map((precision) => {
        const entry = { precision, setting: benchmark.setting };
        return { ...entry, instructions: difference(module, benchmark, null, precision, mixName(entry)) };
      }),
    ),
    patches: patches.flatMap((benchmark) =>
      PRECISIONS.map((precision) => {
        const entry = { precision, setting: benchmark.setting };
        return { ...entry, instructions: exact(forBenchmark(patchName(entry), () => blocksOf(module, benchmark.patch, benchmark.rate, precision, null))) };
      }),
    ),
    plans: sizes.map((oscillators) => ({
      oscillators,
      instructions: exact(forBenchmark(planName(oscillators), () => new CountedInstance(module).load(patchBytes(planPatch(oscillators)), PLAN_RATE, givenAsBinary32(PLAN_PRECISION)))),
    })),
    moduleBytes: engine.bytes,
  };
}

/** A run of a benchmark on a counted module: the instructions it executes in a fresh instance. */
export type Run = (module: WebAssembly.Module) => bigint;

/**
 * What a benchmark runs: the run it counts, and, for a box or a mixing benchmark, the run of
 * the patch without what it measures, which its count subtracts (none for a whole patch or a
 * plan, counted alone).
 */
export interface Runs {
  /** The run it counts. */
  readonly counted: Run;
  /** The run it subtracts, if any. */
  readonly subtracted: Run | undefined;
}

/**
 * The runs of the benchmark of `boxes`, `mixes`, `patches` or plans of `sizes` whose name in
 * the reports is `name` (a precision included: `osc~ 440 Hz at 48 kHz in binary32`), the same
 * runs {@link measure} counts; undefined when none has that name, the engine module's size
 * included, which no run counts.
 */
export function runsOf(name: string, boxes: readonly BoxBenchmark[], mixes: readonly MixBenchmark[], patches: readonly PatchBenchmark[], sizes: readonly number[]): Runs | undefined {
  for (const precision of PRECISIONS) {
    const box = boxes.find((benchmark) => boxName({ box: benchmark.box, precision, setting: benchmark.setting }) === name);
    if (box !== undefined) {
      return { counted: (module) => blocksOf(module, box.patch, box.rate, precision, driveOf(box)), subtracted: (module) => blocksOf(module, box.without, box.rate, precision, null) };
    }
    const mix = mixes.find((benchmark) => mixName({ precision, setting: benchmark.setting }) === name);
    if (mix !== undefined) {
      return { counted: (module) => blocksOf(module, mix.patch, mix.rate, precision, null), subtracted: (module) => blocksOf(module, mix.without, mix.rate, precision, null) };
    }
    const patch = patches.find((benchmark) => patchName({ precision, setting: benchmark.setting }) === name);
    if (patch !== undefined) {
      return { counted: (module) => blocksOf(module, patch.patch, patch.rate, precision, null), subtracted: undefined };
    }
  }
  const size = sizes.find((oscillators) => planName(oscillators) === name);
  return size === undefined ? undefined : { counted: (module) => new CountedInstance(module).load(patchBytes(planPatch(size)), PLAN_RATE, givenAsBinary32(PLAN_PRECISION)), subtracted: undefined };
}

/** The name of a box benchmark in the reports: `osc~ 440 Hz at 48 kHz in binary32`. */
export function boxName(entry: { readonly box: string; readonly precision: Precision; readonly setting: string }): string {
  return `${entry.box} ${entry.setting} in ${entry.precision}`;
}

/** The name of a mixing benchmark in the reports: `mixing 2 cables into one inlet at 48 kHz in binary32`. */
export function mixName(entry: { readonly precision: Precision; readonly setting: string }): string {
  return `mixing ${entry.setting} in ${entry.precision}`;
}

/** The name of a whole-patch benchmark in the reports: `playing an empty patch at 48 kHz in binary32`. */
export function patchName(entry: { readonly precision: Precision; readonly setting: string }): string {
  return `playing ${entry.setting} in ${entry.precision}`;
}

/** The name of a plan benchmark in the reports: `loading a plan of 256 oscillators`. */
export function planName(oscillators: number): string {
  return `loading a plan of ${String(oscillators)} oscillators`;
}

/** Every benchmark of `counts`, by name, with its instructions. */
function named(counts: Counts): Map<string, number> {
  return new Map([
    ...counts.boxes.map((entry): [string, number] => [boxName(entry), entry.instructions]),
    ...counts.mixes.map((entry): [string, number] => [mixName(entry), entry.instructions]),
    ...counts.patches.map((entry): [string, number] => [patchName(entry), entry.instructions]),
    ...counts.plans.map((entry): [string, number] => [planName(entry.oscillators), entry.instructions]),
  ]);
}

/** A change in percent with two decimals, signed when it is not zero: `+2.10`, `-0.50`, `0.00`. */
export function signedPercent(change: number): string {
  return `${change > 0 ? "+" : ""}${change.toFixed(2)}`;
}

/**
 * The problem of `name` measuring `value` `unit` against `reference`, beyond `tolerance`
 * percent of it either way; none within it.
 */
function moved(name: string, value: number, reference: number, unit: string, tolerance: number): string[] {
  if (Math.abs(value - reference) * 100 <= reference * tolerance) {
    return [];
  }
  const change = signedPercent(((value - reference) * 100) / reference);
  return [`${name}: ${String(value)} ${unit}, baseline ${String(reference)} (${change}%, beyond ±${String(tolerance)}%)`];
}

/**
 * What differs between `measured` and `baseline` beyond `tolerance` percent of the
 * baseline, in either direction (a cost that fell is a baseline to bless, so that it
 * stays tight), the size of the engine module included, and every benchmark found in only
 * one of them. Empty when they agree.
 */
export function regressions(measured: Counts, baseline: Counts, tolerance: number): string[] {
  const now = named(measured);
  const before = named(baseline);
  const problems: string[] = [];
  for (const [name, instructions] of now) {
    const reference = before.get(name);
    if (reference === undefined) {
      problems.push(`${name}: ${String(instructions)} instructions, not in the baseline`);
    } else {
      problems.push(...moved(name, instructions, reference, "instructions", tolerance));
    }
  }
  for (const name of before.keys()) {
    if (!now.has(name)) {
      problems.push(`${name}: in the baseline, measured by no benchmark`);
    }
  }
  return [...problems, ...moved(MODULE_NAME, measured.moduleBytes, baseline.moduleBytes, "bytes", tolerance)];
}

/** The name of the engine module's size in the reports. */
export const MODULE_NAME = "engine module";

/**
 * Where the cost of building plans grows faster than n log n: for each plan and the next
 * larger one, the ratio of their costs must not exceed the ratio of n log2 n. A cost
 * a·n log n + b·n + c with non-negative terms always passes; a quadratic term fails as
 * soon as it dominates. The law holds only for plans of 2 oscillators or more (n log n is 0
 * at 1), each costing something, in increasing size: a plan outside that is a problem too,
 * never a vacuous pass.
 */
export function nLogNProblems(plans: Counts["plans"]): string[] {
  const problems: string[] = [];
  const growth = (size: number): number => size * Math.log2(size);
  let smaller: Counts["plans"][number] | undefined;
  for (const larger of plans) {
    if (larger.oscillators < 2 || larger.instructions === 0) {
      problems.push(`the n log n law needs plans of 2 oscillators or more that cost something: ${planName(larger.oscillators)} costs ${String(larger.instructions)} instructions`);
    } else if (smaller !== undefined && larger.oscillators <= smaller.oscillators) {
      problems.push(`the n log n law needs plans in increasing size: ${String(larger.oscillators)} oscillators after ${String(smaller.oscillators)}`);
    } else if (smaller !== undefined) {
      const allowed = growth(larger.oscillators) / growth(smaller.oscillators);
      if (larger.instructions / smaller.instructions > allowed) {
        problems.push(
          `building plans grows faster than n log n: from ${String(smaller.instructions)} to ${String(larger.instructions)} instructions, ${String(smaller.oscillators)} to ${String(larger.oscillators)} oscillators, at most ${allowed.toFixed(3)} times more`,
        );
      }
    }
    smaller = larger;
  }
  return problems;
}

/** Thrown when a benchmark file is malformed: one line naming what is wrong. */
export class BenchmarkFileError extends Error {
  /**
   * Describes what is wrong.
   * @param message What is wrong.
   */
  constructor(message: string) {
    super(message);
    this.name = "BenchmarkFileError";
  }
}

/**
 * Whether `value` is a JSON object with exactly the own keys `keys`, in any order: any other
 * key is refused, `__proto__` included (which `JSON.parse` makes an own key). A list has
 * only indices, never `keys`, which are names.
 */
function hasExactly(value: unknown, keys: readonly string[]): value is Record<string, unknown> {
  return value instanceof Object && Object.keys(value).sort().join() === [...keys].sort().join();
}

/** Whether `value` is a whole number of instructions JSON holds exactly. */
function isCount(value: unknown): value is number {
  return Number.isSafeInteger(value) && Number(value) >= 0;
}

/**
 * Reads a baseline (spec/benchmark-baseline.json), refusing anything but its exact shape.
 * @throws {BenchmarkFileError} naming what is wrong.
 */
export function parseBaseline(text: string): Counts {
  let json: unknown;
  try {
    json = JSON.parse(text);
  } catch (error) {
    throw new BenchmarkFileError(`not JSON: ${String(error)}`);
  }
  if (
    !hasExactly(json, ["boxes", "mixes", "patches", "plans", "module_bytes"]) ||
    !Array.isArray(json["boxes"]) ||
    !Array.isArray(json["mixes"]) ||
    !Array.isArray(json["patches"]) ||
    !Array.isArray(json["plans"]) ||
    !isCount(json["module_bytes"])
  ) {
    throw new BenchmarkFileError('expected {"boxes": [...], "mixes": [...], "patches": [...], "plans": [...], "module_bytes": <whole>}');
  }
  const moduleBytes = json["module_bytes"];
  const boxes = json["boxes"].map((entry: unknown, index) => {
    if (
      !hasExactly(entry, ["box", "precision", "setting", "driven", "instructions"]) ||
      typeof entry["box"] !== "string" ||
      typeof entry["setting"] !== "string" ||
      typeof entry["driven"] !== "boolean" ||
      !isCount(entry["instructions"])
    ) {
      throw new BenchmarkFileError(`boxes[${String(index)}] is not {"box", "precision", "setting", "driven", "instructions"} with a whole count and whether it is driven`);
    }
    return { box: entry["box"], precision: precisionOf(entry["precision"], `boxes[${String(index)}]`), setting: entry["setting"], driven: entry["driven"], instructions: entry["instructions"] };
  });
  const mixes = json["mixes"].map((entry: unknown, index) => settingEntry(entry, `mixes[${String(index)}]`));
  const patches = json["patches"].map((entry: unknown, index) => settingEntry(entry, `patches[${String(index)}]`));
  const plans = json["plans"].map((entry: unknown, index) => {
    if (!hasExactly(entry, ["oscillators", "instructions"]) || !isCount(entry["oscillators"]) || !isCount(entry["instructions"])) {
      throw new BenchmarkFileError(`plans[${String(index)}] is not {"oscillators", "instructions"} with whole numbers`);
    }
    return { oscillators: entry["oscillators"], instructions: entry["instructions"] };
  });
  for (const [section, names] of [
    ["boxes", boxes.map(boxName)],
    ["mixes", mixes.map(mixName)],
    ["patches", patches.map(patchName)],
    ["plans", plans.map((entry) => planName(entry.oscillators))],
  ] as const) {
    const index = firstRepeat(names);
    const repeated = names[index];
    if (repeated !== undefined) {
      throw new BenchmarkFileError(`${section}[${String(index)}] repeats "${repeated}"`);
    }
  }
  return { boxes, mixes, patches, plans, moduleBytes };
}

/**
 * Reads an entry of a section that names its benchmark by precision and setting (`mixes`,
 * `patches`), the entry at `where`.
 * @throws {BenchmarkFileError} naming it when it is not that shape with a whole count.
 */
function settingEntry(entry: unknown, where: string): Counts["mixes"][number] {
  if (!hasExactly(entry, ["precision", "setting", "instructions"]) || typeof entry["setting"] !== "string" || !isCount(entry["instructions"])) {
    throw new BenchmarkFileError(`${where} is not {"precision", "setting", "instructions"} with a whole count`);
  }
  return { precision: precisionOf(entry["precision"], where), setting: entry["setting"], instructions: entry["instructions"] };
}

/**
 * The precision `written` names, for the entry at `where`.
 * @throws {BenchmarkFileError} when it names none.
 */
function precisionOf(written: unknown, where: string): Precision {
  const precision = parsePrecision(written);
  if (precision === undefined) {
    throw new BenchmarkFileError(`${where}.precision is not one of ${PRECISIONS.join(", ")}`);
  }
  return precision;
}

/** Writes a baseline as its file holds it: two-space indents, a final line break. */
export function formatBaseline(counts: Counts): string {
  return `${JSON.stringify({ boxes: counts.boxes, mixes: counts.mixes, patches: counts.patches, plans: counts.plans, module_bytes: counts.moduleBytes }, null, 2)}\n`;
}

/** The browser engines the construction of the engine processor is timed on, as Playwright names them. */
export const BROWSERS = ["chromium", "firefox", "webkit"] as const;

/** A browser engine of {@link BROWSERS}. */
export type Browser = (typeof BROWSERS)[number];

/** How a wall time is bounded in each browser engine: measured, then multiplied by a margin. */
export interface Timing {
  /** Times taken per browser engine and run. */
  readonly runs: number;
  /** The factor between the slowest time measured and the bound. */
  readonly margin: number;
  /** Where and when the measured values were taken. */
  readonly measuredOn: string;
  /** The slowest of the times measured, per browser engine, in milliseconds. */
  readonly measuredMaxMs: Readonly<Record<Browser, number>>;
}

/** The thresholds of the benchmarks (spec/benchmark-thresholds.json), derived in spec/benchmarks.md. */
export interface Thresholds {
  /** How far, in percent of the baseline, an instruction count may move either way: positive, below 100. */
  readonly tolerancePercent: number;
  /** How the construction of the engine processor is bounded. */
  readonly construction: Timing;
  /**
   * How the wall time of rendering each box benchmark in each precision is bounded: the
   * time of `blocks` blocks of the patch holding the box, every time.
   */
  readonly boxes: Timing & {
    /** Blocks rendered per time taken. */
    readonly blocks: number;
  };
}

/** Whether `value` is a positive, finite number. */
function isPositive(value: unknown): value is number {
  return Number.isFinite(value) && Number(value) > 0;
}

/**
 * Reads a timing of the thresholds file: `keys` exactly, `runs` (whole, positive), `margin`
 * (positive), `measured_on` (text) and `measured_max_ms` (positive, one per browser engine).
 * @throws {BenchmarkFileError} with `shape` when the timing is malformed, or naming the
 * browser engine whose time is.
 */
function parseTiming(value: unknown, keys: readonly string[], shape: string): Timing {
  if (!hasExactly(value, keys) || !isCount(value["runs"]) || value["runs"] === 0 || !isPositive(value["margin"]) || typeof value["measured_on"] !== "string") {
    throw new BenchmarkFileError(shape);
  }
  const measured = value["measured_max_ms"];
  if (!hasExactly(measured, BROWSERS)) {
    throw new BenchmarkFileError(`expected "measured_max_ms" with exactly ${BROWSERS.join(", ")}`);
  }
  const read = (browser: Browser): number => {
    const time = measured[browser];
    if (!isPositive(time)) {
      throw new BenchmarkFileError(`"measured_max_ms"."${browser}" is not a positive number`);
    }
    return time;
  };
  return {
    runs: value["runs"],
    margin: value["margin"],
    measuredOn: value["measured_on"],
    measuredMaxMs: { chromium: read("chromium"), firefox: read("firefox"), webkit: read("webkit") },
  };
}

/** The keys of a timing of the thresholds file. */
const TIMING = ["runs", "margin", "measured_on", "measured_max_ms"] as const;

/**
 * Reads the thresholds file, refusing anything but its exact shape.
 * @throws {BenchmarkFileError} naming what is wrong.
 */
export function parseThresholds(text: string): Thresholds {
  let json: unknown;
  try {
    json = JSON.parse(text);
  } catch (error) {
    throw new BenchmarkFileError(`not JSON: ${String(error)}`);
  }
  // Below 100: a count cannot fall by 100% or more, so a wider tolerance could never refuse
  // a fall (spec/benchmarks.md, "Derivation").
  if (!hasExactly(json, ["tolerance_percent", "construction", "boxes"]) || !isPositive(json["tolerance_percent"]) || json["tolerance_percent"] >= 100) {
    throw new BenchmarkFileError('expected {"tolerance_percent": <positive, below 100>, "construction": {...}, "boxes": {...}}');
  }
  const construction = parseTiming(
    json["construction"],
    TIMING,
    'expected "construction": {"runs": <whole, positive>, "margin": <positive>, "measured_on": <text>, "measured_max_ms": {...}}',
  );
  const boxesShape = 'expected "boxes": {"blocks": <whole, positive>, "runs": <whole, positive>, "margin": <positive>, "measured_on": <text>, "measured_max_ms": {...}}';
  const boxes = json["boxes"];
  const timing = parseTiming(boxes, ["blocks", ...TIMING], boxesShape);
  const blocks: unknown = Reflect.get(Object(boxes), "blocks");
  if (!isCount(blocks) || blocks === 0) {
    throw new BenchmarkFileError(boxesShape);
  }
  return { tolerancePercent: json["tolerance_percent"], construction, boxes: { ...timing, blocks } };
}

/** The bound of a timing in `browser`, in whole milliseconds: the slowest time measured times the margin, rounded up. */
export function timingBoundMs(timing: Timing, browser: Browser): number {
  return Math.ceil(timing.measuredMaxMs[browser] * timing.margin);
}

/** The bound of the construction of the engine processor in `browser`, in whole milliseconds. */
export function constructionBoundMs(thresholds: Thresholds, browser: Browser): number {
  return timingBoundMs(thresholds.construction, browser);
}

/** The bound of rendering one box benchmark in one precision in `browser`, in whole milliseconds. */
export function boxBoundMs(thresholds: Thresholds, browser: Browser): number {
  return timingBoundMs(thresholds.boxes, browser);
}
