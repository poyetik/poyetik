// Reading the exported interface of the engine module (bindings/audio-wasm/src/ffi.rs): its
// memory, its version and each function with its arity, checked once, and the rules of its
// arguments and answers that both of its readers share (a stamp's range, a box id's width,
// a name's and a patch's length, the refused handle, the ramp flags). The engine (engine.ts)
// and the benchmarks' counted instance (benchmarks/counter.ts) both drive the module through
// them, so that a change of those fails both the same way; each still writes its own call
// sequence.

/** The handle `engine_param` answers when it refuses: never a parameter's. */
export const NO_HANDLE = 0xff_ff_ff_ff;

/** The flag of `engine_change` for a change over its parameter's own ramp. */
export const RAMP_OWN = 0;

/** The flag of `engine_change` for a change over the ramp it gives. */
export const RAMP_GIVEN = 1;

/**
 * The largest frame and ramp a change takes, 2^64 - 1: each is a `u64` of the C interface
 * (`engine_change`), which a larger BigInt would reach wrapped.
 */
export const MAX_STAMP = 0xff_ff_ff_ff_ff_ff_ff_ffn;

/**
 * Checks that `value`, the `what` of a change, is a `u64` of the C interface.
 * @throws {RangeError} when it is negative or above {@link MAX_STAMP}.
 */
export function stamp(what: string, value: bigint): bigint {
  if (value < 0n || value > MAX_STAMP) {
    throw new RangeError(`the ${what} of a change must be from 0 to 2^64 - 1, not ${String(value)}`);
  }
  return value;
}

/**
 * Checks that `box` is a box id the C interface carries, a `u32`.
 * @throws {RangeError} when it is not a whole number that fits 32 bits.
 */
export function boxId(box: number): number {
  if (!Number.isInteger(box) || box < 0 || box > 0xff_ff_ff_ff) {
    throw new RangeError(`a box id must be a whole number that fits 32 bits, not ${String(box)}`);
  }
  return box;
}

/**
 * Checks that `rate` is a sample rate the C interface carries, a `u32` of hertz: the one rule
 * of every loader of the module, so that no rate reaches it through a conversion that would
 * render another rate than the one asked.
 * @throws {RangeError} when it is not a whole number that fits 32 bits.
 */
export function sampleRate(rate: number): number {
  if (!Number.isInteger(rate) || rate < 0 || rate > 0xff_ff_ff_ff) {
    throw new RangeError(`the sample rate must be a whole number of hertz, not ${String(rate)}`);
  }
  return rate;
}

/**
 * Checks that a parameter name of `length` bytes fits the input buffer, at most `max` bytes
 * (`engine_max_patch_bytes`): checked before it is written, since the memory it would grow is
 * never given back.
 * @throws {RangeError} when it is longer.
 */
export function nameFits(length: number, max: number): void {
  if (length > max) {
    throw new RangeError(`a parameter name must be at most ${String(max)} bytes, not ${String(length)}`);
  }
}

/** Why a patch of `length` bytes is refused before it is written, longer than `max` (`engine_max_patch_bytes`); none when it fits. */
export function patchTooLarge(length: number, max: number): string | undefined {
  return length > max ? `patch too large: ${String(length)} bytes (at most ${String(max)})` : undefined;
}

/** A function exported by the module, without arguments. */
type Exported0 = () => number;

/** A function exported by the module, with one argument. */
type Exported1 = (value: number) => number;

/** A function exported by the module, with two arguments. */
type Exported2 = (first: number, second: number) => number;

/** A function exported by the module, with four arguments. */
type Exported4 = (first: number, second: number, third: number, fourth: number) => number;

/**
 * The function exported by the module that stamps a change (`engine_change`): a handle, an
 * absolute frame (a BigInt, the module's `u64`), a value, a ramp flag and a ramp in
 * microseconds (a BigInt, the module's `u64`).
 */
type ExportedChange = (handle: number, frame: bigint, value: number, ramped: number, ramp: bigint) => number;

/** A function exported by the module, with seven arguments. */
type Exported7 = (first: number, second: number, third: number, fourth: number, fifth: number, sixth: number, seventh: number) => number;

