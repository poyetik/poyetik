// The timing logic of the bench page (harness.ts), which runs in a browser: what it renders,
// how many runs it times, and how, measured and mutated here while harness.ts only wires
// it to the page. The one place the bench page reads a clock (spec/benchmarks.md: wall
// times are asserted only as upper bounds, in the end-to-end tests).

/** A clock in milliseconds. */
export type Clock = () => number;

/** The page's clock: the only clock a test of the repository reads (CLAUDE.md, "Tests are deterministic"). */
export const PAGE_CLOCK: Clock = () => performance.now();

/** Frames per render quantum of Web Audio: what the engine renders at each call. */
const QUANTUM_FRAMES = 128;

/**
 * The number of runs `?runs=` asks in `search` (the page's `location.search`): 1 when absent.
 * @throws {RangeError} when it is not a positive whole number written in decimal.
 */
export function runsOf(search: string): number {
  const written = new URLSearchParams(search).get("runs");
  if (written === null) {
    return 1;
  }
  const runs = Number(written);
  if (!/^[1-9][0-9]*$/.test(written) || !Number.isSafeInteger(runs)) {
    throw new RangeError(`runs=${written} is not a positive whole number`);
  }
  return runs;
}

/** What {@link renderBlocks} needs of an engine: its channel count, its engine block, and rendering into buffers. */
export interface Renders {
  /** Its output channels. */
  readonly channels: number;
  /** The frames of each of its blocks, as its module gives them. */
  readonly blockSize: number;
  /** Renders the next frames into `outputs`, one per channel. */
  render(outputs: Float32Array[]): void;
}

/**
 * Renders `blocks` blocks of `engine`, of its own engine block, in render quanta of
 * {@link QUANTUM_FRAMES} frames, as Web Audio asks them, into one output per channel and at
 * least one. The engine renders a block when its first frame is output, so the frames of
 * `blocks` blocks render exactly `blocks` blocks. Gives the last quantum of its first output,
 * zeros when it renders none: what a test compares to show what was rendered. `before`, when
 * given, is called with each quantum's index before it renders ({@link stepper}).
 * @throws {RangeError} when the frames of `blocks` blocks are not a whole number of quanta.
 */
export function renderBlocks(engine: Renders, blocks: number, before?: (quantum: number) => void): Float32Array {
  const quanta = (blocks * engine.blockSize) / QUANTUM_FRAMES;
  if (!Number.isInteger(quanta) || quanta < 0) {
    throw new RangeError(`${String(blocks)} blocks of ${String(engine.blockSize)} frames are not a whole number of ${String(QUANTUM_FRAMES)}-frame quanta`);
  }
  const first = new Float32Array(QUANTUM_FRAMES);
  const outputs = [first, ...Array.from({ length: Math.max(1, engine.channels) - 1 }, () => new Float32Array(QUANTUM_FRAMES))];
  for (let quantum = 0; quantum < quanta; quantum += 1) {
    before?.(quantum);
    engine.render(outputs);
  }
  return first;
}

/** A parameter stepped, with no ramp, in the middle of each block, to each of its two values in turn: a box by its id, its parameter by its name. */
export interface StepsTo {
  /** The box, by its id in the patch. */
  readonly box: number;
  /** The parameter, by its name. */
  readonly name: string;
  /** The two values it steps to in turn, the first in block 0. */
  readonly values: readonly [number, number];
}

/**
 * The middle frame of each block of `blockSize` frames that falls in the render quantum
 * `quantum` ({@link QUANTUM_FRAMES} frames from frame `quantum · QUANTUM_FRAMES`), with
 * its block: none for a quantum inside a longer block but the one holding its middle.
 */
export function middlesOf(quantum: number, blockSize: number): { block: number; frame: bigint }[] {
  const start = quantum * QUANTUM_FRAMES;
  const middles: { block: number; frame: bigint }[] = [];
  // The first block whose middle is at or after the quantum's start, then each next one
  // while its middle is before the quantum's end.
  for (let block = Math.floor((start + blockSize / 2 - 1) / blockSize); block * blockSize + blockSize / 2 < start + QUANTUM_FRAMES; block += 1) {
    middles.push({ block, frame: BigInt(block * blockSize + blockSize / 2) });
  }
  return middles;
}

/**
 * What to call before each quantum ({@link renderBlocks}) so that `engine` steps `steps` in
 * the middle of each block of `blockSize` frames: its parameter resolved once, now, then a
 * step of no ramp stamped at the middle of each block of the quantum about to render, so
 * that no more than a quantum's steps are ever pending, however many blocks render.
 */
