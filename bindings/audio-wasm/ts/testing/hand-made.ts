// Hand-made engine modules, for the tests of this package and of the packages that drive
// it (the playground's end-to-end tests): small WebAssembly modules encoded byte by byte,
// each exporting the engine's functions (`FUNCTIONS`, the names `readExports` reads) with
// bodies chosen by the test, so that a test can make the module do what the real engine
// never does on purpose (trap, move its block, report replaced samples). Exported as
// `./testing/hand-made`, the package's one testing entry, which no other source of `ts/`
// imports (the testing gate, `gates/testing.ts`).
import { ABI_VERSION } from "../abi.ts";

/** The names of every function the engine module exports. */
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

/**
 * Where a hand-made module keeps the report of its output stage: four aligned words, away
 * from the patch copied from address 1 and from the words its other bodies keep (1024 and
 * 1032), zero until a `report` body writes them.
 */
export const REPORT_ADDRESS = 1040;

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

/** A value type of a hand-made function's parameter: `i32` (a JavaScript number), `i64` (a BigInt) or `f64` (a number). */
export type ValueType = "i32" | "i64" | "f64";

/** The code of each value type in a module's type section. */
const VALUE_CODES: Readonly<Record<ValueType, number>> = { i32: 0x7f, i64: 0x7e, f64: 0x7c };

/** A function of a hand-made module. */
export interface HandMadeFunction {
  /** Export name of the function, such as `engine_load`. */
  readonly name: EngineFunction;
  /** The types of its parameters, in order. */
  readonly params: readonly ValueType[];
  /**
   * An `i32` result (a JavaScript number), an `i64` one (a BigInt), a trap (typed `i32`),
   * `grow`: grows the memory by one page, writes 0.5 (f32) at address 0, returns 0; or
   * `alternate`: writes 0.25 (f32) at address 2048, then returns 4096 and 2048 in turn
   * (which one is kept at address 1024, away from the patch copied from address 1): a
   * block that moves without the memory growing; or `nan`: writes the binary32 NaN of
   * payload `NAN_BITS` at addresses 0 and 4, then returns 0; or `counting`: returns 1, 2,
   * 3… on successive calls (the count kept at address 1032); or `report`: writes its four
   * words at {@link REPORT_ADDRESS}, the first counting on (1, 2, 3… on successive calls,
   * from the word kept there) when `counting`, then returns that address.
   */
  readonly body:
    | { readonly i32: number }
    | { readonly report: readonly [number, number, number, number]; readonly counting?: true }
    | "i64"
    | "trap"
    | "grow"
    | "alternate"
    | "nan"
    | "counting";
}

/** The parameters of each engine export, as the C interface types them; none when not listed. */
const PARAMS: Readonly<Partial<Record<EngineFunction, readonly ValueType[]>>> = {
  engine_input: ["i32"],
  engine_load: ["i32", "i32"],
  engine_output: ["i32", "f64", "i32", "f64", "f64", "f64", "f64"],
  engine_limiter: ["f64", "f64", "f64", "f64"],
  engine_protect: ["i32"],
  engine_param: ["i32"],
  engine_change: ["i32", "i64", "f64", "i32", "i64"],
};

/** What each engine export returns when no `body` is given: 1, except these. */
const ANSWERS: Readonly<Partial<Record<EngineFunction, number>>> = {
  // The interface this package drives.
  engine_abi_version: ABI_VERSION,
  // Any patch of the tests fits.
  engine_max_patch_bytes: 0x10_00_00,
  // Every subnormal kept: IEEE arithmetic.
  engine_subnormals: 0b1111,
  // The output stage's report, all zeros (nothing replaced) unless a body writes it.
  engine_replaced: REPORT_ADDRESS,
  // No lookahead pending.
  engine_lookahead_pending: 0,
};

