// Driving an instrumented engine module through its exported interface (bindings/audio-wasm/src/
// ffi.rs), and reading how many WebAssembly instructions each call executed. The
// instrumented module computes exactly what the module computes (test/benchmarks/counter.test.ts
// renders every conformance case through both): only the counter is added.
import { NO_HANDLE, RAMP_GIVEN, boxId, explanation, nameFits, patchTooLarge, readExports, sampleRate, stamp, succeeded, type Exports } from "../ts/abi.ts";
import { RENDER_FORMATS, type RenderFormat } from "../ts/engine.ts";
import { COUNTER, instrument } from "@poyetik/wasm-build/instrument";

/**
 * Thrown when counting cannot go on: the instrumented module exports no counter, or one that
 * is not an i64; a patch longer than the module reads, or one the engine refuses; a
 * parameter or a change the engine refuses, with its words.
 */
export class CountError extends Error {
  /**
   * Describes what failed.
   * @param message What failed.
   * @param options The cause, when the failure comes from another error.
   */
  constructor(message: string, options?: ErrorOptions) {
    super(message, options);
    this.name = "CountError";
  }
}

/** A change of a box's parameter, as {@link CountedInstance.ramp} stamps it. */
export interface Change {
  /** The box, by its id in the patch. */
  readonly box: number;
  /** The parameter, by its name. */
  readonly name: string;
  /** The value it ramps to. */
  readonly value: number;
  /** The ramp's duration, in microseconds: a step when 0. */
  readonly microseconds: bigint;
  /** The absolute frame of the render it is stamped at: 0 when not given. */
  readonly frame?: bigint;
}

/** One instance of the instrumented engine module, with the counter it increments. */
export class CountedInstance {
  /** The counter of executed instructions. */
  readonly #counter: WebAssembly.Global;
  /** The engine's exports, read and checked as the engine reads them. */
  readonly #exports: Exports;

  /**
   * Instantiates the instrumented module and reads its interface as the engine does
   * (`readExports`: its version, and each function with its arity).
   * @param module The instrumented, compiled engine module.
   * @throws {CountError} when it does not export its counter.
   * @throws {ModuleError} when it is not an engine module of this interface.
   */
  constructor(module: WebAssembly.Module) {
    const { exports } = new WebAssembly.Instance(module, {});
    const counter = exports[COUNTER];
    if (!(counter instanceof WebAssembly.Global)) {
      throw new CountError(`the module does not export its counter "${COUNTER}"`);
    }
    this.#counter = counter;
    this.#exports = readExports(exports);
  }

  /** The instructions `action` executes in the module. */
  #counted(action: () => void): bigint {
    const before = this.#instructions();
    action();
    return this.#instructions() - before;
  }

  /** The counter's value. */
  #instructions(): bigint {
    const value: unknown = this.#counter.value;
    if (typeof value !== "bigint") {
      throw new CountError(`the counter "${COUNTER}" is not an i64`);
    }
    return value;
  }

  /**
   * Loads `patch` at `rate` hertz to render in `format` (parsing it and building its plan)
   * and returns the WebAssembly instructions `engine_input` and `engine_load` executed (the
   * copy of the patch into the module memory is JavaScript, not counted).
   * @throws {RangeError} when `rate` is not a whole number of hertz that fits 32 bits
   * ({@link sampleRate}), before the module sees it.
   * @throws {CountError} when the patch is longer than the module reads, before it is
   * written, with the engine's explanation when it refuses the patch, or when the counter is
   * not an i64.
   * @throws {ModuleError} when `engine_load` returns neither 1 nor 0, or the explanation of a
   * refusal lies outside the module memory.
   */
  load(patch: Uint8Array, rate: number, format: RenderFormat): bigint {
    const hertz = sampleRate(rate);
    const tooLarge = patchTooLarge(patch.length, this.#exports.maxPatchBytes());
    if (tooLarge !== undefined) {
      throw new CountError(`the engine refused the patch: ${tooLarge}`);
    }
    let loaded = 0;
    const instructions = this.#counted(() => {
      const address = this.#exports.input(patch.length);
      new Uint8Array(this.#exports.memory.buffer, address, patch.length).set(patch);
      loaded = this.#exports.load(hertz, RENDER_FORMATS.indexOf(format));
    });
    if (!succeeded("engine_load", loaded)) {
      throw new CountError(`the engine refused the patch: ${new TextDecoder().decode(explanation(this.#exports))}`);
    }
    return instructions;
  }

  /** The frames of every block the loaded engine renders (`engine_block_size`). */
  get blockSize(): number {
    return this.#exports.blockSize();
  }

  /**
   * Stamps `change` in the loaded render (`engine_param`, `engine_change`), uncounted: what a
   * block of a box driven by the change costs is counted by the blocks rendered after it.
   * @throws {RangeError} when its box is not a whole number that fits 32 bits, its frame or
   * duration not from 0 to 2^64 - 1, or its name longer than the longest patch the module
   * reads, each before anything is written into the module.
   * @throws {CountError} with the engine's explanation when it refuses the parameter or the
   * change.
   * @throws {ModuleError} when `engine_change` answers neither 1 nor 0, or the module places
   * its explanation outside its memory.
   */
  ramp(change: Change): void {
    const { name, value } = change;
    const box = boxId(change.box);
    const frame = stamp("frame", change.frame ?? 0n);
    const microseconds = stamp("ramp", change.microseconds);
    const bytes = new TextEncoder().encode(name);
    nameFits(bytes.length, this.#exports.maxPatchBytes());
    const address = this.#exports.input(bytes.length);
    new Uint8Array(this.#exports.memory.buffer, address, bytes.length).set(bytes);
    const handle = this.#exports.param(box);
    if (handle === NO_HANDLE) {
      throw new CountError(`the engine refused the parameter: ${new TextDecoder().decode(explanation(this.#exports))}`);
    }
    if (!succeeded("engine_change", this.#exports.change(handle, frame, value, RAMP_GIVEN, microseconds))) {
      throw new CountError(`the engine refused the change of ${name} of box ${String(box)} to ${String(value)}: ${new TextDecoder().decode(explanation(this.#exports))}`);
    }
  }

  /**
   * Renders `blocks` blocks and returns the instructions they executed.
   * @throws {RangeError} when `blocks` is not a whole number from 0.
   * @throws {CountError} when the counter is not an i64.
   */
  process(blocks: number): bigint {
    if (!Number.isInteger(blocks) || blocks < 0) {
      throw new RangeError(`a count of blocks is a whole number from 0, not ${String(blocks)}`);
    }
    return this.#counted(() => {
      for (let block = 0; block < blocks; block += 1) {
        this.#exports.process();
      }
    });
  }
}

/**
 * Instruments the engine module `wasm` and compiles it.
 * @throws {InstrumentError} when it cannot be instrumented.
 */
export function countedModule(wasm: Uint8Array): WebAssembly.Module {
  return new WebAssembly.Module(instrument(wasm));
}

/** An engine module as the benchmarks measure it: instrumented, and the size of its bytes. */
export interface CountedEngine {
  /** The engine module, instrumented and compiled. */
  readonly module: WebAssembly.Module;
  /** The size of the engine module as built (before instrumentation), in bytes. */
  readonly bytes: number;
}

/**
 * The engine module `wasm`, instrumented, with its size: both from the same bytes.
 * @throws {InstrumentError} when it cannot be instrumented.
 */
export function countedEngine(wasm: Uint8Array): CountedEngine {
  return { module: countedModule(wasm), bytes: wasm.length };
}