/** The exports of the engine module. */
export interface Exports {
  /** The module memory: every address the functions return points into it, and it may grow at any call. */
  readonly memory: WebAssembly.Memory;
  /** `engine_input(len)`: makes the input buffer `len` bytes long and returns its address; 0 (null) above `engine_max_patch_bytes()`, which the caller refuses first. */
  readonly input: Exported1;
  /** `engine_load(rate, format)`: loads the patch in the input buffer at `rate` hertz, rendering in the format of code `format` (its index in `RENDER_FORMATS` of `engine.ts`); 1 on success, 0 on failure. */
  readonly load: Exported2;
  /** `engine_message_ptr()`: the address of the UTF-8 explanation of the last failed call. */
  readonly messagePtr: Exported0;
  /** `engine_message_len()`: the length in bytes of that explanation; 0 after a success. */
  readonly messageLen: Exported0;
  /** `engine_channels()`: the number of output channels of the loaded patch. */
  readonly channels: Exported0;
  /** `engine_block_size()`: the number of frames of every block the engine renders. */
  readonly blockSize: Exported0;
  /** `engine_process()`: renders the next block and returns the byte address of its planar samples. */
  readonly process: Exported0;
  /** `engine_max_patch_bytes()`: the longest patch the engine reads, in bytes; a longer one is refused before it is copied in. */
  readonly maxPatchBytes: Exported0;
  /** `engine_subnormals()`: what the arithmetic of the calling thread does with subnormals, observed now, as four bits (see `subnormalArithmetic` in `engine.ts`). */
  readonly subnormals: Exported0;
  /** `engine_replaced()`: the byte address of four little-endian `u32` words, what the output stage replaced since the load: the count (saturating at 2^32 - 1), the low then the high 32 bits of the frame of the first, its channel; zeros while none was. */
  readonly replaced: Exported0;
  /** `engine_output(mode, maximum_lookahead, detector, ceiling, lookahead, release, adaptivity)`: sets the output stage every later load builds (a fresh instance builds a raw one, which is therefore never set), the mode of code `mode` (its index in `OUTPUT_MODES` of `engine.ts`), and for a limited one the maximum lookahead in milliseconds, the detector of code `detector` (its index in `DETECTORS`) and the limiter's settings, the lookahead checked against the maximum in the same call (refused for an unknown mode or detector, a value out of its range, and a lookahead above the maximum); 1 on success, 0 on failure. */
  readonly output: Exported7;
  /** `engine_limiter(ceiling, lookahead, release, adaptivity)`: changes the loaded engine's limiter, live only (refused when none is loaded or its stage is raw, for a value out of its range, and for a lookahead above its maximum); 1 on success, 0 on failure. */
  readonly limiter: Exported4;
  /** `engine_protect(protected)`: switches the loaded engine's limiter toward protected (1) or raw (0), by a crossfade (refused when none is loaded or its stage is raw, when its stage is protected and told raw, and for a code other than 0 or 1); 1 on success, 0 on failure. */
  readonly protect: Exported1;
  /** `engine_latency()`: the latency of the loaded engine's output stage, in frames; 0 when it is raw. */
  readonly latency: Exported0;
  /**
   * `engine_lookahead_pending()`: 1 when the loaded engine's limiter has a lookahead pending
   * (from the set until the limiter's next rest, the next frame when it is at rest, else `K`
   * frames after the later of its last need and a release or an adaptivity of another pace
   * set since: `spec/engine-design.md`, decision 12), 0 when not, or when none is loaded or
   * its stage is built raw, without a limiter.
   */
  readonly lookaheadPending: Exported0;
  /**
   * `engine_param(node)`: resolves the parameter named by the input buffer (UTF-8, written
   * through `engine_input`) of the box `node` of the loaded patch into its handle, the same
   * for the same parameter until the next load; 2^32 - 1 when refused (no engine loaded, a
   * name that is not UTF-8, no such box or parameter, every handle of the instance given).
   */
  readonly param: Exported1;
  /**
   * `engine_change(handle, frame, value, ramped, ramp)`: stamps `value` for the parameter of
   * handle `handle` at the absolute frame `frame` of the loaded engine's render, ramping over
   * `ramp` microseconds when `ramped` is 1, over its parameter's own ramp when it is 0, queued
   * until the block it acts in (refused when none is loaded, for a handle not given for the
   * loaded patch, a flag other than 0 or 1, and a full queue); 1 when queued, 0 when refused.
   */
  readonly change: ExportedChange;
}

/**
 * The identity and version of the exported interface this code drives (`ABI_VERSION` in
 * `ffi.rs`): "PY" in the high 16 bits, version 6 in the low 16 bits.
 */
