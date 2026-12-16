// Hand-made engine modules, for the tests of this package and of the packages that drive
// it (the playground's end-to-end tests): small WebAssembly modules encoded byte by byte,
// each exporting the engine's functions (`FUNCTIONS` and `PARAMS`, `abi.ts`'s one table of
// the interface) with bodies chosen by the test, so that a test can make the module do what
// the real engine never does on purpose (trap, move its block, report replaced samples).
// Exported as `./testing/hand-made`, the package's one testing helper (the testing gate,
// `gates/testing.ts`), which only test code imports (`poyetik/test-code-imports`). It has its own encoder, beside
// `@poyetik/wasm-build/testing/assemble`, because that one types every parameter `i32` and
// every result `i32` or none, while the engine's interface takes `f64` and `i64` and a body
// may return an `i64`.
import { ABI_VERSION, FUNCTIONS, PARAMS, type EngineFunction, type ValueType } from "../abi.ts";

export { FUNCTIONS, type EngineFunction, type ValueType };

/** Where a hand-made module's engine reads its input (`engine_input`'s answer): the patch is copied from there. */
export const INPUT_ADDRESS = 1;

/** Where an `alternate` body keeps the block address it returned last, the lowest word a body keeps. */
export const ALTERNATE_SLOT = 1024;

/** Where a `counting` body keeps its count. */
export const COUNT_SLOT = 1032;

/**
 * Where a hand-made module keeps the report of its output stage: four aligned words, after
 * the words its other bodies keep ({@link ALTERNATE_SLOT}, {@link COUNT_SLOT}), zero until a
 * `report` body writes them.
 */
export const REPORT_ADDRESS = 1040;

/**
 * The first address of the free room of a hand-made module, which no body writes or keeps:
 * the end of its report. A test may place its own blocks there, up to {@link FREE_END}.
 */
export const FREE_ADDRESS = REPORT_ADDRESS + 16;

/** The two block addresses an `alternate` body returns in turn, the first also where it writes its sample. */
const ALTERNATE_BLOCKS = [2048, 4096] as const;

/**
 * The end of the free room that opens at {@link FREE_ADDRESS}, excluded: the first block of
 * an `alternate` body, where it writes its sample.
 */
export const FREE_END = ALTERNATE_BLOCKS[0];

/** Encodes a WebAssembly name. */
function encodedName(text: string): number[] {
  return [text.length, ...new TextEncoder().encode(text)];
}

/** Encodes an unsigned integer in LEB128. */
function leb128(value: number): number[] {
  const bytes: number[] = [];
  let rest = value;
  do {
    const low = rest % 128;
    rest = Math.floor(rest / 128);
    bytes.push(rest > 0 ? low | 0x80 : low);
  } while (rest > 0);
  return bytes;
}

/** Wraps section contents with their id and size. */
function section(id: number, contents: number[]): number[] {
  return [id, ...leb128(contents.length), ...contents];
}

/** The code of each value type in a module's type section. */
const VALUE_CODES: Readonly<Record<ValueType, number>> = { i32: 0x7f, i64: 0x7e, f64: 0x7c };

/**
 * The report a `report` body writes at {@link REPORT_ADDRESS}, then returns that address:
 * its four words as given (`report`); or, counting (`countingReport`), the replaced count
 * kept there counting on (1, 2, 3… on successive calls, each counting report of the module
 * counting on the same word; it wraps modulo 2^32, where the real engine saturates at
 * `MAX_REPLACED_COUNT`, which no test reaches), then the three words after it as given.
 */
export type ReportBody = { readonly report: readonly [number, number, number, number] } | { readonly countingReport: readonly [number, number, number] };

/**
 * What a function of a hand-made module does. An `i32` result (a JavaScript number, an
 * integer in [-2^31, 2^32), taken modulo 2^32 as the i32's bits, so that -1 and 0xFFFF_FFFF
 * are the same answer, and -0 is 0), an `i64` one (a BigInt), a trap (typed `i32`), `grow`:
 * grows the memory by one page, writes 0.5 (f32) at address 0, returns 0; or `alternate`:
 * writes 0.25 (f32) at the first of its two block addresses, then returns the second and the
 * first in turn (which one is kept at {@link ALTERNATE_SLOT}, above the patch copied from
 * {@link INPUT_ADDRESS}): a block that moves without the memory growing; or `nan`: writes
 * the binary32 NaN of payload `NAN_BITS` at addresses 0 and 4, then returns 0; or
 * `counting`: returns 1, 2, 3… on successive calls (one count per module, kept at
 * {@link COUNT_SLOT}, shared by every `counting` body of the module); or a report
 * ({@link ReportBody}).
 */