export function stepper<Handle>(engine: Stamps<Handle>, steps: StepsTo, blockSize: number): (quantum: number) => void {
  const handle = engine.param(steps.box, new TextEncoder().encode(steps.name));
  return (quantum) => {
    for (const { block, frame } of middlesOf(quantum, blockSize)) {
      engine.change(handle, frame, block % 2 === 0 ? steps.values[0] : steps.values[1], 0n);
    }
  };
}

/** A parameter's change to ramp to, stamped at frame 0 of a timed render: a box by its id, its parameter by its name, the value it ramps to. */
export interface RampTo {
  /** The box, by its id in the patch. */
  readonly box: number;
  /** The parameter, by its name. */
  readonly name: string;
  /** The value it ramps to. */
  readonly value: number;
}

/** What {@link stampRamp} needs of an engine: resolving a box's parameter to a handle, and stamping a change of it. */
export interface Stamps<Handle> {
  /** The handle of the parameter `name` (UTF-8) of the box `box`. */
  param(box: number, name: Uint8Array): Handle;
  /** Stamps a change of `handle` at the absolute frame `frame` to `value`, ramped over `ramp` microseconds. */
  change(handle: Handle, frame: bigint, value: number, ramp?: bigint): void;
}

/**
 * The shortest ramp, in whole microseconds, lasting at least `frames` frames at `rate` hertz:
 * stamped at frame 0, it drives each of them, however the engine rounds a duration to frames.
 * @throws {RangeError} when `frames` or `rate` is not a positive whole number.
 */
export function coveringRamp(frames: number, rate: number): bigint {
  if (!Number.isSafeInteger(frames) || frames < 1 || !Number.isSafeInteger(rate) || rate < 1) {
    throw new RangeError(`no ramp lasts ${String(frames)} frames at ${String(rate)} Hz: both are positive whole numbers`);
  }
  const per = BigInt(rate);
  return (BigInt(frames) * 1_000_000n + per - 1n) / per;
}

/** Stamps on `engine`, at frame 0, the ramp of `to` over `microseconds`. */
export function stampRamp<Handle>(engine: Stamps<Handle>, to: RampTo, microseconds: bigint): void {
  engine.change(engine.param(to.box, new TextEncoder().encode(to.name)), 0n, to.value, microseconds);
}

/** The time `action` takes by `clock`, in milliseconds. */
export function timed(clock: Clock, action: () => void): number {
  const start = clock();
  action();
  return clock() - start;
}

/**
 * Runs `once` one time as a warm-up (compiling the code), not counted, then `runs` times:
 * the times it returned.
 */
export function timeRuns(runs: number, once: () => number): number[] {
  once();
  return Array.from({ length: runs }, once);
}

/**
 * Times `runs` awaited runs of `action`, one after the other, each from its start to the
 * end of the promise it returns, by `clock`; `after` then receives its result, untimed.
 * A run that rejects rejects the whole.
 */
export async function timeEach<T>(runs: number, clock: Clock, action: () => Promise<T>, after: (result: T) => void): Promise<number[]> {
  const times: number[] = [];
  for (let run = 0; run < runs; run += 1) {
    const start = clock();
    const result = await action();
    times.push(clock() - start);
    after(result);
  }
  return times;
}

/**
 * The patch `text` (JSON) with a `dac~` added under the next id no box holds, its left inlet
 * fed by the first outlet of the box `box`: what a test listens to of a box whose patch
 * outputs nothing.
 * @throws {TypeError} when `text` is not a patch of boxes with numeric ids and cables, or holds no box `box`.
 */
export function watchedPatch(text: string, box: number): string {
  const patch: unknown = JSON.parse(text);
  const refused = new TypeError(`no box ${String(box)} to watch in ${text}`);
  if (patch === null || typeof patch !== "object") {
    throw refused;
  }
  const nodes: unknown = Reflect.get(patch, "nodes");
  const connections: unknown = Reflect.get(patch, "connections");
  if (!Array.isArray(nodes) || !Array.isArray(connections)) {
    throw refused;
  }
  const boxes: readonly unknown[] = nodes;
  const cables: readonly unknown[] = connections;
  const ids = boxes.map((node): unknown => (node !== null && typeof node === "object" ? Reflect.get(node, "id") : undefined));
  const numbers = ids.filter((found): found is number => typeof found === "number");
  if (numbers.length !== ids.length || !numbers.includes(box)) {
    throw refused;
  }
  const id = Math.max(...numbers) + 1;
  return JSON.stringify({ ...patch, nodes: [...boxes, { id, box: "dac~" }], connections: [...cables, { from: [box, 0], to: [id, 0] }] });
}