export const ABI_VERSION = 0x5059_0006;

/** The names of every function the engine module exports, in the order `ffi.rs` declares them. */
export const FUNCTIONS = [
  "engine_abi_version",
  "engine_input",
  "engine_load",
  "engine_message_ptr",
  "engine_message_len",
  "engine_channels",
  "engine_block_size",
  "engine_process",
  "engine_max_patch_bytes",
  "engine_subnormals",
  "engine_replaced",
  "engine_output",
  "engine_limiter",
  "engine_protect",
  "engine_latency",
  "engine_lookahead_pending",
  "engine_param",
  "engine_change",
] as const;

/** The name of a function the engine module exports, one of {@link FUNCTIONS}. */
export type EngineFunction = (typeof FUNCTIONS)[number];

/** A value type of an engine function's parameter: `i32` (a JavaScript number), `i64` (a BigInt) or `f64` (a number). */
export type ValueType = "i32" | "i64" | "f64";

/**
 * The parameters of every engine function, as the C interface types them (`ffi.rs`); each
 * returns an `i32`. Complete by its type: a name of {@link FUNCTIONS} missing here, or one
 * not among them, does not compile (`test/types/abi-params.ts`, through its own clause). Its types are linked against the built engine's own
 * exports by `abi.test.ts`.
 */
export const PARAMS = {
  engine_abi_version: [],
  engine_input: ["i32"],
  engine_load: ["i32", "i32"],
  engine_message_ptr: [],
  engine_message_len: [],
  engine_channels: [],
  engine_block_size: [],
  engine_process: [],
  engine_max_patch_bytes: [],
  engine_subnormals: [],
  engine_replaced: [],
  engine_output: ["i32", "f64", "i32", "f64", "f64", "f64", "f64"],
  engine_limiter: ["f64", "f64", "f64", "f64"],
  engine_protect: ["i32"],
  engine_latency: [],
  engine_lookahead_pending: [],
  engine_param: ["i32"],
  engine_change: ["i32", "i64", "f64", "i32", "i64"],
} as const satisfies Readonly<Record<EngineFunction, readonly ValueType[]>>;

/**
 * The engine functions taking `N` parameters: a reader of arity `N` takes no other name, so a
 * name read with the wrong arity does not compile (`test/types/abi-arity.ts`).
 */
export type NamesOfArity<N extends number> = { [K in EngineFunction]: (typeof PARAMS)[K]["length"] extends N ? K : never }[EngineFunction];

/** Thrown when the module does not have the expected interface. */
export class ModuleError extends Error {
  /**
   * Describes a module that is not an engine module.
   * @param detail What is wrong with the module.
   * @param options The underlying error, if any.
   */
  constructor(detail: string, options?: ErrorOptions) {
    super(`not an engine module: ${detail}`, options);
    this.name = "ModuleError";
  }
}

/** The arguments of a function called without any: one shared, frozen, empty list. */
// Stryker disable next-line ArrayDeclaration: the functions called with it take no argument, and WebAssembly ignores extra ones
const NO_ARGUMENTS: readonly number[] = Object.freeze([]);

/**
 * Reads the result of an exported function. Every export returns an unsigned 32-bit
 * value (addresses included), which JavaScript receives as a signed `i32`: values from
 * 2^31 on come back negative and are read back as unsigned.
 */
function unsigned(name: string, result: unknown): number {
  if (typeof result !== "number") {
    throw new ModuleError(`${name} did not return a number`);
  }
  return result >>> 0;
}

/** Reads one exported function taking `arity` arguments: a caller, given the arguments. */
function exportedFunction(exports: WebAssembly.Exports, name: string, arity: number): (args: readonly (number | bigint)[]) => number {
  const value = exports[name];
  if (typeof value !== "function") {
    throw new ModuleError(`no function ${name}`);
  }
  if (value.length !== arity) {
    throw new ModuleError(`${name} takes ${String(value.length)} argument(s), expected ${String(arity)}`);
  }
  return (args) => unsigned(name, Reflect.apply(value, undefined, args));
}

/** Reads one exported function without arguments. Calling it does not allocate. */
function exported0(exports: WebAssembly.Exports, name: NamesOfArity<0>): Exported0 {
  const call = exportedFunction(exports, name, 0);
  return () => call(NO_ARGUMENTS);
}