export type HandMadeBody = { readonly i32: number } | ReportBody | "i64" | "trap" | "grow" | "alternate" | "nan" | "counting";

/** A function of a hand-made module. */
export interface HandMadeFunction {
  /** Export name of the function, such as `engine_load`. */
  readonly name: EngineFunction;
  /** The types of its parameters, in order. */
  readonly params: readonly ValueType[];
  /** What it does. */
  readonly body: HandMadeBody;
}

/** What each engine export returns when no `body` is given: 1, except these. */
const ANSWERS: Readonly<Partial<Record<EngineFunction, number>>> = {
  // The interface this package drives.
  engine_abi_version: ABI_VERSION,
  // The input, and the room it has below the lowest word a body keeps.
  engine_input: INPUT_ADDRESS,
  engine_max_patch_bytes: ALTERNATE_SLOT - INPUT_ADDRESS,
  // Every subnormal kept: IEEE arithmetic.
  engine_subnormals: 0b1111,
  // The output stage's report, all zeros (nothing replaced) unless a body writes it.
  engine_replaced: REPORT_ADDRESS,
  // No lookahead pending.
  engine_lookahead_pending: 0,
};

/**
 * The engine functions with their parameters, each doing what `bodies` names for it, or
 * else answering its default `i32`: the one the table of default answers gives it
 * (`ANSWERS`), 1 when it names none. A name of `bodies` outside the engine's functions does
 * not compile in an object literal (`test/types/hand-made-misspelt.ts`).
 */
export function engineFunctions(bodies: Readonly<Partial<Record<EngineFunction, HandMadeBody>>> = {}): HandMadeFunction[] {
  return FUNCTIONS.map((name) => ({ name, params: PARAMS[name], body: bodies[name] ?? { i32: ANSWERS[name] ?? 1 } }));
}

/** The engine functions with their parameters, every one doing `body`. */
export function sameBody(body: HandMadeBody): HandMadeFunction[] {
  return FUNCTIONS.map((name) => ({ name, params: PARAMS[name], body }));
}

/** Encodes a signed integer in LEB128. */
function sleb128(value: number): number[] {
  const bytes: number[] = [];
  let rest = value;
  for (;;) {
    const low = rest & 0x7f;
    rest >>= 7;
    const done = (rest === 0 && (low & 0x40) === 0) || (rest === -1 && (low & 0x40) !== 0);
    bytes.push(done ? low : low | 0x80);
    if (done) {
      return bytes;
    }
  }
}

/**
 * The bits of the binary32 NaN a hand-made module's `nan` body writes: a signaling NaN with
 * payload 1, which a trip through a JavaScript number quiets (its quiet bit set), so that a
 * copy through numbers cannot keep it.
 */
export const NAN_BITS = 0x7f_80_00_01;

/** What a hand-made module holds: see {@link handMadeBytes}. */
export interface HandMade {
  /** Whether the module exports a memory, as every engine module does. */
  readonly memory: boolean;
  /** Present when the module imports a function, which no engine module does: it then cannot be instantiated without imports. */
  readonly imports?: true;
  /** The exported functions, in order. */
  readonly functions: readonly HandMadeFunction[];
}

/**
 * `value`, an i32 a body answers or writes, checked to be an integer in [-2^31, 2^32), the
 * i32's bits read signed or unsigned.
 * @throws {RangeError} saying `refused` (which names the function and the word), then the
 * value, for any other number.
 */
function word(value: number, refused: string): number {
  if (!(Number.isInteger(value) && value >= -(2 ** 31) && value < 2 ** 32)) {
    throw new RangeError(`${refused} ${String(value)}, not an integer in [-2^31, 2^32)`);
  }
  return value;
}

/**
 * Encodes a small module by hand: optionally a memory, an imported function (which no
 * engine module has), and `functions`, each with its own type and body.
 * @throws {RangeError} when an `i32` answer or a report word is not an integer in [-2^31,
 * 2^32), or when a function is exported twice.
 */