/**
 * The engine functions with their parameters, each returning `i32` 1 (or `body`), except the
 * interface version, which gives the expected one, the largest patch, a mebibyte, and the
 * subnormal arithmetic, IEEE (15), and the output stage's report, at
 * {@link REPORT_ADDRESS}, which holds nothing replaced, unless `body` is given.
 */
export function engineFunctions(body?: HandMadeFunction["body"]): HandMadeFunction[] {
  return FUNCTIONS.map((name) => ({
    name,
    params: PARAMS[name] ?? [],
    body: body ?? { i32: ANSWERS[name] ?? 1 },
  }));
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
  /** Whether the module imports a function, which no engine module does: it then cannot be instantiated without imports. */
  readonly imports?: boolean;
  /** The exported functions, in order. */
  readonly functions: readonly HandMadeFunction[];
}

/**
 * Encodes a small module by hand: optionally a memory, an imported function (which no
 * engine module has), and `functions`, each with its own type and body.
 */
export function handMadeBytes(options: HandMade): Uint8Array<ArrayBuffer> {
  const types = options.functions.map((func) => [0x60, func.params.length, ...func.params.map((type) => VALUE_CODES[type]), 0x01, func.body === "i64" ? 0x7e : 0x7f]);
  const bodies = options.functions.map((func) => {
    const grow = [0x41, 0x01, 0x40, 0x00, 0x1a, 0x41, 0x00, 0x43, 0x00, 0x00, 0x00, 0x3f, 0x38, 0x02, 0x00, 0x41, 0x00];
    const alternate = [
      ...[0x41, 0x80, 0x10, 0x43, 0x00, 0x00, 0x80, 0x3e, 0x38, 0x02, 0x00],
      ...[0x41, 0x80, 0x08, 0x41, 0x80, 0x10, 0x41, 0x80, 0x08, 0x28, 0x02, 0x00, 0x6b, 0x36, 0x02, 0x00],
      ...[0x41, 0x80, 0x08, 0x28, 0x02, 0x00, 0x41, 0x80, 0x10, 0x6a],
    ];
    // i32.const 1032, then the count at 1032 plus 1, stored there; then read back.
    const counting = [0x41, 0x88, 0x08, 0x41, 0x88, 0x08, 0x28, 0x02, 0x00, 0x41, 0x01, 0x6a, 0x36, 0x02, 0x00, 0x41, 0x88, 0x08, 0x28, 0x02, 0x00];
    const nan = [...[0x41, 0x00, 0x41, ...sleb128(NAN_BITS), 0x36, 0x02, 0x00], ...[0x41, 0x04, 0x41, ...sleb128(NAN_BITS), 0x36, 0x02, 0x00], 0x41, 0x00];
    const store = (address: number, value: readonly number[]): number[] => [0x41, ...sleb128(address), ...value, 0x36, 0x02, 0x00];
    const report = (body: { readonly report: readonly [number, number, number, number]; readonly counting?: true }): number[] => [
      ...body.report.flatMap((word, index) =>
        index === 0 && body.counting === true
          ? store(REPORT_ADDRESS, [0x41, ...sleb128(REPORT_ADDRESS), 0x28, 0x02, 0x00, 0x41, 0x01, 0x6a])
          : store(REPORT_ADDRESS + 4 * index, [0x41, ...sleb128(word)]),
      ),
      0x41,
      ...sleb128(REPORT_ADDRESS),
    ];
    const code =
      typeof func.body === "object" && "report" in func.body
        ? report(func.body)
        : func.body === "counting"
        ? counting
        : func.body === "nan"
        ? nan
        : func.body === "trap"
        ? [0x00]
        : func.body === "i64"
          ? [0x42, 0x00]
          : func.body === "grow"
            ? grow
            : func.body === "alternate"
              ? alternate
              : [0x41, ...sleb128(func.body.i32)];
    return [code.length + 2, 0x00, ...code, 0x0b];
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

/** Compiles the module {@link handMadeBytes} encodes. */
export function handMadeModule(options: HandMade): WebAssembly.Module {
  return new WebAssembly.Module(handMadeBytes(options));
}