/** Reads one exported function with one argument. */
function exported1(exports: WebAssembly.Exports, name: NamesOfArity<1>): Exported1 {
  const call = exportedFunction(exports, name, 1);
  return (argument) => call([argument]);
}

/** Reads one exported function with two arguments. */
function exported2(exports: WebAssembly.Exports, name: NamesOfArity<2>): Exported2 {
  const call = exportedFunction(exports, name, 2);
  return (first, second) => call([first, second]);
}

/**
 * Reads the result of a call of `name` that succeeds or is refused (`engine_load`,
 * `engine_output`, `engine_limiter`, `engine_protect`, `engine_change`): true when it succeeded (1), false
 * when the engine refused it (0), its explanation then in `engine_message_ptr` and
 * `engine_message_len`.
 * @throws {ModuleError} for any other result: the module breaks the interface, and its
 * message is never taken for a refusal.
 */
export function succeeded(name: string, result: number): boolean {
  if (result !== 0 && result !== 1) {
    throw new ModuleError(`${name} returned ${String(result)}, not 1 (succeeded) or 0 (refused)`);
  }
  return result === 1;
}

/**
 * A copy of the engine's explanation of its last refusal (`engine_message_ptr`,
 * `engine_message_len`), in UTF-8: it does not keep the module memory alive.
 * @throws {ModuleError} when the explanation lies outside the module memory: the module
 * breaks the interface.
 */
export function explanation(exports: Exports): Uint8Array {
  // The length first, the address last: the address is valid only until the next call
  // that records an outcome, and a view of the memory only until the next call that may
  // grow it (the protocol, `ffi.rs`), so none comes between it and the read.
  const length = exports.messageLen();
  const pointer = exports.messagePtr();
  const buffer = exports.memory.buffer;
  if (pointer + length > buffer.byteLength) {
    throw new ModuleError(`engine_message_ptr returned ${String(pointer)} and engine_message_len ${String(length)}: an explanation outside the memory`);
  }
  return new Uint8Array(buffer, pointer, length).slice();
}

/** Reads one exported function with four arguments. */
function exported4(exports: WebAssembly.Exports, name: NamesOfArity<4>): Exported4 {
  const call = exportedFunction(exports, name, 4);
  return (first, second, third, fourth) => call([first, second, third, fourth]);
}

/** Reads the exported function that stamps a change, with its five arguments. */
function exportedChange(exports: WebAssembly.Exports, name: NamesOfArity<5>): ExportedChange {
  const call = exportedFunction(exports, name, 5);
  return (handle, frame, value, ramped, ramp) => call([handle, frame, value, ramped, ramp]);
}

/** Reads one exported function with seven arguments. */
function exported7(exports: WebAssembly.Exports, name: NamesOfArity<7>): Exported7 {
  const call = exportedFunction(exports, name, 7);
  return (first, second, third, fourth, fifth, sixth, seventh) => call([first, second, third, fourth, fifth, sixth, seventh]);
}

/** Reads and checks the exports of an engine module instance, version first. */
export function readExports(exports: WebAssembly.Exports): Exports {
  const memory = exports["memory"];
  if (!(memory instanceof WebAssembly.Memory)) {
    throw new ModuleError("no memory");
  }
  const version = exported0(exports, "engine_abi_version")();
  if (version !== ABI_VERSION) {
    throw new ModuleError(`interface 0x${version.toString(16)}, expected 0x${ABI_VERSION.toString(16)}`);
  }
  return {
    memory,
    input: exported1(exports, "engine_input"),
    load: exported2(exports, "engine_load"),
    messagePtr: exported0(exports, "engine_message_ptr"),
    messageLen: exported0(exports, "engine_message_len"),
    channels: exported0(exports, "engine_channels"),
    blockSize: exported0(exports, "engine_block_size"),
    process: exported0(exports, "engine_process"),
    maxPatchBytes: exported0(exports, "engine_max_patch_bytes"),
    subnormals: exported0(exports, "engine_subnormals"),
    replaced: exported0(exports, "engine_replaced"),
    output: exported7(exports, "engine_output"),
    limiter: exported4(exports, "engine_limiter"),
    protect: exported1(exports, "engine_protect"),
    latency: exported0(exports, "engine_latency"),
    lookaheadPending: exported0(exports, "engine_lookahead_pending"),
    param: exported1(exports, "engine_param"),
    change: exportedChange(exports, "engine_change"),
  };
}