export function handMadeBytes(options: HandMade): Uint8Array<ArrayBuffer> {
  const twice = options.functions.find((func, index) => options.functions.findIndex((other) => other.name === func.name) !== index);
  if (twice !== undefined) {
    throw new RangeError(`hand-made module: ${twice.name} exported twice`);
  }
  const types = options.functions.map((func) => [0x60, func.params.length, ...func.params.map((type) => VALUE_CODES[type]), 0x01, func.body === "i64" ? 0x7e : 0x7f]);
  const bodies = options.functions.map((func) => {
    const grow = [0x41, 0x01, 0x40, 0x00, 0x1a, 0x41, 0x00, 0x43, 0x00, 0x00, 0x00, 0x3f, 0x38, 0x02, 0x00, 0x41, 0x00];
    const [first, second] = ALTERNATE_BLOCKS;
    const load = (address: number): number[] => [0x41, ...sleb128(address), 0x28, 0x02, 0x00];
    // 0.25 (f32) at the first block; the kept address replaced by first + second minus itself;
    // then the kept address plus the first: second and first in turn.
    const alternate = [
      ...[0x41, ...sleb128(first), 0x43, 0x00, 0x00, 0x80, 0x3e, 0x38, 0x02, 0x00],
      ...[0x41, ...sleb128(ALTERNATE_SLOT), 0x41, ...sleb128(second - first), ...load(ALTERNATE_SLOT), 0x6b, 0x36, 0x02, 0x00],
      ...[...load(ALTERNATE_SLOT), 0x41, ...sleb128(first), 0x6a],
    ];
    // The count at COUNT_SLOT plus 1, stored there; then read back.
    const counting = [0x41, ...sleb128(COUNT_SLOT), ...load(COUNT_SLOT), 0x41, 0x01, 0x6a, 0x36, 0x02, 0x00, ...load(COUNT_SLOT)];
    const nan = [...[0x41, 0x00, 0x41, ...sleb128(NAN_BITS), 0x36, 0x02, 0x00], ...[0x41, 0x04, 0x41, ...sleb128(NAN_BITS), 0x36, 0x02, 0x00], 0x41, 0x00];
    const store = (address: number, value: readonly number[]): number[] => [0x41, ...sleb128(address), ...value, 0x36, 0x02, 0x00];
    const words = (from: number, values: readonly number[]): number[] =>
      values.flatMap((value, index) => store(REPORT_ADDRESS + 4 * (from + index), [0x41, ...sleb128(word(value, `${func.name}'s report word ${String(from + index)} is`))]));
    const report = (body: ReportBody): number[] => [
      ...("report" in body ? words(0, body.report) : [...store(REPORT_ADDRESS, [...load(REPORT_ADDRESS), 0x41, 0x01, 0x6a]), ...words(1, body.countingReport)]),
      0x41,
      ...sleb128(REPORT_ADDRESS),
    ];
    const code = (body: HandMadeBody): number[] => {
      if (typeof body === "object") {
        return "i32" in body ? [0x41, ...sleb128(word(body.i32, `${func.name} answers`))] : report(body);
      }
      switch (body) {
        case "counting":
          return counting;
        case "nan":
          return nan;
        case "trap":
          return [0x00];
        case "i64":
          return [0x42, 0x00];
        case "grow":
          return grow;
        case "alternate":
          return alternate;
      }
    };
    const encoded = code(func.body);
    return [encoded.length + 2, 0x00, ...encoded, 0x0b];
  });
  const imported = options.imports === true ? 1 : 0;
  const exports: number[][] = [];
  if (options.memory) {
    exports.push([...encodedName("memory"), 0x02, 0x00]);
  }
  options.functions.forEach((func, index) => {
    exports.push([...encodedName(func.name), 0x00, index + imported]);
  });
  // The imported function's type, last: in every module, used only by one that imports it.
  const typeSection = [...types, [0x60, 0x00, 0x00]];
  const bytes = [
    ...[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00],
    ...section(0x01, [typeSection.length, ...typeSection.flat()]),
    ...(options.imports === true ? section(0x02, [0x01, ...encodedName("env"), ...encodedName("f"), 0x00, types.length]) : []),
    ...section(0x03, [options.functions.length, ...options.functions.map((_func, index) => index)]),
    ...(options.memory ? section(0x05, [0x01, 0x00, 0x01]) : []),
    ...section(0x07, [exports.length, ...exports.flat()]),
    ...section(0x0a, [bodies.length, ...bodies.flat()]),
  ];
  return new Uint8Array(bytes);
}

/**
 * Compiles the module {@link handMadeBytes} encodes.
 * @throws {RangeError} when {@link handMadeBytes} refuses `options`.
 */
export function handMadeModule(options: HandMade): WebAssembly.Module {
  return new WebAssembly.Module(handMadeBytes(options));
}
